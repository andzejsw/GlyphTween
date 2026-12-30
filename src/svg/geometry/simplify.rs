use kurbo::{CubicBez, Point};

const MAX_SPAN: usize = 24;
const FIT_SLACK: f64 = 8. * f64::EPSILON;
const EPS: f64 = 1e-12;

pub(super) fn simplify(curves: &[CubicBez], tolerance: f64, closed: bool) -> Vec<CubicBez> {
    if curves.is_empty() {
        return Vec::new();
    }
    if !tolerance.is_finite() || tolerance < 0.0 {
        return curves.to_vec();
    }

    let n = curves.len();
    if n == 1 {
        return curves.to_vec();
    }

    let min_segments = if closed { 3.min(n) } else { 1 };
    let mut out = Vec::with_capacity(n);
    let mut start = 0;

    while start < n {
        let groups_after = min_segments.saturating_sub(out.len() + 1);
        let max_end = n.saturating_sub(groups_after).max(start + 1);
        let upper = max_end.min(start.saturating_add(MAX_SPAN)).min(n);

        let mut chosen = None;
        let mut end = upper;

        while end > start {
            let span = &curves[start..end];
            if let Some(candidate) = fit_span(span, tolerance) {
                chosen = Some((end, candidate));
                break;
            }
            end -= 1;
        }

        let (next, candidate) = chosen.unwrap_or((start + 1, curves[start]));
        out.push(candidate);
        start = next;
    }

    debug_assert!(out.len() >= min_segments);
    out
}

fn fit_span(span: &[CubicBez], tolerance: f64) -> Option<CubicBez> {
    let first = *span.first()?;
    let last = *span.last()?;

    if span.len() == 1 {
        return Some(first);
    }

    let p0 = first.p0;
    let p3 = last.p3;
    let k = span.len() as f64;

    let sdx = first.p1.x - first.p0.x;
    let sdy = first.p1.y - first.p0.y;
    let edx = last.p3.x - last.p2.x;
    let edy = last.p3.y - last.p2.y;

    let scaled = CubicBez::new(
        p0,
        Point::new(p0.x + sdx * k, p0.y + sdy * k),
        Point::new(p3.x - edx * k, p3.y - edy * k),
        p3,
    );
    if candidate_fits(span, &scaled, tolerance) {
        return Some(scaled);
    }

    if let (Some((sux, suy)), Some((eux, euy))) = (start_direction(&first), end_direction(&last)) {
        let len = dist(p0, p3) / 3.0;
        let relaxed = CubicBez::new(
            p0,
            Point::new(p0.x + sux * len, p0.y + suy * len),
            Point::new(p3.x - eux * len, p3.y - euy * len),
            p3,
        );
        if candidate_fits(span, &relaxed, tolerance) {
            return Some(relaxed);
        }
    }

    let line = line_cubic(p0, p3);
    if candidate_fits(span, &line, tolerance) {
        return Some(line);
    }

    None
}

fn candidate_fits(span: &[CubicBez], candidate: &CubicBez, tolerance: f64) -> bool {
    if !cubic_is_finite(candidate) {
        return false;
    }

    if control_bound_fits(span, candidate, tolerance) {
        return true;
    }

    candidate_is_segment(candidate)
        && straight_span_error(span)
            .is_some_and(|error| error <= tolerance + tolerance_epsilon(candidate))
}

fn control_bound_fits(span: &[CubicBez], candidate: &CubicBez, tolerance: f64) -> bool {
    use kurbo::ParamCurve;
    let n = span.len() as f64;
    let allowed = tolerance + tolerance_epsilon(candidate);
    span.iter().enumerate().all(|(i, input)| {
        let part = candidate.subsegment(i as f64 / n..(i + 1) as f64 / n);
        control_error(&part, input) <= allowed
    })
}

fn control_error(candidate: &CubicBez, input: &CubicBez) -> f64 {
    // The difference of two Bezier curves has controls p_i - q_i. Its curve lies in
    // their convex hull, so max_i |p_i - q_i| bounds the parameterized error.
    dist(candidate.p0, input.p0)
        .max(dist(candidate.p1, input.p1))
        .max(dist(candidate.p2, input.p2))
        .max(dist(candidate.p3, input.p3))
}

fn line_cubic(p0: Point, p3: Point) -> CubicBez {
    let dx = (p3.x - p0.x) / 3.0;
    let dy = (p3.y - p0.y) / 3.0;
    CubicBez::new(
        p0,
        Point::new(p0.x + dx, p0.y + dy),
        Point::new(p3.x - dx, p3.y - dy),
        p3,
    )
}

