//! Use one traversal for both sampled frames and animated SVGs.
mod locate;
use super::{Motion, Pose, TRIM, Timeline, header, trim, write_path};
use crate::timing::Easing;
use std::collections::BTreeMap;
use std::fmt::Write;

struct Sample {
    interval: usize,
    fraction: f64,
    pose: Pose,
}

struct Samples {
    keys: Vec<Sample>,
    timing: String,
    channels: BTreeMap<String, Samples>,
}
type Paint<'a> = BTreeMap<&'static str, (&'a Samples, Vec<String>)>;

impl Motion {
    fn sample(&self, t: f64) -> Sample {
        let i = self
            .times
            .partition_point(|&s| s <= t)
            .saturating_sub(1)
            .min(self.spans.len() - 1);
        let x = ((t - self.times[i]) / (self.times[i + 1] - self.times[i])).clamp(0., 1.);
        let local = self.easings[i].sample(x);
        let span = &self.spans[i];
        let fraction = if local == 1. {
            span.to
        } else {
            span.from + (span.to - span.from) * local
        };
        Sample {
            interval: span.interval,
            fraction,
            pose: self.poses[i].interpolate(&self.poses[i + 1], local),
        }
    }

    fn samples(&self, t: Option<f64>, clock: &str, android: bool) -> Samples {
        let mut main = Samples::new(
            &self.times,
            &self.easings,
            android.then_some(&self.native),
            t,
            clock,
            |at| self.sample(at),
        );
        for (name, channel) in &self.channels {
            if name == super::dash::SVG_DASH && t.is_some() {
                continue;
            }
            let samples = Samples::new(
                &channel.times,
                &channel.easings,
                android.then_some(&channel.native),
                t,
                clock,
                |at| Sample {
                    interval: 0,
                    fraction: 0.,
                    pose: channel.sample(at),
                },
            );
            main.channels.insert(name.clone(), samples);
        }
        main
    }
}

impl Samples {
    fn new(
        times: &[f64],
        easings: &[Easing],
        native: Option<&crate::timing::native::NativeTiming>,
        t: Option<f64>,
        clock: &str,
        sample: impl Fn(f64) -> Sample,
    ) -> Self {
        if let Some(t) = t {
            return Samples {
                keys: vec![sample(t)],
                timing: String::new(),
                channels: BTreeMap::new(),
            };
        }
        let mut times = times.to_vec();
        let linear = easings.iter().all(|e| *e == Easing::default())
            && native.is_none_or(|n| !n.has_presets());
        let mut splines = Vec::new();
        if !linear {
            splines.extend(easings.iter().map(Easing::spline));
        }
        if let Some(native) = native {
            native.compact(&mut times, &mut splines);
        }
        if times[0] > 0. {
            times.insert(0, 0.);
            if !linear {
                splines.insert(0, Easing::default().spline());
            }
        }
        if *times.last().unwrap() < 1. {
            times.push(1.);
            if !linear {
                splines.push(Easing::default().spline());
            }
        }
        let keys = times.iter().map(|&t| sample(t)).collect();
        let mut timing = format!(
            r#"keyTimes="{}" "#,
            times
                .iter()
                .map(f64::to_string)
                .collect::<Vec<_>>()
                .join(";")
        );
        if linear {
            timing.push_str(r#"calcMode="linear""#);
        } else {
            let curves = splines.join(";");
            write!(timing, r#"calcMode="spline" keySplines="{curves}""#).unwrap();
        }
        Samples {
            keys,
            timing: format!("{timing} {clock}"),
            channels: BTreeMap::new(),
        }
    }

    fn field(&self, name: &str) -> &Self {
        self.channels.get(name).unwrap_or(self)
    }
}

fn changes(values: &[String]) -> bool {
    values.windows(2).any(|p| p[0] != p[1])
}

#[derive(Clone, Copy)]
struct Component<'a> {
    source: &'a Samples,
    get: fn(&Pose) -> f64,
}

impl Component<'_> {
    fn is(self, value: f64) -> bool {
        self.source
            .keys
            .iter()
            .all(|k| (self.get)(&k.pose) == value)
    }

    fn values(self) -> Vec<String> {
        self.source.values(|p| (self.get)(p).to_string())
    }
}

// SVG has one clock per transform. Combine matching clocks and sampled
// frames. Otherwise compose two one-axis transforms without resampling.
fn vector(out: &mut String, kind: &str, [x, y]: [Component; 2], inverse: bool) -> usize {
    let (unit, identity) = if kind == "scale" {
        (1., "1 1")
    } else {
        (0., "0 0")
    };
    if x.is(unit) && y.is(unit) {
        return 0;
    }
    let value = |n: f64| if inverse { 0. - n } else { n };
    if x.source.timing == y.source.timing {
        let pairs = x
            .source
            .keys
            .iter()
            .zip(&y.source.keys)
            .map(|(a, b)| {
                let x = value((x.get)(&a.pose));
                let y = value((y.get)(&b.pose));
                format!("{x} {y}")
            })
            .collect();
        return x.source.transform(out, kind, identity, pairs);
    }
    let xs = x.source.values(|p| format!("{} {unit}", value((x.get)(p))));
    let ys = y.source.values(|p| format!("{unit} {}", value((y.get)(p))));
    x.source.transform(out, kind, identity, xs) + y.source.transform(out, kind, identity, ys)
}

impl Samples {
    fn animate(&self, out: &mut String, name: &str, values: &[String]) {
        if changes(values) {
            writeln!(
                out,
                "    <animate attributeName=\"{name}\" values=\"{}\" {}/>",
                values.join(";"),
                self.timing
            )
            .unwrap();
        }
    }

    fn values(&self, f: impl Fn(&Pose) -> String) -> Vec<String> {
        self.keys.iter().map(|key| f(&key.pose)).collect()
    }

    fn transform(
        &self,
        out: &mut String,
        kind: &str,
        identity: &str,
        values: Vec<String>,
    ) -> usize {
        if values.iter().all(|s| s == identity) {
            return 0;
        }
        writeln!(out, r#"<g transform="{kind}({})">"#, values[0]).unwrap();
        if changes(&values) {
            writeln!(
                out,
                r#"<animateTransform attributeName="transform" type="{kind}" values="{}" {}/>"#,
                values.join(";"),
                self.timing
            )
            .unwrap();
        }
        1
    }

    fn component(&self, name: &str, get: fn(&Pose) -> f64) -> Component<'_> {
        let pair = super::channel::axis(name).map_or(name, |(pair, _)| pair);
        Component {
            source: self.channels.get(name).unwrap_or_else(|| self.field(pair)),
            get,
        }
    }

    fn groups(&self, out: &mut String, android: bool) -> usize {
        let mut n = 0;
        let alpha = self.field("opacity");
        if alpha.keys.iter().any(|k| k.pose.opacity != 1.) {
            let opacity = alpha.values(|p| p.opacity.to_string());
            writeln!(out, r#"<g opacity="{}">"#, opacity[0]).unwrap();
            alpha.animate(out, "opacity", &opacity);
            n += 1;
        }
        // Plain path morphs need no component lookups or transform groups.
        if self.channels.is_empty()
            && self.keys.iter().all(|k| {
                k.pose.translate == [0.; 2] && k.pose.rotation == 0. && k.pose.scale == [1.; 2]
            })
        {
            return n;
        }
        let translate = [
            self.component("translate_x", |p| p.translate[0]),
            self.component("translate_y", |p| p.translate[1]),
        ];
        let scale = [
            self.component("scale_x", |p| p.scale[0]),
            self.component("scale_y", |p| p.scale[1]),
        ];
        let pivot = [
            self.component("pivot_x", |p| p.pivot[0]),
            self.component("pivot_y", |p| p.pivot[1]),
        ];
        let rotate = self.component("rotation", |p| p.rotation);
        // The private Android representation can target native group
        // properties independently, including both sides of a moving pivot.
        if android
            && self
                .channels
                .keys()
                .any(|name| super::channel::axis(name).is_some())
        {
            let mut animations = String::new();
            out.push_str("<g");
            for (name, component) in [
                ("translateX", translate[0]),
                ("translateY", translate[1]),
                ("scaleX", scale[0]),
                ("scaleY", scale[1]),
                ("pivotX", pivot[0]),
                ("pivotY", pivot[1]),
                ("rotation", rotate),
            ] {
                let values = component.values();
                write!(out, r#" {name}="{}""#, values[0]).unwrap();
                component.source.animate(&mut animations, name, &values);
            }
            out.push_str(">\n");
            out.push_str(&animations);
            return n + 1;
        }
        n += vector(out, "translate", translate, false);
        if !rotate.is(0.) || !scale[0].is(1.) || !scale[1].is(1.) {
            n += vector(out, "translate", pivot, false);
            n += rotate.source.transform(out, "rotate", "0", rotate.values());
            n += vector(out, "scale", scale, false);
            n += vector(out, "translate", pivot, true);
        }
        n
    }

    // Each emitted attribute has its own keyTimes. Do not subdivide a
    // morph, color transition or spline to fit another channel's keys.
    fn paint(&self, style: &crate::svg::Style) -> Paint<'_> {
        let mut result = Paint::new();
        for (property, attribute) in [
            ("fill", "fill"),
            ("stroke", "stroke"),
            ("stroke_width", "stroke-width"),
            ("fill_opacity", "fill-opacity"),
            ("stroke_opacity", "stroke-opacity"),
        ] {
            let Some(source) = self.channels.get(property) else {
                continue;
            };
            let base = style
                .get(attribute)
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(1.);
            let values = source.values(|p| match property {
                "fill_opacity" => (base * p.fill_opacity).to_string(),
                "stroke_opacity" => (base * p.stroke_opacity).to_string(),
                _ => {
                    let mut style = crate::svg::Style::new();
                    p.apply(&mut style);
                    style.remove(attribute).unwrap()
                }
            });
            result.insert(attribute, (source, values));
        }
        result
    }

    fn trim_values<'a>(&'a self, paint: &mut Paint<'a>, length: f64, android: bool) {
        let channels = TRIM.map(|(name, get)| {
            let source = if android {
                self.field(name)
            } else {
                self.channels
                    .get(super::dash::SVG_DASH)
                    .unwrap_or_else(|| self.field(name))
            };
            let values: Vec<_> = source.keys.iter().map(|key| get(&key.pose)).collect();
            (source, values)
        });
        if android {
            for (name, (source, values)) in ["trim-start", "trim-end", "trim-offset"]
                .into_iter()
                .zip(channels)
            {
                paint.insert(name, (source, values.iter().map(f64::to_string).collect()));
            }
            return;
        }
        let [(starts, a), (ends, b), (offsets, c)] = channels;
        if self.keys.len() == 1 && a[0] == b[0] {
            paint.insert("stroke", (self, vec!["none".to_owned()]));
        }
        let moving = a.iter().any(|v| *v != a[0]);
        let span = if moving { starts } else { ends };
        let phase = if moving { starts } else { offsets };
        let at = |v: &[f64], i: usize| v[i.min(v.len() - 1)];
        let pattern = (0..span.keys.len())
            .map(|i| trim::dash(length, at(&a, i), at(&b, i), 0.).0)
            .collect();
        let shifts = (0..phase.keys.len())
            .map(|i| trim::dash(length, at(&a, i), 1., at(&c, i)).1)
            .collect();
        paint.insert("stroke-dasharray", (span, pattern));
        paint.insert("stroke-dashoffset", (phase, shifts));
    }

    fn paths(&self, motion: &Motion, out: &mut String, android: bool) {
        let fill_alpha = motion.poses.iter().any(|p| p.fill_opacity != 1.);
        let stroke_alpha = motion.poses.iter().any(|p| p.stroke_opacity != 1.);
        for (i, p) in motion.intervals[0].paths.iter().enumerate() {
            // A sampled path with unchanged paint can use the existing style.
            if let [key] = self.keys.as_slice()
                && self.channels.is_empty()
                && motion.lengths.get(i).is_none()
                && !fill_alpha
                && !stroke_alpha
                && key.pose.fill.is_none()
                && key.pose.stroke.is_none()
                && key.pose.stroke_width.is_none()
            {
                let path = &motion.intervals[key.interval].paths[i];
                write_path(out, &path.from.sample(&path.to, key.fraction), &p.style);
                out.push_str("/>\n");
                continue;
            }
            let mut geometry = Vec::with_capacity(self.keys.len());
            let mut styles = Vec::with_capacity(self.keys.len());
            let mut independent = if self.channels.is_empty() {
                Paint::new()
            } else {
                self.paint(&p.style)
            };
            let trim_length = motion.lengths.get(i);
            for key in &self.keys {
                let v = &motion.intervals[key.interval].paths[i];
                geometry.push(v.from.sample(&v.to, key.fraction));
                let mut style = p.style.clone();
                key.pose.apply(&mut style);
                for (name, alpha, enabled) in [
                    ("fill-opacity", key.pose.fill_opacity, fill_alpha),
                    ("stroke-opacity", key.pose.stroke_opacity, stroke_alpha),
                ] {
                    if enabled {
                        let base = style
                            .get(name)
                            .and_then(|v| v.parse::<f64>().ok())
                            .unwrap_or(1.);
                        style.insert(name, (alpha * base).to_string());
                    }
                }
                styles.push(style);
            }
            if let Some(length) = trim_length {
                // In animated SVG the renderer converts fractions with pathLength.
                // Static samples use user units for rasterizers without that support.
                let normalized = length.is_none() && !android && self.keys.len() > 1;
                let units = match length {
                    Some(len) => *len,
                    None if normalized || android => 1.,
                    None => trim::measure(&geometry[0]).unwrap_or(0.),
                };
                if normalized {
                    for style in &mut styles {
                        style.insert("pathLength", "1".into());
                    }
                }
                self.trim_values(&mut independent, units, android);
                if units == 0. {
                    independent.remove("stroke-dasharray");
                    independent.remove("stroke-dashoffset");
                    independent.insert("stroke", (self, vec!["none".into()]));
                }
            }
            for (&attr, (_, values)) in &independent {
                for style in &mut styles {
                    style.insert(attr, values[0].clone());
                }
            }
            write_path(out, &geometry[0], &styles[0]);
            if !changes(&geometry)
                && styles.iter().all(|s| s == &styles[0])
                && !independent.values().any(|(_, v)| changes(v))
            {
                out.push_str("/>\n");
                continue;
            }
            out.push_str(">\n");
            self.animate(out, "d", &geometry);
            for name in styles[0].keys() {
                if let Some((source, values)) = independent.get(name) {
                    source.animate(out, name, values);
                    continue;
                }
                let values: Vec<_> = styles.iter().map(|s| s[name].clone()).collect();
                self.animate(out, name, &values);
            }
            out.push_str("  </path>\n");
        }
    }
}

impl Timeline {
    pub fn frame(&self, t: f64) -> String {
        self.render(Some(t), false)
    }
    pub fn animate(&self) -> String {
        self.render(None, false)
    }

    pub(crate) fn for_android(&self, at: Option<f64>) -> String {
        self.render(at, true)
    }

    fn render(&self, t: Option<f64>, android: bool) -> String {
        let mut out = header(self.viewport);
        // A sampled frame has no animation attributes.
        let mut clock = String::new();
        if t.is_none() {
            write!(
                clock,
                r#"dur="{}ms" begin="{}ms" fill="freeze""#,
                self.duration, self.delay
            )
            .unwrap();
            if self.repeat {
                clock.push_str(r#" repeatCount="indefinite""#);
            }
        }
        for (i, track) in self.tracks.iter().enumerate() {
            if track.hidden {
                continue;
            }
            if track.mask {
                let mut paths = String::new();
                track
                    .samples(t, &clock, android)
                    .paths(track, &mut paths, android);
                let clip = paths.replace("fill-rule=", "clip-rule=");
                writeln!(
                    out,
                    r#"<defs><clipPath id="clip{i}">{clip}</clipPath></defs>"#
                )
                .unwrap();
            } else if let Some(clip) = &track.clip {
                writeln!(
                    out,
                    r#"<defs><clipPath id="clip{i}">{clip}</clipPath></defs>"#
                )
                .unwrap();
            }
        }
        // Composite the entire drawing once so overlapping roots fade together.
        let groups = self.opacity.as_ref().map_or(0, |alpha| {
            Samples::new(
                &alpha.times,
                &alpha.easings,
                android.then_some(&alpha.native),
                t,
                &clock,
                |at| Sample {
                    interval: 0,
                    fraction: 0.,
                    pose: alpha.sample(at),
                },
            )
            .groups(&mut out, android)
        });
        for &root in &self.roots {
            self.layer(root, t, &clock, &mut out, android);
        }
        for _ in 0..groups {
            out.push_str("</g>\n");
        }
        out.push_str("</svg>\n");
        out
    }

    fn layer(&self, index: usize, t: Option<f64>, clock: &str, out: &mut String, android: bool) {
        let track = &self.tracks[index];
        if track.hidden {
            return;
        }
        let keys = track.samples(t, clock, android);
        let mut groups = keys.groups(out, android);
        if track.mask || track.clip.is_some() {
            writeln!(out, r#"<g clip-path="url(#clip{index})">"#).unwrap();
            groups += 1;
        }
        if !track.mask {
            keys.paths(track, out, android);
        }
        for &child in &track.children {
            self.layer(child, t, clock, out, android);
        }
        for _ in 0..groups {
            out.push_str("</g>\n");
        }
    }
}
