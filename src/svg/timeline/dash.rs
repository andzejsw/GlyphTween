//! SVG combines start and end into dash length, and start and offset into
//! dash phase. Only synthesize a shared grid when those clocks differ.
use super::{Easing, Error, Pose, TRIM, channel::Channel, invalid};
use std::collections::BTreeMap;

pub(super) const SVG_DASH: &str = "__svg_dash";

#[derive(Clone, Copy)]
struct Curve<'a> {
    keys: &'a [f64],
    values: &'a [Pose],
    easing: &'a [Easing],
    get: fn(&Pose) -> f64,
}

impl Curve<'_> {
    fn changes(self) -> bool {
        self.values
            .iter()
            .any(|p| (self.get)(p) != (self.get)(&self.values[0]))
    }

    fn interval(self, t: f64) -> usize {
        self.keys
            .partition_point(|&key| key <= t)
            .saturating_sub(1)
            .min(self.easing.len() - 1)
    }

    fn local(self, i: usize, t: f64) -> f64 {
        ((t - self.keys[i]) / (self.keys[i + 1] - self.keys[i])).clamp(0., 1.)
    }

    fn at(self, t: f64) -> f64 {
        let i = self.interval(t);
        let x = self.easing[i].sample(self.local(i, t));
        let a = (self.get)(&self.values[i]);
        let b = (self.get)(&self.values[i + 1]);
        if x == 1. { b } else { a + (b - a) * x }
    }

    fn error(self, a: f64, b: f64) -> f64 {
        let i = self.interval(a);
        let delta = (self.get)(&self.values[i + 1]) - (self.get)(&self.values[i]);
        delta.abs() * self.easing[i].chord_error(self.local(i, a), self.local(i, b))
    }
}

// A constant component accepts any timing curve. Preserve a whole shared
// easing, and fall back to bounded subdivision for mixed or partial curves.
fn shared_interval(curves: [Curve<'_>; 3], a: f64, b: f64) -> Option<Easing> {
    let linear = Easing::default();
    let mut chosen: Option<Easing> = None;
    for curve in curves {
        let i = curve.interval(a);
        if (curve.get)(&curve.values[i]) == (curve.get)(&curve.values[i + 1]) {
            continue;
        }
        let easing = curve.easing[i];
        if easing != linear && (curve.keys[i] != a || curve.keys[i + 1] != b) {
            return None;
        }
        match chosen {
            Some(prev) if prev != easing => return None,
            Some(_) => {}
            None => chosen = Some(easing),
        }
    }
    Some(chosen.unwrap_or(linear))
}

struct Builder<'a> {
    curves: [Curve<'a>; 3],
    ordered_ends: bool,
    output: Channel,
}

impl Builder<'_> {
    fn append(&mut self, t: f64) -> Result<(), Error> {
        if self.output.times.len() >= 256 {
            return Err(invalid(
                "Use simpler trim curves or align trim key times. SVG needs more than 256 dash keys.",
            ));
        }
        let [trim_start, trim_end, trim_offset] = self.curves.map(|c| c.at(t));
        if trim_start > trim_end {
            return Err(crossing());
        }
        self.output.times.push(t);
        self.output.poses.push(Pose {
            trim_start,
            trim_end,
            trim_offset,
            ..Pose::default()
        });
        Ok(())
    }

    fn split(&mut self, a: f64, b: f64, depth: u8) -> Result<(), Error> {
        let [x, y, z] = self.curves.map(|c| c.error(a, b));
        let [start, end, _] = self.curves;
        let gap = |t| end.at(t) - start.at(t);
        let distance = gap(a).min(gap(b));
        if distance < 0. {
            return Err(crossing());
        }
        // An envelope around each chord also detects a crossing between
        // otherwise valid keys. Stop at roundoff when the ends just touch.
        if x + y.max(z) <= 1. / 4096. && (self.ordered_ends || x + y <= distance + 1e-12) {
            return self.append(b);
        }
        let mid = a + (b - a) * 0.5;
        if depth >= 36 || mid <= a || mid >= b {
            return Err(invalid(
                "Separate trim_start and trim_end or use matching trim easing and times.",
            ));
        }
        self.split(a, mid, depth + 1)?;
        self.split(mid, b, depth + 1)
    }
}

fn crossing() -> Error {
    invalid("Keep trim_start at or below trim_end throughout the track, including between keys.")
}

pub(super) fn compile(
    channels: &BTreeMap<String, Channel>,
    times: &[f64],
    poses: &[Pose],
    easings: &[Easing],
) -> Result<Option<Channel>, Error> {
    if !channels.keys().any(|k| k.starts_with("trim_")) {
        return Ok(None);
    }
    let curves = TRIM.map(|(name, get)| match channels.get(name) {
        Some(c) => Curve {
            keys: &c.times,
            values: &c.poses,
            easing: &c.easings,
            get,
        },
        None => Curve {
            keys: times,
            values: poses,
            easing: easings,
            get,
        },
    });
    let [start, end, _] = curves;
    let shared = |c: &Curve<'_>| !c.changes() || (start.keys == c.keys && start.easing == c.easing);
    if !start.changes() || curves[1..].iter().all(shared) {
        for t in start.keys.iter().chain(end.keys) {
            if start.at(*t) > end.at(*t) {
                return Err(crossing());
            }
        }
        return Ok(None);
    }
    let mut keys: Vec<f64> = curves
        .iter()
        .filter(|c| c.changes())
        .flat_map(|c| c.keys.iter().copied())
        .collect();
    keys.sort_by(f64::total_cmp);
    keys.dedup();
    let mut builder = Builder {
        curves,
        // With identical easing and times the endpoints cannot cross
        // inside an interval. A varying offset can still require sampling.
        ordered_ends: shared(&end),
        output: Channel {
            native: Default::default(),
            sampled_dash: false,
            approximations: Default::default(),
            times: vec![],
            poses: vec![],
            easings: vec![],
        },
    };
    builder.append(keys[0])?;
    for range in keys.windows(2) {
        let (a, b) = (range[0], range[1]);
        if let Some(easing) = shared_interval(curves, a, b) {
            builder.append(b)?;
            builder.output.easings.push(easing);
        } else {
            builder.output.sampled_dash = true;
            builder.split(a, b, 0)?;
            let out = &mut builder.output;
            out.easings.resize(out.times.len() - 1, Easing::default());
        }
    }
    Ok(Some(builder.output))
}
