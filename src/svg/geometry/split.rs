//! Split a convex fill into two pieces using a gap between target outlines.

use super::{Error, Geometry, MAX_COMMANDS, Segment};
use kurbo::Vec2;

type Vertex = [f64; 2];

fn unsupported(hint: &str) -> Error {
    Error::unsupported("UNSUPPORTED_SPLIT", hint)
}

fn vector(a: Vertex, b: Vertex) -> Vec2 {
    Vec2::new(b[0] - a[0], b[1] - a[1])
}

// Equal turn signs alone would admit a star or a polygon traced twice.
// With consistent turns, a single circuit changes vertical direction twice.
fn convex(vertices: &[Vertex]) -> bool {
    let n = vertices.len();
    let mut winding = 0.0;
    let mut changes = 0;
    for i in 0..n {
        let a = vector(vertices[i], vertices[(i + 1) % n]);
        let b = vector(vertices[(i + 1) % n], vertices[(i + 2) % n]);
        if (a.y > 0.0) != (b.y > 0.0) {
            changes += 1;
        }
        let turn = a.cross(b);
        if turn == 0.0 {
            if a.dot(b) <= 0.0 {
                return false;
            }
        } else if winding == 0.0 {
            winding = turn.signum();
        } else if winding != turn.signum() {
            return false;
        }
    }
    changes == 2 && winding != 0.0
}

fn polygon(segments: &[Segment]) -> Result<Vec<Vertex>, Error> {
    let closed = || unsupported("Use one closed polygon on one side and two on the other.");
    let [Segment::Move(origin), edges @ .., Segment::Close] = segments else {
        return Err(closed());
    };
    let mut vertices = vec![*origin];
    let mut prev = *origin;
    for edge in edges {
        let Segment::Cubic([x1, y1, x2, y2, x, y]) = *edge else {
            return Err(closed());
        };
        let end = [x, y];
        let controls = [[x1, y1], [x2, y2]];
        if end == prev && controls == [prev; 2] {
            continue;
        }
        // Both controls must lie on the finite chord. A collinear control
        // beyond an endpoint could change the outline when straightened.
        let chord = vector(prev, end);
        let len2 = chord.hypot2();
        if len2 == 0.0
            || controls.iter().any(|&p| {
                let offset = vector(prev, p);
                let scale = (chord.x * offset.y).abs() + (chord.y * offset.x).abs();
                chord.cross(offset).abs() > 1e-12 * scale
                    || !(0.0..=len2).contains(&chord.dot(offset))
            })
        {
            return Err(unsupported(
                "Split curved outlines manually. Automatic splitting needs straight edges.",
            ));
        }
        vertices.push(end);
        prev = end;
    }
    if vertices.last() == Some(origin) {
        vertices.pop();
    }
    if !convex(&vertices) {
        return Err(unsupported(
            "Use simple convex polygons with nonzero area, or split the outlines manually.",
        ));
    }
    Ok(vertices)
}

fn bounds(points: &[Vertex], axis: usize) -> (f64, f64) {
    let start = points[0][axis];
    points.iter().fold((start, start), |(lo, hi), p| {
        (lo.min(p[axis]), hi.max(p[axis]))
    })
}

// Return the gap midpoint as a fraction of the combined target extent.
// Keep track of target order independently of its winding.
fn gap(a: &[Vertex], b: &[Vertex]) -> Result<(usize, f64, bool), Error> {
    let mut gap = None;
    for axis in 0..2 {
        let (mut first, mut second) = (bounds(a, axis), bounds(b, axis));
        let reversed = second.0 < first.0;
        if reversed {
            std::mem::swap(&mut first, &mut second);
        }
        if first.1 < second.0 {
            if gap.is_some() {
                return Err(unsupported(
                    "The target has gaps on both axes. Split the source manually to choose a direction.",
                ));
            }
            let fraction = (first.1.midpoint(second.0) - first.0) / (second.1 - first.0);
            gap = Some((axis, fraction, reversed));
        }
    }
    gap.ok_or_else(|| {
        unsupported(
            "Separate the two target bounds along one axis. Split holes, touching or overlapping outlines manually.",
        )
    })
}

fn cut(points: &[Vertex], axis: usize, at: f64) -> [Vec<Vertex>; 2] {
    let mut low = Vec::new();
    let mut high = Vec::new();
    for (i, &p) in points.iter().enumerate() {
        let q = points[(i + 1) % points.len()];
        if p[axis] <= at {
            low.push(p);
        }
        if p[axis] >= at {
            high.push(p);
        }
        if (p[axis] < at && q[axis] > at) || (p[axis] > at && q[axis] < at) {
            // Share the exact same intersection on both sides of the seam.
            let t = (at - p[axis]) / (q[axis] - p[axis]);
            let other = 1 - axis;
            let mut point = [at; 2];
            point[other] = p[other] + (q[other] - p[other]) * t;
            low.push(point);
            high.push(point);
        }
    }
    [low, high]
}

