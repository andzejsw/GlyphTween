//! Use one traversal for both sampled frames and animated SVGs.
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

    fn samples(&self, t: Option<f64>, clock: &str) -> Samples {
        let mut main = Samples::new(&self.times, &self.easings, t, clock, |at| self.sample(at));
        for (name, channel) in &self.channels {
            let samples = Samples::new(&channel.times, &channel.easings, t, clock, |at| Sample {
                interval: 0,
                fraction: 0.,
                pose: channel.sample(at),
            });
            main.channels.insert(name.clone(), samples);
        }
        main
    }
}

impl Samples {
    fn new(
        times: &[f64],
        easings: &[Easing],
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
        let mut splines = easings.to_vec();
        if times[0] > 0. {
            times.insert(0, 0.);
            splines.insert(0, Easing::default());
        }
        if *times.last().unwrap() < 1. {
            times.push(1.);
            splines.push(Easing::default());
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
        if splines.iter().all(|e| *e == Easing::default()) {
            timing.push_str(r#"calcMode="linear""#);
        } else {
            let curves = splines
                .iter()
                .map(Easing::spline)
                .collect::<Vec<_>>()
                .join(";");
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

    fn groups(&self, out: &mut String) -> usize {
        let mut n = 0;
        let alpha = self.field("opacity");
        if alpha.keys.iter().any(|k| k.pose.opacity != 1.) {
            let opacity = alpha.values(|p| p.opacity.to_string());
            writeln!(out, r#"<g opacity="{}">"#, opacity[0]).unwrap();
            alpha.animate(out, "opacity", &opacity);
            n += 1;
        }
        let vector = |[x, y]: [f64; 2]| format!("{x} {y}");
        let translate = self.field("translate");
        if translate.keys.iter().any(|k| k.pose.translate != [0., 0.]) {
            n += translate.transform(
                out,
                "translate",
                "0 0",
                translate.values(|p| vector(p.translate)),
            );
        }
        let rotate = self.field("rotation");
        let scale = self.field("scale");
        if rotate.keys.iter().any(|k| k.pose.rotation != 0.)
            || scale.keys.iter().any(|k| k.pose.scale != [1., 1.])
        {
            let pivot = self.field("pivot");
            n += pivot.transform(out, "translate", "0 0", pivot.values(|p| vector(p.pivot)));
            n += rotate.transform(
                out,
                "rotate",
                "0",
                rotate.values(|p| p.rotation.to_string()),
            );
            n += scale.transform(out, "scale", "1 1", scale.values(|p| vector(p.scale)));
            n += pivot.transform(
                out,
                "translate",
                "0 0",
                pivot.values(|p| vector([0. - p.pivot[0], 0. - p.pivot[1]])),
            );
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
            let source = self.field(name);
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
            let mut geometry = Vec::new();
            let mut styles = Vec::new();
            let mut independent = if self.channels.is_empty() {
                Paint::new()
            } else {
                self.paint(&p.style)
            };
            if let Some(&length) = motion.lengths.get(i) {
                self.trim_values(&mut independent, length, android);
            }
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
            if track.mask {
                let mut paths = String::new();
                track.samples(t, &clock).paths(track, &mut paths, android);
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
        for &root in &self.roots {
            self.layer(root, t, &clock, &mut out, android);
        }
        out.push_str("</svg>\n");
        out
    }

    fn layer(&self, index: usize, t: Option<f64>, clock: &str, out: &mut String, android: bool) {
        let track = &self.tracks[index];
        let keys = track.samples(t, clock);
        let mut groups = keys.groups(out);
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
