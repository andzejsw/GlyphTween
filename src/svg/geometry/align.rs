//! Establish point correspondence without changing either outline.

use super::{Error, Geometry, MAX_COMMANDS, Segment};
use kurbo::{
    CubicBez, Line, ParamCurve, ParamCurveArea, ParamCurveExtrema, ParamCurveNearest, Point, Rect,
};
mod sequence;
use sequence::{best_fit, invalid_pin};
pub(super) use sequence::{fit_authored, fit_to_reference};

// Bound the quadratic sequence matching and cubic subpath assignment.
pub(super) const MAX_CURVES: usize = 1024;
pub(super) const MAX_SUBPATHS: usize = 128;

pub(super) struct Contour {
    pub(super) curves: Vec<CubicBez>,
    pub(super) closed: bool,
}

pub(super) fn contours(path: &Geometry) -> Result<Vec<Contour>, Error> {
    read_contours(path, true)
}

pub(super) fn read_contours(path: &Geometry, split_close: bool) -> Result<Vec<Contour>, Error> {
    if path.subpaths() > MAX_SUBPATHS {
        return Err(Error::unsupported(
            "ALIGNMENT_LIMIT",
            format!("Separate this path into paths of at most {MAX_SUBPATHS} subpaths each."),
        ));
    }
    let mut result = Vec::new();
    let mut input = path.0.iter().peekable();
    while let Some(segment) = input.next() {
        let Segment::Move([x, y]) = *segment else {
            return Err(Error::invalid("INVALID_PATH", "Start each subpath with M."));
        };
        let start = Point::new(x, y);
        let mut current = start;
        let mut curves = Vec::new();
        let mut closed = false;
        while let Some(s) = input.next_if(|s| !matches!(s, Segment::Move(_))) {
            match *s {
                Segment::Cubic([a, b, c, d, x, y]) => {
                    curves.push(CubicBez::new(
                        current,
                        (a, b).into(),
                        (c, d).into(),
                        (x, y).into(),
                    ));
                    current = Point::new(x, y);
                }
                Segment::Close => closed = true,
                _ => {
                    return Err(Error::unsupported(
                        "EXPECTED_CUBIC",
                        "Normalize the artwork with --cubic first.",
                    ));
                }
            }
        }
        if curves.is_empty() {
            return Err(Error::unsupported(
                "EMPTY_SUBPATH",
                "Remove move-only subpaths before aligning.",
            ));
        }
        // Make the straight edge implied by Z available for splitting and shifting.
        if split_close && closed && current != start {
            curves.push(CubicBez::new(
                current,
                current.lerp(start, 1. / 3.),
                start.lerp(current, 1. / 3.),
                start,
            ));
        }
        if curves.len() > MAX_CURVES {
            return Err(Error::unsupported(
                "ALIGNMENT_LIMIT",
                format!(
                    "Simplify each subpath to at most {MAX_CURVES} curves including the closing edge."
                ),
            ));
        }
        result.push(Contour { curves, closed });
    }
    Ok(result)
}

impl Contour {
    pub(super) fn is_point(&self) -> bool {
        let p = self.curves[0].p0;
        self.curves
            .iter()
            .all(|c| c.p1 == p && c.p2 == p && c.p3 == p)
    }

    fn write(&self, out: &mut Vec<Segment>) {
        let start = self.curves[0].p0;
        out.push(Segment::Move([start.x, start.y]));
        for c in &self.curves {
            out.push(Segment::Cubic([
                c.p1.x, c.p1.y, c.p2.x, c.p2.y, c.p3.x, c.p3.y,
            ]));
        }
        if self.closed {
            out.push(Segment::Close);
        }
    }

    pub(super) fn bounds(&self) -> Rect {
        self.curves
            .iter()
            .map(ParamCurveExtrema::bounding_box)
            .reduce(|a, b| a.union(b))
            .unwrap()
    }

    pub(super) fn reverse(&mut self) {
        self.curves.reverse();
        for c in &mut self.curves {
            *c = CubicBez::new(c.p3, c.p2, c.p1, c.p0);
        }
    }

