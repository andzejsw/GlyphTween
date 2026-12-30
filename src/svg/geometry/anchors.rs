//! Additional covered collapse points for curved strokes.
use super::{Error, Geometry, align::contours};
use kurbo::{CubicBez, Line, ParamCurve, Point};

fn sample(c: CubicBez, radius: f64, anchors: &mut Vec<Line>) {
    let chord = c.p3 - c.p0;
    // At a repeated endpoint the first nonzero term is quadratic.
    let start = if c.p1 == c.p0 {
        c.p2 - c.p0
    } else {
        c.p1 - c.p0
    };
    let end = if c.p3 == c.p2 {
        c.p3 - c.p1
    } else {
        c.p3 - c.p2
    };
    // Nonnegative derivative control projections guarantee forward
    // motion throughout the interior. Skip cusps and straight runs.
    if [start, c.p2 - c.p1, end].iter().any(|d| d.dot(chord) < 0.)
        || (start.cross(chord) == 0. && end.cross(chord) == 0.)
    {
        return;
    }
    // For every point of the disk, squared distance to the cubic
    // must decrease inward at both endpoints. Its minimum is then
    // on an interior normal, at distance at most the cap radius.
    let (a, b) = (radius * start.hypot(), radius * end.hypot());
    for i in 1..8 {
        let p = c.eval(f64::from(i) / 8.);
        if (p - c.p0).dot(start) > a && (c.p3 - p).dot(end) > b {
            // Only the samples are covered, never interpolate a chord.
            anchors.push(Line::new(p, p));
        }
    }
}

// A zero-length square cap is axis aligned. Where two perpendicular
// straight strokes cross, its furthest corner is sqrt(2)*radius from
// the crossing. At least one of the two perpendicular distances is
// therefore <= radius. Require enough run on both sides of each stroke
// for the entire square to project inside it, away from the joins.
fn covered_crossing(a: Line, b: Line, radius: f64) -> Option<Point> {
    let (u, v) = (a.p1 - a.p0, b.p1 - b.p0);
    let det = u.cross(v);
    if u.dot(v) != 0. || det == 0. {
        return None;
    }
    let delta = b.p0 - a.p0;
    let t = delta.cross(v) / det;
    let s = delta.cross(u) / det;
    let margin = radius * std::f64::consts::SQRT_2;
    (t.min(1. - t) * u.hypot() > margin && s.min(1. - s) * v.hypot() > margin).then(|| a.eval(t))
}

impl Geometry {
    pub(in crate::svg) fn square_crossing(&self, radius: f64) -> Result<Option<Line>, Error> {
        let mut lines: Vec<Line> = Vec::new();
        let mut budget = 8192usize;
        for path in contours(self)? {
            for c in path.curves {
                let chord = c.p3 - c.p0;
                let controls = [c.p1 - c.p0, c.p2 - c.p1, c.p3 - c.p2];
                if chord.hypot() <= 2. * radius
                    || controls
                        .iter()
                        .any(|d| d.dot(chord) < 0. || d.cross(chord) != 0.)
                {
                    continue;
                }
                let line = Line::new(c.p0, c.p3);
                for &other in &lines {
                    if budget == 0 {
                        return Ok(None);
                    }
                    budget -= 1;
                    if let Some(p) = covered_crossing(line, other, radius) {
                        return Ok(Some(Line::new(p, p)));
                    }
                }
                lines.push(line);
            }
        }
        Ok(None)
    }

    pub(in crate::svg) fn add_curve_anchors(
        &self,
        radius: f64,
        anchors: &mut Vec<Line>,
    ) -> Result<(), Error> {
        for path in contours(self)? {
            for c in path.curves {
                if c.p0 == c.p3 {
                    // A single-cubic loop has no chord. Test each half instead.
                    let (left, right) = c.subdivide();
                    sample(left, radius, anchors);
                    sample(right, radius, anchors);
                } else {
                    sample(c, radius, anchors);
                }
            }
        }
        Ok(())
    }
}
