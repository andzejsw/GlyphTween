//! Custom timing curves use absolute
//! (elapsed time, progress) points, while timeline easing is local to a key pair.
use crate::Error;
use kurbo::{CubicBez, ParamCurve, ParamCurveExtrema, Point};
use svgtypes::{SimplePathSegment as Segment, SimplifyingPathParser};

pub(crate) struct Curve(Vec<CubicBez>);

// Represent a polynomial of elapsed time with evenly spaced x controls.
fn polynomial(start: f64, end: f64, y: [f64; 4]) -> CubicBez {
    let step = (end - start) / 3.;
    CubicBez::new(
        (start, y[0]),
        (start + step, y[1]),
        (end - step, y[2]),
        (end, y[3]),
    )
}

// Android's rounded bounce constants leave small jumps at the joins and
// the final endpoint. Only bridge the last millionth before each jump.
// Elsewhere the degree-elevated quadratics reproduce the source exactly.
fn bounce() -> Curve {
    const SCALE: f64 = 1.1226;
    let mut parts = Vec::new();
    let mut start = 0.;
    let mut last = None;
    for (end, center, base) in [
        (0.3535, 0., 0.),
        (0.7408, 0.54719, 0.7),
        (0.9644, 0.8526, 0.9),
        (SCALE, 1.0435, 0.95),
    ] {
        let y = |x: f64| 8. * (x - center).powi(2) + base;
        let stop = end - 1e-6 * SCALE;
        if let Some((x, v)) = last {
            parts.push(polynomial(x, start / SCALE, [v, v, y(start), y(start)]))
        }
        let step = (stop - start) / 3.;
        parts.push(polynomial(
            start / SCALE,
            stop / SCALE,
            [
                y(start),
                y(start) + 16. * (start - center) * step,
                y(stop) - 16. * (stop - center) * step,
                y(stop),
            ],
        ));
        last = Some((stop / SCALE, y(stop)));
        start = end;
    }
    let (x, v) = last.unwrap();
    parts.push(polynomial(x, 1., [v, v, 1., 1.]));
    Curve::cubics(parts)
}

fn parameter_at(p: CubicBez, x: f64) -> f64 {
    let width = p.p3.x - p.p0.x;
    super::parameter(
        ((x - p.p0.x) / width).clamp(0., 1.),
        (p.p1.x - p.p0.x) / width,
        (p.p2.x - p.p0.x) / width,
    )
}

// keySplines controls are relative to the endpoints. The endpoints
// themselves may lie outside 0..1, and progress may decrease.
fn normalized(p: CubicBez) -> Option<String> {
    let d = p.p3 - p.p0;
    let a = p.p1 - p.p0;
    let b = p.p2 - p.p0;
    if d.y == 0. && a.y == 0. && b.y == 0. {
        return Some("linear".into());
    }
    let controls = [a.x / d.x, a.y / d.y, b.x / d.x, b.y / d.y];
    if !controls.iter().all(|v| (-1e-12..=1. + 1e-12).contains(v)) {
        return None;
    }
    let [x1, y1, x2, y2] = controls.map(|v| v.clamp(0., 1.).abs());
    Some(format!("cubic-bezier({x1},{y1},{x2},{y2})"))
}

impl Curve {
    // Fit the half-cosine with cubic Hermite intervals. The maximum error is
    // bounded by (pi^4 / 2) * (1/8)^4 / 384, below 0.000031 progress.
    pub fn cosine() -> Self {
        use std::f64::consts::PI;
        let mut parts = Vec::with_capacity(8);
        let (mut value, mut handle) = (0., 0.);
        for i in 1..=8 {
            let t = f64::from(i) / 8.;
            let (s, c) = (PI * t).sin_cos();
            let next = if i == 4 { 0.5 } else { (1. - c) * 0.5 };
            let slope = if i == 8 { 0. } else { s * PI / 48. };
            parts.push(polynomial(
                t - 0.125,
                t,
                [value, value + handle, next - slope, next],
            ));
            (value, handle) = (next, slope);
        }
        Self(parts)
    }

    pub fn parse(preset: &str) -> Result<Self, Error> {
        match preset {
            // t²(3t−2), its time reverse, and the two half-duration
            // tension-3 polynomials of AnticipateOvershootInterpolator.
            "ANTICIPATE" => Ok(Self::cubics(vec![polynomial(
                0.,
                1.,
                [0., 0., -2. / 3., 1.],
            )])),
            "OVERSHOOT" => Ok(Self::cubics(vec![polynomial(
                0.,
                1.,
                [0., 5. / 3., 1., 1.],
            )])),
            "ANTICIPATE_OVERSHOOT" => Ok(Self::cubics(vec![
                polynomial(0., 0.5, [0., 0., -0.5, 0.5]),
                polynomial(0.5, 1., [0.5, 1.5, 1., 1.]),
            ])),
            "BOUNCE" => Ok(bounce()),
            path if path.trim_start().starts_with(['M', 'm']) => custom(path),
            _ => Err(Error::unsupported(
                "UNSUPPORTED_INTERPOLATOR",
                "Use a supported easing preset or a path from M0 0 to 1 1.",
            )),
        }
    }