    pub(super) fn expand(&mut self, count: usize) {
        if self.curves.len() == count {
            return;
        }
        // Allocate more splits to the longer control polygons. Equal parameter
        // steps on each original curve avoid repeatedly bisecting a tiny tail.
        let weights: Vec<f64> = self
            .curves
            .iter()
            .map(|c| c.p0.distance(c.p1) + c.p1.distance(c.p2) + c.p2.distance(c.p3))
            .collect();
        let mut parts = vec![1; weights.len()];
        for _ in self.curves.len()..count {
            let mut longest = 0;
            for i in 1..weights.len() {
                if weights[i] * parts[longest] as f64 > weights[longest] * parts[i] as f64 {
                    longest = i;
                }
            }
            parts[longest] += 1;
        }
        let mut out = Vec::with_capacity(count);
        for (&curve, n) in self.curves.iter().zip(parts) {
            let mut tail = curve;
            for remaining in (2..=n).rev() {
                // De Casteljau subdivision at the next parameter boundary.
                let t = 1.0 / f64::from(remaining);
                let (head, rest) = split_at(tail, t);
                out.push(head);
                tail = rest;
            }
            out.push(tail);
        }
        self.curves = out;
    }
}

fn split_at(curve: CubicBez, t: f64) -> (CubicBez, CubicBez) {
    let a = curve.p0.lerp(curve.p1, t);
    let b = curve.p1.lerp(curve.p2, t);
    let c = curve.p2.lerp(curve.p3, t);
    let d = a.lerp(b, t);
    let e = b.lerp(c, t);
    let mid = d.lerp(e, t);
    (
        CubicBez::new(curve.p0, a, d, mid),
        CubicBez::new(mid, e, c, curve.p3),
    )
}

// Minimum-cost assignment (Hungarian algorithm). Infinite costs forbid a match.
// Column zero seeds the augmenting path and never represents real artwork.
pub(in crate::svg) fn assignment(cost: &[Vec<f64>]) -> Option<(Vec<usize>, bool)> {
    let n = cost.len();
    let mut row = vec![0; n + 1];
    let mut prev = vec![0; n + 1];
    let mut u = vec![0.; n + 1];
    let mut v = vec![0.; n + 1];
    for i in 1..=n {
        row[0] = i;
        let mut j = 0;
        let mut seen = vec![false; n + 1];
        let mut slack = vec![f64::INFINITY; n + 1];
        loop {
            seen[j] = true;
            let r = row[j];
            let mut next = 0;
            for k in 1..=n {
                if seen[k] {
                    continue;
                }
                let reduced = cost[r - 1][k - 1] - u[r] - v[k];
                if reduced < slack[k] {
                    slack[k] = reduced;
                    prev[k] = j;
                }
                if slack[k] < slack[next] {
                    next = k;
                }
            }
            if next == 0 {
                return None; // No complete matching using the allowed edges.
            }
            let delta = slack[next];
            for k in 0..=n {
                if seen[k] {
                    u[row[k]] += delta;
                    v[k] -= delta;
                } else {
                    slack[k] -= delta;
                }
            }
            j = next;
            if row[j] == 0 {
                break;
            }
        }
        while j != 0 {
            row[j] = row[prev[j]];
            j = prev[j];
        }
    }
    let mut order = vec![0; n];
    for j in 1..=n {
        order[row[j] - 1] = j - 1;
    }
    // Alternative optima are alternating cycles of zero reduced cost.
    // A row points to every other row whose assigned column it can take.
    // Check for a cycle instead of warning on a local tie resolved by other rows.
    let mut edges = vec![Vec::new(); n];
    for (i, costs) in cost.iter().enumerate() {
        for (k, &j) in order.iter().enumerate() {
            let c = costs[j];
            let scale = c.abs() + u[i + 1].abs() + v[j + 1].abs();
            if i != k
                && c.is_finite()
                && (c - u[i + 1] - v[j + 1]).abs() <= 16. * f64::EPSILON * scale
            {
                edges[i].push(k);
            }
        }
    }
    let mut visited = vec![false; n];
    let mut active = vec![false; n];
    let ambiguous = (0..n).any(|i| cycle(i, &edges, &mut visited, &mut active));
    Some((order, ambiguous))
}

fn cycle(i: usize, edges: &[Vec<usize>], visited: &mut [bool], active: &mut [bool]) -> bool {
    if visited[i] {
        return active[i];
    }
    visited[i] = true;
    active[i] = true;
    if edges[i].iter().any(|&k| cycle(k, edges, visited, active)) {
        return true;
    }
    active[i] = false;
    false
}

