//! Additional covered collapse points for curved strokes.
use super::{Error, Geometry, align::contours};
use kurbo::{CubicBez, Line, ParamCurve};

fn sample(c: CubicBez, radius: f64, anchors: &mut Vec<Line>) {
    let chord = c.p3 - c.p0;
    let start = c.p1 - c.p0;
    let end = c.p3 - c.p2;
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

impl Geometry {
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
