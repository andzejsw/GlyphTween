//! Split a timing curve into intervals expressible by SVG keySplines.
//! Coordinates in value space may leave [0,1] even though time cannot.
use super::{Easing, curve::Curve};
use crate::{Error, svg::pose::Pose};

pub(crate) struct Segment {
    pub start: f64,
    pub end: f64,
    pub from: f64,
    pub to: f64,
    pub easing: Easing,
    pub approximations: Approximations,
}

// Keep provenance from the actual compiler so preflight does not have to
// re-parse curves or guess whether a particular interval was sampled.
#[derive(Clone, Copy, Default)]
pub(crate) struct Approximations {
    cosine: bool,
    bounce: bool,
    linearized: bool,
}

impl Approximations {
    pub(crate) fn include(&mut self, other: Self) {
        self.cosine |= other.cosine;
        self.bounce |= other.bounce;
        self.linearized |= other.linearized;
    }

    pub(crate) fn codes(self) -> impl Iterator<Item = &'static str> {
        [
            self.cosine.then_some("COSINE_SPLINES"),
            self.bounce.then_some("BOUNCE_SMOOTHING"),
            self.linearized.then_some("LINEARIZED_EASING"),
        ]
        .into_iter()
        .flatten()
    }
}

pub(crate) fn segments(name: &str, reverse: bool) -> Result<Vec<Segment>, Error> {
    build(name, reverse, None)
}

pub(crate) fn segments_for_poses(
    name: &str,
    reverse: bool,
    from: &Pose,
    to: &Pose,
) -> Result<Vec<Segment>, Error> {
    build(name, reverse, Some((from, to)))
}

// Keep arbitrary paths and overshoot presets editable without baking their
// samples into extra keys. Peel exactly one wrapper, never parse recursively.
fn unwrapped(name: &str) -> Option<&str> {
    name.trim().strip_prefix("reversed(")?.strip_suffix(')')
}

pub(crate) fn reverse_name(name: &str) -> String {
    if let Some(inner) = unwrapped(name) {
        return inner.to_owned();
    }
    match name {
        "linear" | "ease-in-out" => name,
        "ease-in" => "ease-out",
        "ease-out" => "ease-in",
        "accelerate" => "decelerate",
        "decelerate" => "accelerate",
        _ => return format!("reversed({name})"),
    }
    .to_owned()
}

fn clamp_joints(curve: &Curve, a: &Pose, b: &Pose, times: &mut Vec<f64>) {
    let mut limit = |from: f64, to: f64, bound: f64| {
        if from != to {
            curve.crossings((bound - from) / (to - from), times);
        }
    };
    for (from, to) in [
        (a.opacity, b.opacity),
        (a.fill_opacity, b.fill_opacity),
        (a.stroke_opacity, b.stroke_opacity),
        (a.trim_start, b.trim_start),
        (a.trim_end, b.trim_end),
    ] {
        limit(from, to, 0.);
        limit(from, to, 1.);
    }
    limit(a.trim_end - a.trim_start, b.trim_end - b.trim_start, 0.);
    if let Some((from, to)) = a.stroke_width.zip(b.stroke_width) {
        limit(from, to, 0.);
    }
    let channels = |s: &str| {
        let c = s.parse::<svgtypes::Color>().unwrap(); // Poses already validated.
        [c.red, c.green, c.blue]
    };
    for (from, to) in [(&a.fill, &b.fill), (&a.stroke, &b.stroke)] {
        if let (Some(a), Some(b)) = (from, to) {
            for (x, y) in channels(a).into_iter().zip(channels(b)) {
                limit(x.into(), y.into(), 0.);
                limit(x.into(), y.into(), 255.);
            }
        }
    }
}

fn build(name: &str, reverse: bool, poses: Option<(&Pose, &Pose)>) -> Result<Vec<Segment>, Error> {
    let (name, reverse) = match unwrapped(name) {
        Some(inner) => (inner, !reverse),
        None => (name, reverse),
    };
    let curve = match name.trim() {
        "accelerate-decelerate" => Curve::cosine(),
        "anticipate" => Curve::parse("ANTICIPATE")?,
        "overshoot" => Curve::parse("OVERSHOOT")?,
        "anticipate-overshoot" => Curve::parse("ANTICIPATE_OVERSHOOT")?,
        "bounce" => Curve::parse("BOUNCE")?,
        s if s.starts_with(['M', 'm']) => Curve::parse(s)?,
        s => {
            let easing = Easing::parse(s)?;
            return Ok(vec![Segment {
                start: 0.,
                end: 1.,
                from: 0.,
                to: 1.,
                easing: if reverse { easing.reversed() } else { easing },
                approximations: Approximations::default(),
            }]);
        }
    };
    let mut joints = vec![0.];
    joints.extend(curve.joints());
    joints.push(1.);
    if let Some((a, b)) = poses {
        let (a, b) = if reverse { (b, a) } else { (a, b) };
        clamp_joints(&curve, a, b, &mut joints);
        joints.sort_by(f64::total_cmp);
        joints.dedup();
    }
    let mut result = Vec::new();
    let steps = (255 / (joints.len() - 1)).clamp(1, 64);
    for times in joints.windows(2) {
        let (start, end) = (times[0], times[1]);
        let exact = curve.exact(start, end);
        let count = if exact.is_some() { 1 } else { steps };
        let easing = Easing::parse(exact.as_deref().unwrap_or("linear"))?;
        let mut a = start;
        for i in 1..=count {
            let b = if i == count {
                end
            } else {
                start + (end - start) * i as f64 / count as f64
            };
            result.push(Segment {
                start: a,
                end: b,
                from: curve.sample(a),
                to: curve.sample(b),
                easing,
                approximations: Approximations {
                    cosine: name.trim() == "accelerate-decelerate",
                    bounce: matches!(name.trim(), "bounce" | "BOUNCE"),
                    linearized: exact.is_none(),
                },
            });
            a = b;
        }
    }
    if reverse {
        result.reverse();
        for seg in &mut result {
            (seg.start, seg.end) = (1. - seg.end, 1. - seg.start);
            (seg.from, seg.to) = (1. - seg.to, 1. - seg.from);
            seg.easing = seg.easing.reversed();
        }
    }
    Ok(result)
}