    fn cubics(parts: Vec<CubicBez>) -> Self {
        let mut spans = Vec::new();
        for p in parts {
            if normalized(p).is_some() {
                spans.push(p);
                continue;
            }
            // Extrema are Bézier parameters. Each join must use x(u),
            // not u itself, for time. Split even a bump with equal ends.
            let mut start = 0.;
            for u in p.extrema().into_iter().chain([1.]) {
                let piece = p.subsegment(start..u);
                if piece.p3.x <= piece.p0.x || (u < 1. && piece.p3.x >= p.p3.x) {
                    continue;
                }
                if normalized(piece).is_some() {
                    spans.push(piece);
                } else {
                    // A monotone curve can still have controls outside its
                    // endpoint box. At a minimum of the signed derivative,
                    // subdivision makes the two adjacent derivative controls
                    // equal, so both new control polygons are monotone.
                    let a = piece.p1 - piece.p0;
                    let b = piece.p2 - piece.p1;
                    let c = piece.p3 - piece.p2;
                    let mut cuts = [
                        1.,
                        (a.x - b.x) / (a.x - 2. * b.x + c.x),
                        (a.y - b.y) / (a.y - 2. * b.y + c.y),
                    ];
                    cuts.sort_by(f64::total_cmp);
                    let mut lo = 0.;
                    for hi in cuts {
                        if hi > lo && hi <= 1. {
                            let sub = piece.subsegment(lo..hi);
                            if sub.p3.x > sub.p0.x && (hi == 1. || sub.p3.x < piece.p3.x) {
                                spans.push(sub);
                                lo = hi;
                            }
                        }
                    }
                }
                start = u;
            }
        }
        Self(spans)
    }

    pub fn joints(&self) -> impl Iterator<Item = f64> + '_ {
        self.0.iter().skip(1).map(|p| p.p0.x)
    }

    // Clamping just the extrema changes the motion all the way to the
    // next key. Add the precise crossing of each channel's limit instead.
    pub fn crossings(&self, progress: f64, times: &mut Vec<f64>) {
        for &p in &self.0 {
            let height = p.p3.y - p.p0.y;
            let y = (progress - p.p0.y) / height;
            if y > 0. && y < 1. {
                let u = super::parameter(y, (p.p1.y - p.p0.y) / height, (p.p2.y - p.p0.y) / height);
                let x = p.eval(u).x;
                if x > p.p0.x && x < p.p3.x {
                    times.push(x);
                }
            }
        }
    }

    pub fn exact(&self, start: f64, end: f64) -> Option<String> {
        let p = *self.0.iter().find(|p| p.p0.x <= start && p.p3.x >= end)?;
        if p.p0.x == start && p.p3.x == end {
            normalized(p)
        } else {
            normalized(p.subsegment(parameter_at(p, start)..parameter_at(p, end)))
        }
    }

    pub fn sample(&self, t: f64) -> f64 {
        if t == 0. || t == 1. {
            return t;
        }
        let p = self.0[self.0.partition_point(|p| p.p3.x < t)];
        p.eval(parameter_at(p, t)).y
    }
}

fn custom(path: &str) -> Result<Curve, Error> {
    let bad = || {
        Error::invalid(
            "INVALID_INTERPOLATOR",
            "Use an open easing path from M0 0 to 1 1 with 1–32 segments after arc conversion and strictly increasing anchor x values.",
        )
    };
    // The simplifying parser buffers all cubics of an arc up front. Bound
    // radii and endpoint magnitudes before any eccentricity correction.
    if path.contains(['A', 'a']) {
        for command in svgtypes::PathParser::from(path) {
            if let svgtypes::PathSegment::EllipticalArc {
                rx,
                ry,
                x_axis_rotation,
                x,
                y,
                ..
            } = command.map_err(|_| bad())?
                && (![rx, ry]
                    .iter()
                    .all(|v| *v == 0. || (1e-4..=100.).contains(&v.abs()))
                    || ![x, y, x_axis_rotation].iter().all(|v| v.abs() <= 1e4))
            {
                return Err(Error::invalid(
                    "INVALID_INTERPOLATOR",
                    "Use local easing arcs with radii from 0.0001 to 100 and coordinates and rotation within ±10000.",
                ));
            }
        }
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
    Ok(Curve::cubics(parts))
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
    fn monotone_curve_with_an_outlying_control_keeps_exact_subcurves() {
        let curve = Curve::parse("M0 0 C.4 1.1 .6 .8 1 1").unwrap();
        let mut start = 0.;
        for end in curve.joints().chain([1.]) {
            let easing = crate::timing::Easing::parse(&curve.exact(start, end).unwrap()).unwrap();
            let (a, b) = (curve.sample(start), curve.sample(end));
            for u in [0.07, 0.3, 0.8] {
                let expected = curve.sample(start + (end - start) * u);
                assert!((a + (b - a) * easing.sample(u) - expected).abs() < 1e-10);
            }
            start = end;
        }
    }

    #[test]
    fn limits_custom_curve_segments_and_bounds_arcs() {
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
        let arc = Curve::parse("M0 0 A1 1 0 0 1 1 1").unwrap();
        assert!((arc.sample(0.5) - (1. - 0.75f64.sqrt())).abs() < 0.001);
        assert!(Curve::parse("M0 0 A1e100 1 0 0 1 1 1").is_err());
        assert!(Curve::parse("M0 0 A1 1 0 0 1 1 0.8").is_err());
    }
}
