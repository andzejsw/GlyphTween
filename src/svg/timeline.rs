//! Version two uses one timeline for both SMIL output and offline sampling.
use super::{Error, Pair, header, write_path};
use crate::timing::Easing;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt::Write;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub version: u32,
    pub duration_ms: u32,
    #[serde(default)]
    pub delay_ms: u32,
    #[serde(default, rename = "loop")]
    pub repeat: bool,
    pub tracks: Vec<Track>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: String,
    #[serde(default)]
    pub start_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    #[serde(default)]
    pub reverse: bool,
    pub keyframes: Vec<Keyframe>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keyframe {
    pub at: f64,
    pub svg: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easing: Option<String>,
}

fn invalid(hint: &str) -> Error {
    Error::invalid("INVALID_TIMELINE", hint)
}

impl Spec {
    pub fn sequence(
        frames: Vec<String>,
        duration_ms: u32,
        delay_ms: u32,
        repeat: bool,
        reverse: bool,
        easing: Option<String>,
    ) -> Self {
        let intervals = frames.len() - 1;
        let keyframes = frames
            .into_iter()
            .enumerate()
            .map(|(i, svg)| Keyframe {
                at: i as f64 / intervals as f64,
                svg,
                easing: if i < intervals { easing.clone() } else { None },
            })
            .collect();
        Self {
            version: 2,
            duration_ms,
            delay_ms,
            repeat,
            tracks: vec![Track {
                id: "icon".into(),
                start_ms: 0,
                duration_ms: None,
                reverse,
                keyframes,
            }],
        }
    }

    pub fn compile(&self) -> Result<Timeline, Error> {
        if self.version != 2
            || self.duration_ms == 0
            || self.tracks.is_empty()
            || self.tracks.len() > 128
        {
            return Err(invalid(
                "Use project version 2, a positive duration_ms and 1 to 128 tracks.",
            ));
        }
        let mut ids = BTreeSet::new();
        let mut tracks = Vec::new();
        let mut view = None;
        let mut total = 0;
        for track in &self.tracks {
            if track.id.trim().is_empty() || !ids.insert(&track.id) {
                return Err(invalid("Give each track a unique nonempty id."));
            }
            let t = track.compile(self.duration_ms)?;
            let pair = &t.intervals[0];
            if view
                .replace(pair.view_box)
                .is_some_and(|v| v != pair.view_box)
            {
                return Err(invalid("All tracks need the same viewBox."));
            }
            total += t
                .intervals
                .iter()
                .map(|p| p.paths.iter().map(|p| p.from.stats().0).sum::<usize>())
                .sum::<usize>();
            if total > 131072 {
                return Err(invalid(
                    "Simplify the timeline to at most 131072 path commands.",
                ));
            }
            tracks.push(t);
        }
        Ok(Timeline {
            tracks,
            viewport: view.unwrap(),
            duration: self.duration_ms,
            delay: self.delay_ms,
            repeat: self.repeat,
        })
    }
}

struct Motion {
    times: Vec<f64>,
    easings: Vec<Easing>,
    intervals: Vec<Pair>,
}