fn near(a: f64, b: f64) -> bool {
    a.is_finite() && b.is_finite() && (a - b).abs() <= 0.001 * a.max(b)
}

pub(super) fn pair(
    a: &[Contour],
    b: &[Contour],
    warnings: &mut Vec<String>,
) -> Result<Vec<usize>, Error> {
    if a.len() != b.len() {
        return Err(Error::unsupported(
            "SUBPATH_COUNT_MISMATCH",
            "Match the number of subpaths first.",
        )
        .counts(a.len(), b.len()));
    }
    let targets: Vec<_> = b.iter().map(Contour::bounds).collect();
    let costs: Vec<Vec<f64>> = a
        .iter()
        .map(|p| {
            let r = p.bounds();
            targets
                .iter()
                .zip(b)
                .map(|(s, q)| {
                    if p.closed != q.closed {
                        return f64::INFINITY;
                    }
                    r.center().distance_squared(s.center())
                        + (r.width() - s.width()).powi(2)
                        + (r.height() - s.height()).powi(2)
                })
                .collect()
        })
        .collect();
    let (order, ambiguous) = assignment(&costs).ok_or_else(|| {
        Error::unsupported(
            "CLOSURE_MISMATCH",
            "Match open paths with open paths and closed paths with closed paths using Z.",
        )
    })?;
    if ambiguous
        || costs.iter().zip(&order).any(|(row, &j)| {
            row.iter()
                .enumerate()
                .any(|(k, &c)| k != j && near(c, row[j]))
        })
    {
        warnings.push("Several subpaths have similar positions and sizes. Inspect the midpoint to confirm correspondence.".into());
    }
    Ok(order)
}

pub(super) struct Fit {
    pub(super) shift: usize,
    pub(super) cost: f64,
    pub(super) ambiguous: bool,
}

pub(super) fn best_shift(a: &Contour, b: &Contour) -> Fit {
    let n = a.curves.len();
    let mut best = Fit {
        shift: 0,
        cost: f64::INFINITY,
        ambiguous: false,
    };
    let mut runner_up = f64::INFINITY;
    for shift in 0..if a.closed { n } else { 1 } {
        let mut cost = 0.;
        for (i, p) in a.curves.iter().enumerate() {
            let q = b.curves[(i + shift) % n];
            cost += p.p0.distance_squared(q.p0)
                + p.p1.distance_squared(q.p1)
                + p.p2.distance_squared(q.p2)
                + p.p3.distance_squared(q.p3);
            if cost > runner_up {
                break;
            }
        }
        if cost < best.cost {
            runner_up = best.cost;
            best.cost = cost;
            best.shift = shift;
        } else {
            runner_up = runner_up.min(cost);
        }
    }
    best.ambiguous = near(best.cost, runner_up);
    best
}

pub(super) fn area(c: &Contour) -> f64 {
    if !c.closed {
        return 0.;
    }
    c.curves.iter().map(ParamCurveArea::signed_area).sum()
}

pub(super) fn finish(contours: &[Contour]) -> Result<Geometry, Error> {
    let mut out = Vec::new();
    for c in contours {
        c.write(&mut out);
    }
    if out.len() > MAX_COMMANDS {
        return Err(Error::unsupported(
            "TOO_MANY_COMMANDS",
            "Simplify the outlines before adding more points.",
        ));
    }
    for (i, s) in out.iter().enumerate() {
        s.validate(i + 1)?;
    }
    Ok(Geometry(out))
}

impl Geometry {
    // Validate the same work limits even when a whole path will only fade.
    pub(in crate::svg) fn check_alignment(&self) -> Result<(), Error> {
        contours(self).map(|_| ())
    }

    pub(in crate::svg) fn components(&self) -> Result<Vec<Self>, Error> {
        contours(self)?
            .iter()
            .map(|c| finish(std::slice::from_ref(c)))
            .collect()
    }

    // Control handles may lie outside an arc's visible extent. Use actual
    // extrema to distinguish tightly spaced parallel strokes.
    pub(in crate::svg) fn curve_bounds(&self) -> Result<[f64; 4], Error> {
        let r = contours(self)?
            .iter()
            .map(Contour::bounds)
            .reduce(|a, b| a.union(b))
            .ok_or_else(|| Error::invalid("INVALID_PATH", "Provide a nonempty path."))?;
        Ok([r.x0, r.y0, r.x1, r.y1])
    }

