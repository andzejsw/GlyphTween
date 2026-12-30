//! Monotone correspondence between the original cubic knots of two contours.
use super::{Contour, Error, MAX_CURVES, near, split_at};
use kurbo::{CubicBez, ParamCurveArclen, Vec2};

pub(super) fn invalid_pin(s: usize, x: usize, y: usize) -> Error {
    Error::invalid(
        "INVALID_PIN",
        format!(
            "Subpath {s}, source point {x} to target point {y}. Use distinct 1-based anchors from points, ordered in one direction. Pair open endpoints with endpoints."
        ),
    )
}

type Match = (usize, usize);

#[derive(Clone, Copy)]
struct Knot {
    position: Vec2,
    incoming: Vec2,
    outgoing: Vec2,
    turn: f64,
    progress: f64,
}

fn tangent(candidates: [Vec2; 3]) -> Vec2 {
    for v in candidates {
        let n = v.hypot();
        if n > 0. {
            return v / n;
        }
    }
    Vec2::ZERO
}

// Positions are relative to each outline. Translation and uniform scale should
// not change which corner gets paired to which. Zero handles use the next
// noncoincident control point along the cubic.
fn knots(c: &Contour) -> Vec<Knot> {
    let r = c.bounds();
    let scale = r.width().max(r.height()).max(f64::MIN_POSITIVE);
    let mut result = Vec::new();
    let n = c.curves.len();
    let mut progress = 0.;
    for i in 0..=n {
        let prev = c.curves[(i + n - 1) % n];
        let next = c.curves[i % n];
        let incoming = if !c.closed && i == 0 {
            Vec2::ZERO
        } else {
            tangent([prev.p3 - prev.p2, prev.p3 - prev.p1, prev.p3 - prev.p0])
        };
        let outgoing = if !c.closed && i == n {
            Vec2::ZERO
        } else {
            tangent([next.p1 - next.p0, next.p2 - next.p0, next.p3 - next.p0])
        };
        let p = if i == n { prev.p3 } else { next.p0 };
        result.push(Knot {
            position: (p - r.center()) / scale,
            incoming,
            outgoing,
            turn: (incoming - outgoing).hypot(),
            progress,
        });
        progress += length(&next);
    }
    let total = result[n].progress;
    for (i, k) in result.iter_mut().enumerate() {
        k.progress = if total > 0. {
            k.progress / total
        } else {
            i as f64 / n as f64
        };
    }
    result
}

fn distance(a: Knot, b: Knot) -> f64 {
    4. * (a.position - b.position).hypot2()
        + 0.15 * ((a.incoming - b.incoming).hypot2() + (a.outgoing - b.outgoing).hypot2())
        + 1.2 * (a.turn - b.turn).powi(2)
}