fn candidate_is_segment(c: &CubicBez) -> bool {
    if !cubic_is_finite(c) {
        return false;
    }

    let dx = c.p3.x - c.p0.x;
    let dy = c.p3.y - c.p0.y;
    let len2 = dx * dx + dy * dy;
    let len = len2.sqrt();

    if len <= EPS {
        return [c.p1, c.p2].iter().all(|p| dist(*p, c.p0) <= EPS);
    }

    let line_tol = FIT_SLACK * (1.0 + len);
    let t_tol = 1e-9;
    let mut prev = 0.0;

    for p in [c.p0, c.p1, c.p2, c.p3] {
        let cross = (p.x - c.p0.x) * dy - (p.y - c.p0.y) * dx;
        if cross.abs() / len > line_tol {
            return false;
        }

        let t = ((p.x - c.p0.x) * dx + (p.y - c.p0.y) * dy) / len2;
        if !(-t_tol..=1.0 + t_tol).contains(&t) {
            return false;
        }
        if t + t_tol < prev {
            return false;
        }
        prev = t;
    }

    true
}

fn straight_span_error(span: &[CubicBez]) -> Option<f64> {
    let first = span.first()?;
    let last = span.last()?;
    let a = first.p0;
    let b = last.p3;

    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len2 = dx * dx + dy * dy;
    if len2.sqrt() <= EPS {
        return None;
    }

    let t_tol = 1e-9;
    let mut prev_end = 0.0;
    let mut max_error = 0.0_f64;

    for c in span {
        let t_start = ((c.p0.x - a.x) * dx + (c.p0.y - a.y) * dy) / len2;
        let t_end = ((c.p3.x - a.x) * dx + (c.p3.y - a.y) * dy) / len2;

        if t_start + t_tol < prev_end || t_end + t_tol < t_start {
            return None;
        }
        prev_end = t_end;

        for p in [c.p0, c.p1, c.p2, c.p3] {
            let t = ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2;
            let clamped = t.clamp(0.0, 1.0);
            let projected = Point::new(a.x + dx * clamped, a.y + dy * clamped);
            max_error = max_error.max(dist(p, projected));
        }
    }

    if (prev_end - 1.0).abs() > 1e-7 {
        return None;
    }

    Some(max_error)
}

fn start_direction(c: &CubicBez) -> Option<(f64, f64)> {
    for (dx, dy) in [
        (c.p1.x - c.p0.x, c.p1.y - c.p0.y),
        (c.p2.x - c.p0.x, c.p2.y - c.p0.y),
        (c.p3.x - c.p0.x, c.p3.y - c.p0.y),
    ] {
        let norm = dx.hypot(dy);
        if norm > EPS {
            return Some((dx / norm, dy / norm));
        }
    }
    None
}

fn end_direction(c: &CubicBez) -> Option<(f64, f64)> {
    for (dx, dy) in [
        (c.p3.x - c.p2.x, c.p3.y - c.p2.y),
        (c.p3.x - c.p1.x, c.p3.y - c.p1.y),
        (c.p3.x - c.p0.x, c.p3.y - c.p0.y),
    ] {
        let norm = dx.hypot(dy);
        if norm > EPS {
            return Some((dx / norm, dy / norm));
        }
    }
    None
}

fn cubic_is_finite(c: &CubicBez) -> bool {
    [c.p0, c.p1, c.p2, c.p3]
        .iter()
        .all(|p| p.x.is_finite() && p.y.is_finite())
}

fn tolerance_epsilon(c: &CubicBez) -> f64 {
    let mut scale = 1.0_f64;
    for p in [c.p0, c.p1, c.p2, c.p3] {
        scale = scale.max(p.x.abs()).max(p.y.abs());
    }
    8. * f64::EPSILON * scale
}