impl Geometry {
    pub(in crate::svg) fn split_for(&mut self, target: &Self) -> Result<(), Error> {
        let source = polygon(&self.0)?;
        let mut paths = target.0.split_inclusive(|s| matches!(s, Segment::Close));
        let (Some(a), Some(b), None) = (paths.next(), paths.next(), paths.next()) else {
            return Err(unsupported("Provide two separate closed target polygons."));
        };
        let targets = [polygon(a)?, polygon(b)?];
        let (axis, fraction, reversed) = gap(&targets[0], &targets[1])?;
        let (lo, hi) = bounds(&source, axis);
        let at = lo + fraction * (hi - lo);
        let mut pieces = cut(&source, axis, at);
        if reversed {
            pieces.swap(0, 1);
        }
        let mut result = Vec::new();
        for (mut piece, target) in pieces.into_iter().zip(targets) {
            if !convex(&piece) {
                return Err(unsupported(
                    "The cut produces a degenerate polygon. Split the source manually.",
                ));
            }
            // Match a triangular piece to a quadrilateral by letting its tip
            // open into two corners. This keeps the shared edge intact.
            if piece.len() == 3 && target.len() == 4 {
                let tip = piece.iter().position(|p| p[axis] != at).unwrap();
                piece.insert(tip + 1, piece[tip]);
            }
            result.push(Segment::Move(piece[0]));
            for pair in piece.windows(2) {
                let mut edge = Segment::Line(pair[1]);
                edge.elevate(pair[0]);
                result.push(edge);
            }
            result.push(Segment::Close);
        }
        if result.len() > MAX_COMMANDS {
            return Err(Error::unsupported(
                "TOO_MANY_COMMANDS",
                format!("Simplify the split outlines to at most {MAX_COMMANDS} commands."),
            ));
        }
        self.0 = result;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(d: &str) -> Geometry {
        Geometry::parse_normalized(d, &mut 0, svgtypes::Transform::default(), true).unwrap()
    }

    fn split(source: &str, target: &str, expected: &str) {
        let mut path = geometry(source);
        path.split_for(&geometry(target)).unwrap();
        let pieces = geometry(expected);
        assert_eq!(path.sample(&path, 0.0), pieces.sample(&pieces, 0.0));
    }

    const PLAY: &str = "M6 4 L18 12 L6 20 Z";
    const PAUSE: &str = "M6 4 H10 V20 H6 Z M14 4 H18 V20 H14 Z";

    #[test]
    fn play_triangle_shares_one_edge_in_opposite_directions() {
        split(
            PLAY,
            PAUSE,
            "M6 4 L12 8 L12 16 L6 20 Z M12 8 L18 12 L18 12 L12 16 Z",
        );
    }

    #[test]
    fn offset_horizontal_cut_keeps_target_order_and_source_winding() {
        split(
            "M-2 2 V42 H8 V2 H-2 Z",
            "M0 10 V25 H6 V10 Z M0 5 V6 H6 V5 Z",
            "M-2 8 V42 H8 V8 Z M-2 2 V8 H8 V2 Z",
        );
    }

    #[test]
    fn straight_cubics_and_a_cut_through_vertices_need_no_extra_points() {
        split(
            "M0 0 C0 0 1 -1 2 -2 L4 0 L2 2 Z",
            "M0 0 L1 1 L0 2 Z M3 0 L4 1 L3 2 Z",
            "M0 0 L2 -2 L2 2 Z M2 -2 L4 0 L2 2 Z",
        );
    }

    #[test]
    fn triangular_halves_keep_horizontal_seam_and_expand_opposite_tips() {
        split(
            "M1 -3 L-4 0 L2 3 L4 0 Z",
            "M0 1 V4 H6 V1 Z M0 -4 V-1 H6 V-4 Z",
            "M-4 0 L2 3 L2 3 L4 0 Z M1 -3 L1 -3 L-4 0 L4 0 Z",
        );
    }

    #[test]
    fn unsafe_source_is_rejected_without_mutation() {
        for data in [
            "M0 0 L2 2 L4 0",
            "M0 0 L2 2 L4 4 Z",
            "M0 0 H4 V4 L2 1 L0 4 Z",
            "M0 0 C1 1 3 1 4 0 V4 H0 Z",
            "M0 0 C-1 0 3 0 4 0 V4 H0 Z",
            "M0 0 C1 0.1 3 0.1 1e12 0 V4 H0 Z",
            "M0 0 H4 V4 H0 Z M1 1 V2 H2 V1 Z",
            "M0 -5 L3 4 L-5 -2 L5 -2 L-3 4 Z",
            "M0 0 H2 V2 H0 V0 H2 V2 H0 Z",
        ] {
            let mut path = geometry(data);
            let before = path.sample(&path, 0.0);
            let error = path.split_for(&geometry(PAUSE)).unwrap_err();
            assert_eq!(error.code, "UNSUPPORTED_SPLIT", "{data}");
            assert_eq!(path.sample(&path, 0.0), before);
        }
    }

    #[test]
    fn targets_need_two_separate_polygons_and_one_clear_gap() {
        for data in [
            "M0 0 H5 V5 H0 Z",
            "M0 0 H5 V5 H0 Z M1 1 V2 H2 V1 Z",
            "M0 0 H5 V5 H0 Z M3 3 H8 V8 H3 Z",
            "M0 0 H5 V5 H0 Z M5 0 H8 V5 H5 Z",
            "M0 0 H5 V5 H0 Z M6 6 H8 V8 H6 Z",
            "M0 0 H5 V5 H0 Z M6 0 H8 V5 H6",
            "M0 0 H5 V5 H0 Z M6 0 Q7 5 8 0 V5 H6 Z",
            "M0 0 H5 V5 H0 Z M6 0 H8 H6 Z",
        ] {
            let error = geometry(PLAY).split_for(&geometry(data)).unwrap_err();
            assert_eq!((error.code, error.exit), ("UNSUPPORTED_SPLIT", 3), "{data}");
        }
    }
}
