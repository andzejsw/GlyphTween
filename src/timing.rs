//! Shared timing curves for sampled frames and SVG keySplines.
pub(crate) mod curve;
pub(crate) mod native;
mod segments;
use crate::Error;
pub(crate) use segments::{Approximations, reverse_name, segments, segments_for_poses};

#[derive(Clone, Debug, Copy, PartialEq, Default)]
pub struct Easing(Option<[f64; 4]>);

impl Easing {
    pub fn parse(s: &str) -> Result<Self, Error> {
        let invalid = || {
            Error::invalid(
                "INVALID_EASING",
                "Use a timing preset or cubic-bezier(x1,y1,x2,y2) with four numbers between 0 and 1.",
            )
        };
        let points = match s.trim() {
            "linear" => return Ok(Self::default()),
            "ease" => [0.25, 0.1, 0.25, 1.0],
            "ease-in" => [0.42, 0.0, 1.0, 1.0],
            "ease-out" => [0.0, 0.0, 0.58, 1.0],
            "ease-in-out" => [0.42, 0.0, 0.58, 1.0],
            "fast-out-slow-in" => [0.4, 0.0, 0.2, 1.0],
            "fast-out-linear-in" => [0.4, 0.0, 1.0, 1.0],
            "linear-out-slow-in" => [0.0, 0.0, 0.2, 1.0],
            // Degree-elevated quadratics, with x(u) = u.
            "accelerate" => [1. / 3., 0., 2. / 3., 1. / 3.],
            "decelerate" => [1. / 3., 2. / 3., 2. / 3., 1.],
            custom => {
                let args = custom
                    .strip_prefix("cubic-bezier(")
                    .and_then(|s| s.strip_suffix(')'))
                    .ok_or_else(invalid)?;
                let mut values = args.split(',');
                let mut points = [0.0; 4];
                for p in &mut points {
                    let value = values
                        .next()
                        .ok_or_else(invalid)?
                        .trim()
                        .parse::<f64>()
                        .map_err(|_| invalid())?;
                    if !(0.0..=1.0).contains(&value) {
                        return Err(invalid());
                    }
                    *p = value.abs(); // Canonicalize negative zero.
                }
                if values.next().is_some() {
                    return Err(invalid());
                }
                points
            }
        };
        Ok(Self(Some(points)))
    }

    pub fn spline(&self) -> String {
        let [x1, y1, x2, y2] = self.0.unwrap_or([0., 0., 1., 1.]);
        format!("{x1} {y1} {x2} {y2}")
    }

    pub fn reversed(&self) -> Self {
        // Keep decimal presets exact, e.g. 1 - 0.42 should print as 0.58.
        fn flip(v: f64) -> f64 {
            let percent = (100. * v).round();
            if percent / 100. == v {
                (100. - percent) / 100.
            } else {
                1. - v
            }
        }
        Self(
            self.0
                .map(|[a, b, c, d]| [flip(c), flip(d), flip(a), flip(b)]),
        )
    }

    // The difference between the cubic and its chord is itself a cubic in
    // parameter space, with zero endpoints. Bound it by the two interior
    // control values after restricting the segment to [a,b].
    pub(crate) fn chord_error(&self, a: f64, b: f64) -> f64 {
        let Some([x1, y1, x2, y2]) = self.0 else {
            return 0.;
        };
        if a >= b || (x1 == y1 && x2 == y2) {
            return 0.;
        }
        let (u, v) = (parameter(a, x1, x2), parameter(b, x1, x2));
        let dy = bezier(v, y1, y2) - bezier(u, y1, y2);
        let control = |t: f64| {
            let s = 1. - t;
            let tangent = |p: f64, q: f64| s * s * p + 2. * s * t * (q - p) + t * t * (1. - q);
            let dx = (v - u) * tangent(x1, x2) / (b - a);
            ((v - u) * tangent(y1, y2) - dx * dy).abs()
        };
        // Timing controls lie in the unit square, so the curve is monotone.
        control(u).max(control(v)).min(dy.abs())
    }

    pub fn sample(&self, t: f64) -> f64 {
        let Some([x1, y1, x2, y2]) = self.0 else {
            return t;
        };
        if t == 0. || t == 1. || (x1 == y1 && x2 == y2) {
            return t;
        }

        bezier(parameter(t, x1, x2), y1, y2).clamp(0., 1.)
    }
}

fn parameter(t: f64, x1: f64, x2: f64) -> f64 {
    if t == 0. || t == 1. || (x1 == 1. / 3. && x2 == 2. / 3.) {
        return t;
    }
    // Bisect in parameter space. A small x residual alone isn't enough
    // near a vertical tangent, where y can still change appreciably.
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..48 {
        let u = (lo + hi) * 0.5;
        let v = 1. - u;
        // Evaluate from the nearest endpoint, or around the flat point
        // of x1=1, x2=0, to avoid subtracting almost equal coordinates.
        let residual = if t > 0.75 {
            (1. - t) - bezier(v, 1. - x2, 1. - x1)
        } else if t >= 0.25 && x1 > 0.9 && x2 < 0.1 {
            4. * (u - 0.5).powi(3) + 3. * u * v * ((x1 - 1.) * v + x2 * u) - (t - 0.5)
        } else {
            bezier(u, x1, x2) - t
        };
        if residual == 0.0 {
            return u;
        }
        if residual < 0. {
            lo = u;
        } else {
            hi = u;
        }
    }
    (lo + hi) * 0.5
}

fn bezier(u: f64, a: f64, b: f64) -> f64 {
    let v = 1. - u;
    3. * u * v * (v * a + u * b) + u * u * u
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_match_svg_and_reverse_in_time() {
        assert_eq!(Easing::default().spline(), "0 0 1 1");
        assert_eq!(Easing::parse("ease-in-out").unwrap().sample(0.5), 0.5);
        assert_eq!(
            Easing::parse("ease-in").unwrap().reversed().spline(),
            "0 0 0.58 1"
        );
        for name in [
            "linear",
            "ease",
            "ease-in",
            "ease-out",
            "ease-in-out",
            "cubic-bezier(.08, .3, 0.7, 1)",
        ] {
            let easing = Easing::parse(name).unwrap();
            for t in [0., 0.2, 0.5, 0.83, 1.] {
                assert!((easing.sample(t) + easing.reversed().sample(1. - t) - 1.).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn inverts_x_even_at_vertical_tangents() {
        let ease = Easing::parse("ease").unwrap();
        assert!((ease.sample(0.5) - 0.802403388).abs() < 1e-8);
        let flat = Easing::parse("cubic-bezier(1,0,0,1)").unwrap();
        assert!((flat.sample(0.5) - 0.5).abs() < 1e-8);
        let cube = Easing::parse("cubic-bezier(0,1,0,1)").unwrap();
        assert!((cube.sample(1e-12) - (1. - 0.9999_f64.powi(3))).abs() < 1e-8);
    }

    #[test]
    fn rejects_unknown_nonfinite_and_malformed_curves() {
        for s in [
            "bounce",
            "cubic-bezier(0,NaN,0,1)",
            "cubic-bezier(0,1.1,0,1)",
            "cubic-bezier(0,1,0)",
            "cubic-bezier(0,1,0,1,0)",
        ] {
            assert_eq!(Easing::parse(s).unwrap_err().code, "INVALID_EASING");
        }
    }
}
