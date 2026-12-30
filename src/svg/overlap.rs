//! A second separation test for strokes with overlapping bounding boxes.
//! Only split paint when every pair of centerline curves provably clears
//! the cap/join padding. Unresolved pairs keep the existing compound path.
use super::Geometry;
use kurbo::{CubicBez, ParamCurve, Rect};

pub(super) fn proved(a: &Geometry, b: &Geometry, padding: f64, budget: &mut usize) -> bool {
    if a.stats().0 + b.stats().0 > *budget {
        return false;
    }
    let left = a.as_bez_path();
    let right = b.as_bez_path();
    left.segments().all(|p| {
        right
            .segments()
            .all(|q| separate(p.to_cubic(), q.to_cubic(), padding, 0, budget))
    })
}

fn hull(c: CubicBez) -> Rect {
    Rect::from_points(c.p0, c.p3).union_pt(c.p1).union_pt(c.p2)
}

fn separate(a: CubicBez, b: CubicBez, padding: f64, depth: u8, budget: &mut usize) -> bool {
    if *budget == 0 || depth == 20 {
        return false;
    }
    *budget -= 1;
    let (u, v) = (hull(a), hull(b));
    let gap_x = (u.x0 - v.x1).max(v.x0 - u.x1).max(0.);
    let gap_y = (u.y0 - v.y1).max(v.y0 - u.y1).max(0.);
    // Include a margin for the rounding error in recursively bisected hulls.
    let scale = [u.x0, u.x1, u.y0, u.y1, v.x0, v.x1, v.y0, v.y1]
        .into_iter()
        .map(f64::abs)
        .fold(1., f64::max);
    if gap_x.hypot(gap_y) > padding + scale * 64. * f64::EPSILON {
        return true;
    }
    let (split, other) = if u.width().max(u.height()) >= v.width().max(v.height()) {
        (a, b)
    } else {
        (b, a)
    };
    let (l, r) = split.subdivide();
    separate(l, other, padding, depth + 1, budget) && separate(r, other, padding, depth + 1, budget)
}