    // A round zero-length stroke paints a disk. Keep its center on an
    // existing round cap or join, or anywhere along a straight stroke
    // bounded by them. A curve's control hull alone cannot guarantee cover.
    // A zero-length square cap is axis aligned. Restrict its center to
    // straight horizontal or vertical runs with a full square of coverage.
    pub(in crate::svg) fn cap_anchors(
        &self,
        square: bool,
        round_join: bool,
        radius: f64,
    ) -> Result<Vec<Line>, Error> {
        let mut anchors = Vec::new();
        for path in contours(self)? {
            if path.closed && path.is_point() {
                continue;
            }
            let first = path.curves[0].p0;
            if !square && !path.closed {
                let last = path.curves.last().unwrap().p3;
                anchors.extend([Line::new(first, first), Line::new(last, last)]);
            }
            let covered_ends = (!square && round_join) || (!path.closed && path.curves.len() == 1);
            for c in path.curves {
                if square && (c.p0 == c.p3 || (c.p0.x != c.p3.x && c.p0.y != c.p3.y)) {
                    continue;
                }
                if !square && round_join {
                    anchors.push(Line::new(c.p0, c.p0));
                }
                let chord = Line::new(c.p0, c.p3);
                if [c.p1, c.p2]
                    .iter()
                    .any(|&p| chord.nearest(p, 0.).distance_sq > 0.)
                {
                    continue;
                }
                if covered_ends {
                    anchors.push(chord);
                } else {
                    // Even near a bevel or miter, an entire disk fits inside
                    // the straight stroke when kept a radius from both ends.
                    let margin = radius / c.p0.distance(c.p3);
                    if margin <= 0.5 {
                        anchors.push(Line::new(chord.eval(margin), chord.eval(1. - margin)));
                    }
                }
            }
        }
        Ok(anchors)
    }

    // Preserve closure and commands. An unrestricted point collapse uses
    // the contour center. With a visible cap, require a covered anchor.
    pub(in crate::svg) fn collapsed(&self, anchors: Option<&[Line]>) -> Option<Self> {
        let [x0, y0, x1, y1] = self.bounds();
        let center = Point::new(x0.midpoint(x1), y0.midpoint(y1));
        let Point { x, y } = match anchors {
            None => center,
            Some(lines) => lines
                .iter()
                .map(|line| line.eval(line.nearest(center, 0.).t))
                .min_by(|p, q| {
                    p.distance_squared(center)
                        .total_cmp(&q.distance_squared(center))
                })?,
        };
        Some(Self(
            self.0
                .iter()
                .map(|s| match s {
                    Segment::Move(_) => Segment::Move([x, y]),
                    Segment::Close => Segment::Close,
                    _ => Segment::Cubic([x, y, x, y, x, y]),
                })
                .collect(),
        ))
    }

    pub(in crate::svg) fn align(
        a: &mut Self,
        b: &mut Self,
        evenodd: bool,
    ) -> Result<Vec<String>, Error> {
        Self::align_guided(a, b, evenodd, None, &[])
    }

    pub(in crate::svg) fn align_guided(
        a: &mut Self,
        b: &mut Self,
        evenodd: bool,
        subpaths: Option<&[usize]>,
        pins: &[[usize; 3]],
    ) -> Result<Vec<String>, Error> {
        Self::align_impl(a, b, evenodd, false, subpaths, pins, None)
    }

    pub(in crate::svg) fn align_components(
        a: &mut Self,
        b: &mut Self,
        evenodd: bool,
    ) -> Result<Vec<String>, Error> {
        Self::align_impl(a, b, evenodd, true, None, &[], None)
    }