impl Track {
    fn compile(&self, total: u32) -> Result<Motion, Error> {
        let duration = self
            .duration_ms
            .unwrap_or_else(|| total.saturating_sub(self.start_ms));
        if duration == 0 || self.start_ms > total || duration > total - self.start_ms {
            return Err(invalid(
                "Place each positive track duration within the project duration.",
            ));
        }
        let frames = &self.keyframes;
        if !(2..=256).contains(&frames.len())
            || frames[0].at != 0.0
            || frames.last().unwrap().at != 1.0
            || frames.windows(2).any(|p| p[0].at >= p[1].at)
        {
            return Err(invalid(
                "Provide 2 to 256 strictly increasing keyframes from at=0 to at=1.",
            ));
        }
        if let Some(value) = &frames.last().unwrap().easing {
            Easing::parse(value)?;
        }
        let mut ordered: Vec<_> = frames.iter().collect();
        if self.reverse {
            ordered.reverse();
        }
        let mut times = Vec::new();
        let mut easings = Vec::new();
        let mut intervals = Vec::new();
        for f in &ordered {
            let at = if self.reverse { 1.0 - f.at } else { f.at };
            let t = (self.start_ms as f64 + at * duration as f64) / total as f64;
            if times.last().is_some_and(|&prev| prev >= t) {
                return Err(invalid("Keyframes are too close to resolve."));
            }
            times.push(t);
        }
        for pair in ordered.windows(2) {
            let f = if self.reverse { pair[1] } else { pair[0] };
            let ease = Easing::parse(f.easing.as_deref().unwrap_or("linear"))?;
            easings.push(if self.reverse { ease.reversed() } else { ease });
            intervals.push(Pair::parse(&pair[0].svg, &pair[1].svg)?);
        }
        Ok(Motion {
            times,
            easings,
            intervals,
        })
    }
}

impl Motion {
    fn sample(&self, t: f64) -> (&Pair, f64) {
        let i = self
            .times
            .partition_point(|&s| s <= t)
            .saturating_sub(1)
            .min(self.intervals.len() - 1);
        let x = ((t - self.times[i]) / (self.times[i + 1] - self.times[i])).clamp(0., 1.);
        (&self.intervals[i], self.easings[i].sample(x))
    }

    fn emit(&self, out: &mut String, clock: &str) {
        let first = &self.intervals[0];
        let lead = self.times[0] > 0.;
        let tail = *self.times.last().unwrap() < 1.;
        let mut times: Vec<_> = self.times.iter().map(f64::to_string).collect();
        let mut splines: Vec<_> = self.easings.iter().map(Easing::spline).collect();
        if lead {
            times.insert(0, "0".to_owned());
            splines.insert(0, Easing::default().spline());
        }
        if tail {
            times.push("1".to_owned());
            splines.push(Easing::default().spline());
        }
        let mut timing = format!(r#"keyTimes="{}" "#, times.join(";"));
        if self.easings.iter().all(|e| *e == Easing::default()) {
            timing.push_str(r#"calcMode="linear""#);
        } else {
            write!(
                timing,
                r#"calcMode="spline" keySplines="{}""#,
                splines.join(";")
            )
            .unwrap();
        }
        for (i, p) in first.paths.iter().enumerate() {
            let d = p.from.sample(&p.to, 0.);
            write_path(out, &d, &p.style);
            let mut values = vec![d];
            for interval in &self.intervals {
                let q = &interval.paths[i];
                values.push(q.from.sample(&q.to, 1.));
            }
            if lead {
                values.insert(0, values[0].clone());
            }
            if tail {
                values.push(values.last().unwrap().clone());
            }
            writeln!(
                out,
                ">\n    <animate attributeName=\"d\" values=\"{}\" {timing} {clock}/>\n  </path>",
                values.join(";")
            )
            .unwrap();
        }
    }
}

pub struct Timeline {
    tracks: Vec<Motion>,
    viewport: [f64; 4],
    duration: u32,
    delay: u32,
    repeat: bool,
}

impl Timeline {
    pub fn frame(&self, t: f64) -> String {
        let mut out = header(self.viewport);
        for track in &self.tracks {
            let (pair, local) = track.sample(t);
            for p in &pair.paths {
                write_path(&mut out, &p.from.sample(&p.to, local), &p.style);
                out.push_str("/>\n");
            }
        }
        out.push_str("</svg>\n");
        out
    }

    pub fn animate(&self) -> String {
        let mut out = header(self.viewport);
        let mut clock = format!(
            r#"dur="{}ms" begin="{}ms" fill="freeze""#,
            self.duration, self.delay
        );
        if self.repeat {
            clock.push_str(r#" repeatCount="indefinite""#);
        }
        for track in &self.tracks {
            track.emit(&mut out, &clock);
        }
        out.push_str("</svg>\n");
        out
    }
}