// Align the interiors of two spans between hard matches. A diagonal matches
// anchors. Other steps request subdivision on the opposite outline. The
// fixed-count variant only permits gaps on the shorter side. Store one row
// of costs and one byte per cell to recover the actual sequence.
fn span(
    a: &[Knot],
    b: &[Knot],
    start: Match,
    end: Match,
    fixed: bool,
    matches: &mut Vec<Match>,
) -> f64 {
    let (x, y) = start;
    let (n, m) = (end.0 - x, end.1 - y);
    if fixed && n == m {
        // Only the diagonal is reachable. Avoid allocating the full table
        // for two outlines that already use the entire curve budget.
        let mut cost = 0.;
        for i in 1..=n {
            let (p, q) = (a[x + i], b[y + i]);
            cost += distance(p, q) + 2. * (p.progress - q.progress).powi(2);
            matches.push((x + i, y + i));
        }
        return cost;
    }
    // Two gaps cost slightly less than matching a right angle to a
    // smooth join. Smaller deformations keep the existing command pair.
    const GAP: f64 = 1.15;
    let skip_a = if fixed && n <= m { f64::INFINITY } else { GAP };
    let skip_b = if fixed && m <= n { f64::INFINITY } else { GAP };
    let mut trace = vec![0u8; n * m];
    let mut row = vec![0.; m];
    for j in 1..m {
        row[j] = row[j - 1] + skip_b;
        trace[j] = 2;
    }
    for i in 1..n {
        let mut diag = row[0];
        row[0] += skip_a;
        trace[i * m] = 1;
        for j in 1..m {
            let (p, q) = (a[x + i], b[y + j]);
            let mut cost = diag + distance(p, q) + 2. * (p.progress - q.progress).powi(2);
            let step = &mut trace[i * m + j];
            if row[j] + skip_a < cost {
                cost = row[j] + skip_a;
                *step = 1;
            }
            if row[j - 1] + skip_b < cost {
                cost = row[j - 1] + skip_b;
                *step = 2;
            }
            diag = row[j];
            row[j] = cost;
        }
    }
    let base = matches.len();
    let (mut i, mut j) = (n - 1, m - 1);
    while i + j > 0 {
        match trace[i * m + j] {
            1 => i -= 1,
            2 => j -= 1,
            _ => {
                matches.push((x + i, y + j));
                i -= 1;
                j -= 1;
            }
        }
    }
    matches[base..].reverse();
    matches.push(end);
    row[m - 1] + distance(a[end.0], b[end.1])
}

pub(super) struct Fit {
    pub(super) cost: f64,
    pub(super) ambiguous: bool,
    shift: Match,
    matches: Vec<Match>,
}

// For closed contours work around a pin, or a feature common to both
// contours. Prefer pronounced corners, but also handle fully smooth loops.
// Shortlist by geometry before running DP to keep cyclic search quadratic.
pub(super) fn best_fit(
    a: &mut Contour,
    b: &mut Contour,
    pins: &[Match],
    rev: bool,
) -> Result<Fit, Match> {
    let (n, m) = (a.curves.len(), b.curves.len());
    let target = |j| {
        let k = if rev { m - j } else { j };
        if a.closed { k % m } else { k }
    };
    let mut shifts = Vec::new();
    let mut left = 0;
    if !a.closed {
        shifts.push((0, 0.));
    } else if let Some(&(i, j)) = pins.first() {
        left = i;
        shifts.push((target(j), 0.));
    } else {
        let points = knots(a);
        let other = knots(b);
        let mut best = f64::INFINITY;
        for (i, &p) in points[..n].iter().enumerate() {
            for &q in &other[..m] {
                let score = distance(p, q) - p.turn.min(q.turn);
                if score < best - 1e-10 {
                    left = i;
                    best = score;
                }
            }
        }
        for (i, &k) in other[..m].iter().enumerate() {
            shifts.push((i, distance(points[left], k)));
        }
        shifts.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        shifts.truncate(if n * m > 16384 { 2 } else { 8 });
    }
    let mut stops = Vec::new();
    for &(i, j) in pins {
        let (x, y) = (i - left, target(j));
        let y = if a.closed {
            (m + y - shifts[0].0) % m
        } else {
            y
        };
        if (x, y) == (0, 0) || (x, y) == (n, m) {
            continue;
        }
        if x == 0 || y == 0 || x == n || y == m || stops.last().is_some_and(|&(_, prev)| y <= prev)
        {
            return Err((i, j));
        }
        stops.push((x, y));
    }
    stops.push((n, m));

    a.curves.rotate_left(left);
    let source = knots(a);
    a.curves.rotate_right(left);
    let mut best = Fit {
        cost: f64::INFINITY,
        ambiguous: false,
        shift: (0, 0),
        matches: Vec::new(),
    };
    let mut second = f64::INFINITY;
    for (right, _) in shifts {
        b.curves.rotate_left(right);
        let dest = knots(b);
        b.curves.rotate_right(right);
        let mut matches = vec![(0, 0)];
        let mut cost = if a.closed {
            0.
        } else {
            distance(source[0], dest[0])
        };
        let mut start = (0, 0);
        for &end in &stops {
            cost += span(&source, &dest, start, end, n + m > MAX_CURVES, &mut matches);
            start = end;
        }
        if cost < best.cost {
            second = best.cost;
            best = Fit {
                cost,
                ambiguous: false,
                shift: (left, right),
                matches,
            };
        } else {
            second = second.min(cost);
        }
    }
    best.ambiguous = near(best.cost, second);
    Ok(best)
}