    pub(super) fn align_impl(
        a: &mut Self,
        b: &mut Self,
        evenodd: bool,
        paired: bool,
        subpaths: Option<&[usize]>,
        pins: &[[usize; 3]],
        mut divisions: Option<&mut Vec<Vec<usize>>>,
    ) -> Result<Vec<String>, Error> {
        let mut left = contours(a)?;
        let mut right = contours(b)?;
        let mut warnings = Vec::new();
        // A collapsed placeholder must stay paired with the original contour,
        // even if some other (smaller) contour is closer to its center.
        let order = if let Some(map) = subpaths {
            let mut seen = vec![false; right.len()];
            if map.len() != left.len()
                || map.len() != right.len()
                || map
                    .iter()
                    .any(|&j| j == 0 || j > seen.len() || std::mem::replace(&mut seen[j - 1], true))
            {
                return Err(Error::invalid(
                    "INVALID_SUBPATH_MAP",
                    "List each target subpath exactly once, in source order, starting at 1.",
                ));
            }
            if left
                .iter()
                .zip(map)
                .any(|(p, &j)| p.closed != right[j - 1].closed)
            {
                return Err(Error::invalid(
                    "INVALID_SUBPATH_MAP",
                    "Pair open subpaths with open subpaths and closed with closed.",
                ));
            }
            map.iter().map(|j| j - 1).collect()
        } else if paired
            && left.len() == right.len()
            && left.iter().zip(&right).all(|(p, q)| p.closed == q.closed)
        {
            (0..left.len()).collect()
        } else {
            pair(&left, &right, &mut warnings)?
        };
        let mut constraints = vec![Vec::new(); left.len()];
        for &[s, x, y] in pins {
            if s == 0 || s > left.len() {
                return Err(Error::invalid(
                    "INVALID_PIN",
                    format!(
                        "Subpath {s}, source point {x} to target point {y}. Choose a source subpath from 1 to {} for each pin.",
                        left.len()
                    ),
                ));
            }
            let (p, q) = (&left[s - 1], &right[order[s - 1]]);
            let end = usize::from(!p.closed);
            if x == 0 || x > p.curves.len() + end || y == 0 || y > q.curves.len() + end {
                return Err(invalid_pin(s, x, y));
            }
            constraints[s - 1].push((x - 1, y - 1));
        }
        let mut changed = false;
        let mut fits = Vec::new();
        let mut vote = 0.;
        let mut saving = 0.;
        let mut forced = None;
        for (i, (p, &j)) in left.iter_mut().zip(&order).enumerate() {
            let q = &mut right[j];
            changed |= i != j || p.curves.len() != q.curves.len();
            // Every shift costs the same against a collapsed contour. Avoid
            // an expensive search and a misleading ambiguity diagnostic.
            if paired && (p.is_point() || q.is_point()) {
                let n = p.curves.len().max(q.curves.len());
                p.expand(n);
                q.expand(n);
                fits.push(None);
                continue;
            }
            let pins = &mut constraints[i];
            pins.sort_unstable();
            if let Some(w) = pins.windows(2).find(|w| w[0].0 == w[1].0) {
                return Err(invalid_pin(i + 1, w[1].0 + 1, w[1].1 + 1));
            }
            let forward = best_fit(p, q, pins, false);
            q.reverse();
            let backward = best_fit(p, q, pins, true);
            q.reverse();
            let (x, y) = (area(p), area(q));
            let weight = x.abs().min(y.abs());
            let reverse = match (&forward, &backward) {
                (Ok(f), Ok(b)) => {
                    saving += f.cost - b.cost;
                    if weight == 0.0 {
                        b.cost < f.cost
                    } else {
                        x.signum() != y.signum()
                    }
                }
                (Err(a), Err(b)) => {
                    let &(x, y) = a.max(b);
                    return Err(invalid_pin(i + 1, x + 1, y + 1));
                }
                _ => {
                    let reverse = forward.is_err();
                    if !evenodd && forced.replace(reverse).is_some_and(|prev| prev != reverse) {
                        let &(x, y) = forward
                            .as_ref()
                            .err()
                            .or_else(|| backward.as_ref().err())
                            .unwrap();
                        return Err(Error::invalid(
                            "INVALID_PIN",
                            format!(
                                "Subpath {}, source point {} to target point {}. Choose pins that preserve relative winding across nonzero-filled subpaths.",
                                i + 1,
                                x + 1,
                                y + 1
                            ),
                        ));
                    }
                    reverse
                }
            };
            vote += if reverse { weight } else { -weight };
            fits.push(Some((forward, backward, reverse)));
        }
        // Reversing just one ring under nonzero fill can turn a hole solid.
        // Prefer the winding of the larger paired outlines, then point travel.
        let global = forced.unwrap_or(vote > 0.0 || (vote == 0.0 && saving > 0.0));
        let mut aligned = Vec::new();
        let mut targets: Vec<_> = right.into_iter().map(Some).collect();
        for (i, (j, fit)) in order.into_iter().zip(fits).enumerate() {
            let mut q = targets[j].take().unwrap();
            let Some((forward, backward, preferred)) = fit else {
                if !evenodd && global {
                    q.reverse();
                    changed = true;
                }
                aligned.push(q);
                continue;
            };
            let reverse = if evenodd { preferred } else { global };
            if reverse != preferred {
                warnings.push(format!("Preserved compound winding on subpath {}. Inspect intermediate frames for twisting.",i+1));
            }
            let tie = matches!((&forward,&backward), (Ok(f),Ok(b)) if near(f.cost,b.cost));
            let fit = if reverse {
                q.reverse();
                backward
            } else {
                forward
            }
            .map_err(|(x, y)| invalid_pin(i + 1, x + 1, y + 1))?;
            if fit.ambiguous || (tie && fit.cost > 0.) {
                warnings.push(format!("Subpath {} has multiple similar alignments. Check its direction and starting point.",i+1));
            }
            changed |= reverse;
            let mut widths = Vec::new();
            changed |= fit.apply(&mut left[i], &mut q, &mut widths)?;
            if let Some(grid) = &mut divisions {
                grid.push(widths);
            }
            aligned.push(q);
        }
        if changed || a.check(b).is_err() {
            let pair = (finish(&left)?, finish(&aligned)?);
            (*a, *b) = pair;
        }
        Ok(warnings)
    }

