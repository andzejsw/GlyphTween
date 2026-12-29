//! ShapeShifter block timing. The project's custom curves use absolute
//! (elapsed time, progress) points, while timeline easing is local to a key pair.
use crate::{Error, timing::Easing};
use kurbo::{CubicBez, ParamCurve, Point};
use svgtypes::{SimplePathSegment as Segment, SimplifyingPathParser};

pub(crate) enum Curve {
    Exact(String, Easing),
    Custom(Vec<CubicBez>),
    Cosine,
    Anticipate,
    Overshoot,
    AnticipateOvershoot,
    Bounce,
}

const BOUNCE_SCALE: f64 = 1.1226;
const BOUNCE_ENDS: [f64; 3] = [0.3535, 0.7408, 0.9644];

impl Curve {
    pub fn parse(preset: &str) -> Result<Self, Error> {
        let css = match preset {
            "LINEAR" => "linear",
            "FAST_OUT_SLOW_IN" => "cubic-bezier(0.4,0,0.2,1)",
            "FAST_OUT_LINEAR_IN" => "cubic-bezier(0.4,0,1,1)",
            "LINEAR_OUT_SLOW_IN" => "cubic-bezier(0,0,0.2,1)",
            "ACCELERATE" => {
                "cubic-bezier(0.3333333333333333,0,0.6666666666666666,0.3333333333333333)"
            }
            "DECELERATE" => {
                "cubic-bezier(0.3333333333333333,0.6666666666666666,0.6666666666666666,1)"
            }
            "ACCELERATE_DECELERATE" => return Ok(Self::Cosine),
            "ANTICIPATE" => return Ok(Self::Anticipate),
            "OVERSHOOT" => return Ok(Self::Overshoot),
            "ANTICIPATE_OVERSHOOT" => return Ok(Self::AnticipateOvershoot),
            "BOUNCE" => return Ok(Self::Bounce),
            path if path.trim_start().starts_with(['M', 'm']) => return custom(path),
            _ => {
                return Err(Error::unsupported(
                    "UNSUPPORTED_INTERPOLATOR",
                    "Use a ShapeShifter interpolator preset or a path from M0 0 to 1 1.",
                ));
            }
        };
        Ok(Self::Exact(css.into(), Easing::parse(css)?))
    }

    // Keep joints in the shared timeline even when another property is
    // sampled, so a short segment or the top of a bounce never disappears.
    pub fn joints(&self) -> Vec<f64> {
        match self {
            Self::Custom(parts) => parts.iter().skip(1).map(|p| p.p0.x).collect(),
            Self::Bounce => BOUNCE_ENDS.iter().map(|x| x / BOUNCE_SCALE).collect(),
            Self::AnticipateOvershoot => vec![0.5],
            _ => vec![],
        }
    }

    pub fn exact(&self, start: f64, end: f64) -> Option<String> {
        match self {
            Self::Exact(name, _) if name == "linear" || (start == 0. && end == 1.) => {
                Some(name.clone())
            }
            Self::Custom(parts) => {
                let part = parts.iter().find(|p| p.p0.x == start && p.p3.x == end)?;
                let delta = part.p3 - part.p0;
                let a = part.p1 - part.p0;
                let b = part.p2 - part.p0;
                // SVG keySplines must stay within the unit square. Sample
                // excursions, including equal endpoints with a bump between.
                if delta.y == 0. && a.y == 0. && b.y == 0. {
                    return Some("linear".into());
                }
                let [x1, y1, x2, y2] = [a.x / delta.x, a.y / delta.y, b.x / delta.x, b.y / delta.y];
                [x1, y1, x2, y2, part.p0.y, part.p3.y]
                    .iter()
                    .all(|v| (0.0..=1.0).contains(v))
                    .then(|| format!("cubic-bezier({x1},{y1},{x2},{y2})"))
            }
            _ => None,
        }
    }

    pub fn sample(&self, t: f64) -> f64 {
        // After the block ends the editor uses toValue, including for
        // BOUNCE whose last quadratic is only approximately 1 at t = 1.
        if t == 0. || t == 1. {
            return t;
        }
        match self {
            Self::Exact(_, ease) => ease.sample(t),
            Self::Cosine => 0.5 - 0.5 * (std::f64::consts::PI * t).cos(),
            Self::Anticipate => t * t * (3. * t - 2.),
            Self::Overshoot => 1. + (t - 1.).powi(2) * (3. * t - 1.),
            Self::AnticipateOvershoot => {
                let x = t.min(1. - t);
                let y = 2. * x * x * (8. * x - 3.);
                if t < 0.5 { y } else { 1. - y }
            }
            Self::Bounce => {
                let x = t * BOUNCE_SCALE;
                let (center, base) = match BOUNCE_ENDS.partition_point(|&end| x >= end) {
                    0 => (0., 0.),
                    1 => (0.54719, 0.7),
                    2 => (0.8526, 0.9),
                    _ => (1.0435, 0.95),
                };
                8. * (x - center).powi(2) + base
            }
            Self::Custom(parts) => {
                let p = parts[parts.partition_point(|p| p.p3.x < t)];
                if p.p3.x == t {
                    return p.p3.y;
                }
                // Invert x, retaining y outside [0,1] for anticipation and overshoot.
                let (mut lo, mut hi) = (0., 1.);
                for _ in 0..48 {
                    let mid = (lo + hi) / 2.;
                    let point = p.eval(mid);
                    if point.x == t {
                        return point.y;
                    }
                    if point.x < t { lo = mid } else { hi = mid }
                }
                p.eval((lo + hi) / 2.).y
            }
        }
    }
}