fn length(c: &CubicBez) -> f64 {
    let hull = c.p0.distance(c.p1) + c.p1.distance(c.p2) + c.p2.distance(c.p3);
    if hull == 0. {
        0.
    } else {
        c.arclen(hull * 1e-8)
    }
}

// Merge the original knots of each matched span by relative arc length.
// Reserve a tiny interval for zero-length commands so none can disappear.
// This stage estimates parameters only. Every output curve is obtained by
// exact de Casteljau subdivision, even for coincident or curved spans.
fn progress(curves: &[CubicBez]) -> Vec<f64> {
    let mut lengths: Vec<_> = curves.iter().map(length).collect();
    let floor = lengths.iter().copied().fold(0., f64::max) * 1e-9;
    let mut total = 0.;
    for l in &mut lengths {
        total += if floor > 0. { l.max(floor) } else { 1. };
        *l = total;
    }
    for l in &mut lengths {
        *l /= total;
    }
    lengths
}

fn expand_span(
    curves: &[CubicBez],
    own: &[f64],
    other: &[f64],
    out: &mut Vec<CubicBez>,
    mut widths: Option<&mut Vec<usize>>,
) {
    let mut start = 0.;
    let mut j = 0;
    for (&curve, &end) in curves.iter().zip(own) {
        let before = out.len();
        let mut tail = curve;
        let mut t = 0.;
        // Symmetric arcs can differ by a few ulps between math libraries.
        // Compare both merge directions with the same tolerance. It stays
        // below half the smallest interval reserved by progress(), so two
        // original knots on one side can never merge with one on the other.
        const EPS: f64 = 1e-13;
        let earlier = |next: f64| next - end < -EPS;
        let len = if earlier(other[j]) {
            length(&curve)
        } else {
            0.
        };
        // Elevated lines are already parameterized at constant speed.
        let linear = len == 0.
            || (curve.p1.distance(curve.p0.lerp(curve.p3, 1. / 3.)) <= 1e-12 * len
                && curve.p2.distance(curve.p3.lerp(curve.p0, 1. / 3.)) <= 1e-12 * len);
        while earlier(other[j]) {
            let frac = (other[j] - start) / (end - start);
            let u = if linear {
                frac
            } else {
                curve.inv_arclen(frac * len, len * 1e-9)
            };
            let (head, rest) = split_at(
                tail,
                if t < 1. {
                    ((u - t) / (1. - t)).clamp(0., 1.)
                } else {
                    0.
                },
            );
            out.push(head);
            tail = rest;
            t = t.max(u);
            j += 1;
        }
        if (other[j] - end).abs() <= EPS {
            j += 1;
        }
        out.push(tail);
        if let Some(counts) = &mut widths {
            counts.push(out.len() - before);
        }
        start = end;
    }
}