    pub(in crate::svg) fn edit(
        &mut self,
        subpath: usize,
        reverse: bool,
        shift: usize,
    ) -> Result<(), Error> {
        let mut paths = contours(self)?;
        let count = paths.len();
        let path = subpath
            .checked_sub(1)
            .and_then(|i| paths.get_mut(i))
            .ok_or_else(|| {
                Error::invalid(
                    "INVALID_SUBPATH",
                    format!("Choose a subpath from 1 to {count}."),
                )
            })?;
        if shift != 0 && !path.closed {
            return Err(Error::unsupported(
                "OPEN_SUBPATH",
                "Only closed subpaths can shift their start point. Use reverse for an open path.",
            ));
        }
        let offset = shift % path.curves.len();
        if reverse {
            path.reverse();
        }
        path.curves.rotate_left(offset);
        if reverse || offset != 0 {
            // Leave all other subpaths untouched, including their implicit Z edges.
            let mut moves = self
                .0
                .iter()
                .enumerate()
                .filter_map(|(i, s)| matches!(s, Segment::Move(_)).then_some(i));
            let start = moves.nth(subpath - 1).unwrap();
            let end = moves.next().unwrap_or(self.0.len());
            let replacement = finish(std::slice::from_ref(path))?;
            if self.0.len() - (end - start) + replacement.0.len() > MAX_COMMANDS {
                return Err(Error::unsupported(
                    "TOO_MANY_COMMANDS",
                    "Simplify the outline before editing.",
                ));
            }
            self.0.splice(start..end, replacement.0);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::ParamCurve;

    fn path(d: &str) -> Geometry {
        Geometry::parse_normalized(d, &mut 0, svgtypes::Transform::default(), true).unwrap()
    }

    #[test]
    fn assignment_matches_exhaustive_search_with_ties_and_forbidden_edges() {
        let permutations = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        let mut costs = vec![vec![0.; 3]; 3];
        for mut digits in 0..3_usize.pow(9) {
            for entry in costs.iter_mut().flatten() {
                *entry = [0., 1., f64::INFINITY][digits % 3];
                digits /= 3;
            }
            let total =
                |order: &[usize]| costs.iter().zip(order).map(|(row, &j)| row[j]).sum::<f64>();
            let mut totals = permutations.map(|p| total(&p));
            totals.sort_by(f64::total_cmp);
            match assignment(&costs) {
                Some((order, ambiguous)) => {
                    assert!(totals[0].is_finite());
                    assert_eq!(total(&order), totals[0]);
                    assert_eq!(ambiguous, totals[0] == totals[1]);
                }
                None => assert!(totals[0].is_infinite()),
            }
        }
    }

    #[test]
    fn subdivision_keeps_the_entire_original_curve() {
        use kurbo::ParamCurveArclen;
        let mut a = path("M0 0 C0 12 12 12 12 0");
        let mut b = path("M0 0 L4 3 L8 3 L12 0");
        let original = contours(&a).unwrap()[0].curves[0];
        Geometry::align(&mut a, &mut b, false).unwrap();
        a.check(&b).unwrap();
        // The target polyline has successive lengths 5, 4 and 5.
        // Recover the source parameters from its outer control handles.
        let pieces = &contours(&a).unwrap()[0].curves;
        assert_eq!(pieces.len(), 3);
        let cuts = [0., pieces[0].p1.y / 12., 1. - pieces[2].p2.y / 12., 1.];
        for (i, c) in pieces.iter().enumerate() {
            let expected = [5., 4., 5.][i] / 14. * original.arclen(1e-10);
            assert!((c.arclen(1e-10) - expected).abs() < 1e-6);
            for t in [0., 0.3, 0.7, 1.] {
                let u = cuts[i] + t * (cuts[i + 1] - cuts[i]);
                assert!(original.eval(u).distance(c.eval(t)) < 1e-12);
            }
        }
    }

    #[test]
    fn fixed_reference_keeps_dense_knots_and_fits_the_shorter_leg() {
        let reference = contours(&path("M0 0 H20 V1 V4 V8 H12")).unwrap().remove(0);
        let mut other = contours(&path("M0 0 H20 V8 H12")).unwrap().remove(0);
        fit_to_reference(&reference, &mut other);
        assert_eq!(other.curves.len(), 5);
        for (p, q) in other.curves.iter().zip(&reference.curves) {
            assert!(p.p3.distance(q.p3) < 1e-12);
        }
    }

    #[test]
    fn subpaths_follow_nearest_outline_with_matching_closure() {
        let mut a = path("M0 0 H6 M20 0 H26 V6 H20 Z M8 0 H14");
        let mut b = path("M14 0 H8 M6 0 H0 M26 6 V0 H20 V6 Z");
        Geometry::align(&mut a, &mut b, true).unwrap();
        assert_eq!(a.sample(&a, 0.), b.sample(&b, 0.));
        let d = a.sample(&a, 0.);
        Geometry::align(&mut a, &mut b, true).unwrap();
        assert_eq!(d, a.sample(&a, 0.));
    }

    #[test]
    fn nonzero_preserves_relative_winding_even_when_one_ring_wants_to_flip() {
        let mut a = path("M0 0 H12 V12 H0 Z M3 3 H9 V9 H3 Z");
        let mut b = path("M0 0 H12 V12 H0 Z M3 3 V9 H9 V3 Z");
        let warnings = Geometry::align(&mut a, &mut b, false).unwrap();
        assert!(!warnings.is_empty());
        let rings = contours(&b).unwrap();
        assert!(area(&rings[0]) * area(&rings[1]) < 0.);
        Geometry::align(&mut a, &mut b, true).unwrap();
        assert_eq!(a.sample(&a, 0.), b.sample(&b, 0.));
    }

    #[test]
    fn manual_edits_preserve_unselected_contours_and_validate_bounds() {
        let mut a = path("M1 0 H4 V3 Z M12 0 H18");
        a.edit(2, true, 0).unwrap();
        assert_eq!(
            a.sample(&a, 0.),
            "M1 0 C2 0 3 0 4 0 C4 1 4 2 4 3 Z M18 0 C16 0 14 0 12 0"
        );
        assert_eq!(a.edit(2, false, 1).unwrap_err().code, "OPEN_SUBPATH");
        assert_eq!(a.edit(0, false, 1).unwrap_err().code, "INVALID_SUBPATH");
        assert_eq!(a.edit(3, false, 1).unwrap_err().code, "INVALID_SUBPATH");
        a.edit(1, false, 4).unwrap();
        assert!(a.sample(&a, 0.).starts_with("M4 0 "));
    }

    #[test]
    fn uncertain_pairings_warn_and_excessive_work_is_rejected() {
        let mut a = path("M0 0 H6 M0 6 H6");
        let mut b = path("M0 3 H6 M0 3 H6");
        assert!(!Geometry::align(&mut a, &mut b, false).unwrap().is_empty());
        let mut large = path(&format!("M0 0 {}", "h1 ".repeat(MAX_CURVES + 1)));
        assert_eq!(large.edit(1, true, 0).unwrap_err().code, "ALIGNMENT_LIMIT");
    }
}