fn custom(path: &str) -> Result<Curve, Error> {
    let bad = || {
        Error::invalid(
            "INVALID_INTERPOLATOR",
            "Use one open easing path from M0 0 to 1 1 with 1–32 line, quadratic or cubic segments and strictly increasing anchor x values.",
        )
    };
    if path.contains(['A', 'a'])
        && svgtypes::PathParser::from(path)
            .any(|s| matches!(s, Ok(svgtypes::PathSegment::EllipticalArc { .. })))
    {
        return Err(Error::unsupported(
            "UNSUPPORTED_INTERPOLATOR",
            "Convert easing arcs to cubic Béziers in ShapeShifter.",
        ));
    }
    let mut parser = SimplifyingPathParser::from(path);
    let Some(Ok(Segment::MoveTo { x, y })) = parser.next() else {
        return Err(bad());
    };
    let mut start = Point::new(x, y);
    let mut parts = Vec::new();
    for segment in parser {
        if parts.len() == 32 {
            return Err(bad());
        }
        let (first, last, end) = match segment.map_err(|_| bad())? {
            Segment::LineTo { x, y } => {
                let end = Point::new(x, y);
                (start.lerp(end, 1. / 3.), start.lerp(end, 2. / 3.), end)
            }
            Segment::Quadratic { x1, y1, x, y } => {
                let end = Point::new(x, y);
                let cp = Point::new(x1, y1);
                (start.lerp(cp, 2. / 3.), end.lerp(cp, 2. / 3.), end)
            }
            Segment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => (Point::new(x1, y1), Point::new(x2, y2), Point::new(x, y)),
            _ => return Err(bad()),
        };
        // The editor rounds to thousandths and confines each control's
        // x coordinate to the range between the rounded anchors.
        let mut points = [start, first, last, end];
        for p in &mut points {
            let round = |v: f64| (v * 1000. + 0.5).floor() / 1000.;
            *p = Point::new(round(p.x), round(p.y));
            if !p.is_finite() || p.y.abs() > 1e12 {
                return Err(bad());
            }
        }
        let [a, mut b, mut c, d] = points;
        if (parts.is_empty() && a != Point::ORIGIN) || a.x >= d.x || d.x > 1. {
            return Err(bad());
        }
        b.x = b.x.clamp(a.x, d.x);
        c.x = c.x.clamp(a.x, d.x);
        parts.push(CubicBez::new(a, b, c, d));
        start = end;
    }
    if parts.last().map(|p| p.p3) != Some(Point::new(1., 1.)) {
        return Err(bad());
    }
    Ok(Curve::Custom(parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_sampling_inverts_time_and_respects_the_editors_control_bounds() {
        // x(u) = u³, y(u) = 3u² - 2u³ after clamping negative control x.
        let curve = Curve::parse("M0 0 C-1 0 0 1 1 1").unwrap();
        assert_eq!(curve.sample(0.125), 0.5);
        assert_eq!(curve.exact(0., 1.).unwrap(), "cubic-bezier(0,0,0,1)");
        let curve = Curve::parse("m0 0 q.25 0 .50 .25 l.50 .75").unwrap();
        assert_eq!(curve.sample(0.5), 0.25);
        assert!((curve.sample(0.25) - 0.0625).abs() < 0.001);
        assert!(Curve::parse("M0 0 L.0004 .1 L1 1").is_err());
    }

    #[test]
    fn limits_custom_curve_segments_and_diagnoses_arcs() {
        let path = |segments| {
            let mut s = "M0 0".to_owned();
            for i in 1..=segments {
                let p = f64::from(i) / f64::from(segments);
                s.push_str(&format!(" L{p} {p}"));
            }
            s
        };
        assert!(Curve::parse(&path(32)).is_ok());
        assert!(Curve::parse(&path(33)).is_err());
        let err = Curve::parse("M0 0 A1 1 0 0 1 1 1").err().unwrap();
        assert_eq!(err.code, "UNSUPPORTED_INTERPOLATOR");
        assert!(err.hint.contains("arcs"));
    }
}
