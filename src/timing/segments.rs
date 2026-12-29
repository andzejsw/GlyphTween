//! Split a timing curve into intervals expressible by SVG keySplines.
//! Coordinates in value space may leave [0,1] even though time cannot.
use super::{Easing, curve::Curve};
use crate::Error;

pub(crate) struct Segment {
    pub start: f64,
    pub end: f64,
    pub from: f64,
    pub to: f64,
    pub easing: Easing,
}

pub(crate) fn segments(name: &str, reverse: bool) -> Result<Vec<Segment>, Error> {
    let curve = match name.trim() {
        "anticipate" => Curve::Anticipate,
        "overshoot" => Curve::Overshoot,
        "anticipate-overshoot" => Curve::AnticipateOvershoot,
        "bounce" => Curve::Bounce,
        s if s.starts_with(['M', 'm']) => Curve::parse(s)?,
        s => {
            let easing = Easing::parse(s)?;
            return Ok(vec![Segment {
                start: 0.,
                end: 1.,
                from: 0.,
                to: 1.,
                easing: if reverse { easing.reversed() } else { easing },
            }]);
        }
    };
    let mut joints = vec![0.];
    joints.extend(curve.joints());
    joints.push(1.);
    let mut result = Vec::new();
    let steps = 24.min(255 / (joints.len() - 1));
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