impl Fit {
    pub(super) fn apply(
        self,
        a: &mut Contour,
        b: &mut Contour,
        widths: &mut Vec<usize>,
    ) -> Result<bool, Error> {
        let (x, y) = self.shift;
        if self.matches.len() == a.curves.len() + 1 && a.curves.len() == b.curves.len() {
            b.curves.rotate_left(y);
            b.curves.rotate_right(x);
            widths.resize(a.curves.len(), 1);
            return Ok(x != y);
        }
        a.curves.rotate_left(x);
        b.curves.rotate_left(y);
        let mut left = Vec::new();
        let mut right = Vec::new();
        for pair in self.matches.windows(2) {
            let [(i, j), (u, v)] = [pair[0], pair[1]];
            let (p, q) = (&a.curves[i..u], &b.curves[j..v]);
            if p.len() == 1 && q.len() == 1 {
                widths.push(1);
                left.push(p[0]);
                right.push(q[0]);
                continue;
            }
            let (r, s) = (progress(p), progress(q));
            expand_span(p, &r, &s, &mut left, Some(widths));
            expand_span(q, &s, &r, &mut right, None);
        }
        if left.len() > MAX_CURVES {
            return Err(Error::unsupported(
                "ALIGNMENT_LIMIT",
                format!(
                    "Simplify the outlines or adjust pins to keep at most {MAX_CURVES} aligned curves per subpath."
                ),
            ));
        }
        // Keep the address of every original source anchor, even when
        // several points have identical coordinates or the seam moved.
        let seam = widths[..a.curves.len() - x].iter().sum();
        widths.rotate_right(x);
        left.rotate_left(seam);
        right.rotate_left(seam);
        a.curves = left;
        b.curves = right;
        Ok(true)
    }
}

// Multi-state alignment has already selected a direction and seam. Keep
// its shared reference untouched even when a new state needs more knots.
pub(in crate::svg::geometry) fn fit_to_reference(reference: &Contour, other: &mut Contour) {
    if reference.curves.len() <= other.curves.len() {
        return;
    }
    let mut matches = vec![(0, 0)];
    span(
        &knots(reference),
        &knots(other),
        (0, 0),
        (reference.curves.len(), other.curves.len()),
        true,
        &mut matches,
    );
    let mut result = Vec::with_capacity(reference.curves.len());
    for w in matches.windows(2) {
        let p = &reference.curves[w[0].0..w[1].0];
        let q = &other.curves[w[0].1..w[1].1];
        debug_assert_eq!(q.len(), 1);
        expand_span(q, &[1.], &progress(p), &mut result, None);
    }
    other.curves = result;
}

// Equal-sized keys share split parameters. Subdivision then commutes with
// interpolation and cannot change the path between two existing keys.
pub(in crate::svg::geometry) fn fit_authored(states: &mut [&mut Contour]) {
    let reference = states.iter().max_by_key(|c| c.curves.len()).unwrap();
    let max = reference.curves.len();
    let mut plans: Vec<Option<Vec<Vec<f64>>>> = vec![None; max + 1];

    {
        let ref_knots = knots(reference);
        for state in &*states {
            let count = state.curves.len();
            if count >= max || plans[count].is_some() {
                continue;
            }
            let other_knots = knots(state);
            let mut matches = vec![(0, 0)];
            span(
                &ref_knots,
                &other_knots,
                (0, 0),
                (max, count),
                true,
                &mut matches,
            );
            let mut plan = vec![Vec::new(); count];
            for w in matches.windows(2) {
                let p = &reference.curves[w[0].0..w[1].0];
                let mut prog = progress(p);
                prog.pop();
                plan[w[0].1] = prog;
            }
            plans[count] = Some(plan);
        }
    }

    for state in states {
        let count = state.curves.len();
        let Some(plan) = &plans[count] else { continue };
        let mut curves = Vec::with_capacity(max);
        for (curve, fracs) in state.curves.iter().zip(plan) {
            split_curve_fractions(*curve, fracs, &mut curves);
        }
        state.curves = curves;
    }
}

fn split_curve_fractions(mut tail: CubicBez, fracs: &[f64], out: &mut Vec<CubicBez>) {
    let mut prev = 0.0;
    for &f in fracs {
        let t = (f - prev) / (1.0 - prev);
        let (head, rest) = split_at(tail, t);
        out.push(head);
        tail = rest;
        prev = f;
    }
    out.push(tail);
}