fn dist(a: Point, b: Point) -> f64 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dx.hypot(dy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::ParamCurve;

    fn line(a: Point, b: Point) -> CubicBez {
        let dx = (b.x - a.x) / 3.0;
        let dy = (b.y - a.y) / 3.0;
        CubicBez::new(
            a,
            Point::new(a.x + dx, a.y + dy),
            Point::new(b.x - dx, b.y - dy),
            b,
        )
    }

    fn assert_point_close(actual: Point, expected: Point) {
        assert!(
            dist(actual, expected) < 1e-9,
            "points differ: {actual:?} and {expected:?}"
        );
    }

    fn assert_cubic_close(actual: &CubicBez, expected: &CubicBez) {
        assert_point_close(actual.p0, expected.p0);
        assert_point_close(actual.p1, expected.p1);
        assert_point_close(actual.p2, expected.p2);
        assert_point_close(actual.p3, expected.p3);
    }

    #[test]
    fn empty_input_is_empty() {
        assert!(simplify(&[], 1e-6, false).is_empty());
        assert!(simplify(&[], 1e-6, true).is_empty());
    }

    #[test]
    fn single_curve_is_preserved() {
        let c = CubicBez::new(
            Point::new(0.0, 0.0),
            Point::new(1.0, 1.0),
            Point::new(2.0, 1.0),
            Point::new(3.0, 0.0),
        );
        let out = simplify(&[c], 1e-6, false);
        assert_eq!(out.len(), 1);
        assert_cubic_close(&out[0], &c);
    }

    #[test]
    fn straight_chain_collapses_to_one_segment() {
        let a = Point::new(0.0, 0.0);
        let b = Point::new(1.0, 0.0);
        let c = Point::new(3.0, 0.0);
        let curves = [line(a, b), line(b, c)];

        let out = simplify(&curves, 1e-9, false);
        assert_eq!(out.len(), 1);
        assert_point_close(out[0].p0, a);
        assert_point_close(out[0].p3, c);

        let mid = out[0].eval(0.5);
        assert!(mid.y.abs() < 1e-9);
        assert!((0.0..3.0).contains(&mid.x));
    }

    #[test]
    fn de_casteljau_split_rejoins() {
        let parent = CubicBez::new(
            Point::new(0.0, 0.0),
            Point::new(1.0, 2.0),
            Point::new(3.0, 2.0),
            Point::new(4.0, 0.0),
        );
        let parts: Vec<_> = (0..3)
            .map(|i| parent.subsegment(i as f64 / 3.0..(i + 1) as f64 / 3.0))
            .collect();

        let out = simplify(&parts, 1e-9, false);
        assert_eq!(out.len(), 1);
        assert_cubic_close(&out[0], &parent);
    }

    #[test]
    fn unrelated_corner_is_not_merged() {
        let p0 = Point::new(0.0, 0.0);
        let p1 = Point::new(1.0, 0.0);
        let p2 = Point::new(1.0, 1.0);
        let curves = [line(p0, p1), line(p1, p2)];

        let out = simplify(&curves, 1e-9, false);
        assert_eq!(out.len(), 2);
        assert_cubic_close(&out[0], &curves[0]);
        assert_cubic_close(&out[1], &curves[1]);
    }

    #[test]
    fn closed_chain_keeps_at_least_three_segments_and_closure() {
        let p0 = Point::new(0.0, 0.0);
        let p1 = Point::new(1.0, 0.0);
        let p2 = Point::new(1.0, 1.0);
        let p3 = Point::new(0.0, 1.0);
        let curves = [line(p0, p1), line(p1, p2), line(p2, p3), line(p3, p0)];

        let out = simplify(&curves, 1e6, true);
        assert_eq!(out.len(), 3);
        assert_point_close(out[0].p0, p0);
        assert_point_close(out.last().unwrap().p3, p0);
    }

    #[test]
    fn closed_three_curves_are_not_merged() {
        let p0 = Point::new(0.0, 0.0);
        let p1 = Point::new(1.0, 0.0);
        let p2 = Point::new(0.5, 1.0);
        let curves = [line(p0, p1), line(p1, p2), line(p2, p0)];

        let out = simplify(&curves, 1e6, true);
        assert_eq!(out.len(), 3);
        assert_point_close(out[0].p0, p0);
        assert_point_close(out.last().unwrap().p3, p0);
    }

    #[test]
    fn invalid_tolerance_preserves_input() {
        let curves = [
            line(Point::new(0.0, 0.0), Point::new(1.0, 0.0)),
            line(Point::new(1.0, 0.0), Point::new(2.0, 0.0)),
        ];

        for tolerance in [-1.0, f64::NAN] {
            let out = simplify(&curves, tolerance, false);
            assert_eq!(out.len(), curves.len());
            for (actual, expected) in out.iter().zip(curves.iter()) {
                assert_cubic_close(actual, expected);
            }
        }
    }
}
