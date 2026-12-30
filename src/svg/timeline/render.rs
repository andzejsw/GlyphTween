//! Use one traversal for both sampled frames and animated SVGs.
use super::{Motion, Pose, Timeline, header, trim, write_path};
use crate::timing::Easing;
use std::fmt::Write;

struct Sample {
    interval: usize,
    fraction: f64,
    pose: Pose,
}

struct Samples {
    keys: Vec<Sample>,
    timing: String,
}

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
        if let Some(t) = t {
            return Samples {
                keys: vec![self.sample(t)],
                timing: String::new(),
            };
        }
        let mut times = self.times.clone();
        let mut splines = self.easings.clone();
        if times[0] > 0. {
            times.insert(0, 0.);
            splines.insert(0, Easing::default());
        }
        if *times.last().unwrap() < 1. {
            times.push(1.);
            splines.push(Easing::default());
        }
        let keys = times.iter().map(|&t| self.sample(t)).collect();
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
        }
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
        let opacity = self.values(|p| p.opacity.to_string());
        if opacity.iter().any(|s| s != "1") {
            writeln!(out, r#"<g opacity="{}">"#, opacity[0]).unwrap();
            self.animate(out, "opacity", &opacity);
            n += 1;
        }
        let vector = |[x, y]: [f64; 2]| format!("{x} {y}");
        n += self.transform(
            out,
            "translate",
            "0 0",
            self.values(|p| vector(p.translate)),
        );
        if self
            .keys
            .iter()
            .any(|k| k.pose.rotation != 0.0 || k.pose.scale != [1., 1.])
        {
            n += self.transform(out, "translate", "0 0", self.values(|p| vector(p.pivot)));
            n += self.transform(out, "rotate", "0", self.values(|p| p.rotation.to_string()));
            n += self.transform(out, "scale", "1 1", self.values(|p| vector(p.scale)));
            n += self.transform(
                out,
                "translate",
                "0 0",
                self.values(|p| vector([0. - p.pivot[0], 0. - p.pivot[1]])),
            );
        }
        n
    }

    fn paths(&self, motion: &Motion, out: &mut String, android: bool) {
        let fill_alpha = motion.poses.iter().any(|p| p.fill_opacity != 1.);
        let stroke_alpha = motion.poses.iter().any(|p| p.stroke_opacity != 1.);
        for (i, p) in motion.intervals[0].paths.iter().enumerate() {
            let mut geometry = Vec::new();
            let mut styles = Vec::new();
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
                if let Some(&length) = motion.lengths.get(i) {
                    let pose = &key.pose;
                    // The SVG dash phase combines two independent values. Preserve
                    // all three native fractions on the internal Android route.
                    if android {
                        style.insert("trim-start", pose.trim_start.to_string());
                        style.insert("trim-end", pose.trim_end.to_string());
                        style.insert("trim-offset", pose.trim_offset.to_string());
                    } else {
                        let (dash, offset) =
                            trim::dash(length, pose.trim_start, pose.trim_end, pose.trim_offset);
                        style.insert("stroke-dasharray", dash);
                        style.insert("stroke-dashoffset", offset);
                        if self.keys.len() == 1 && pose.trim_start == pose.trim_end {
                            style.insert("stroke", "none".to_owned());
                        }
                    }
                }
                styles.push(style);
            }
            write_path(out, &geometry[0], &styles[0]);
            if !changes(&geometry) && styles.iter().all(|s| s == &styles[0]) {
                out.push_str("/>\n");
                continue;
            }
            out.push_str(">\n");
            self.animate(out, "d", &geometry);
            for name in styles[0].keys() {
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
        let mut clock = format!(
            r#"dur="{}ms" begin="{}ms" fill="freeze""#,
            self.duration, self.delay
        );
        if self.repeat {
            clock.push_str(r#" repeatCount="indefinite""#);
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
