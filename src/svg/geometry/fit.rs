const MAX_POINTS: usize = 4096;
const COORD_LIMIT: f64 = 1_000_000_000.0;
const TOL_LIMIT: f64 = 1_000_000.0;
const MAX_DEPTH: u32 = 64;
const DET_EPS: f64 = 1.0e-14;
const HANDLE_FACTOR: f64 = 3.0;

struct FitCtx {
    tolerance: f64,
    effort: usize,
    max_effort: usize,
}

pub(super) fn fit(points: &[[f64; 2]], tolerance: f64) -> Result<Vec<[[f64; 2]; 4]>, &'static str> {
    if !(2..=MAX_POINTS).contains(&points.len()) {
        return Err("points must contain between 2 and 4096 samples");
    }
    if !tolerance.is_finite() || tolerance <= 0.0 || tolerance > TOL_LIMIT {
        return Err("tolerance must be finite and in (0, 1e6]");
    }

    for p in points {
        if !p[0].is_finite() || !p[1].is_finite() {
            return Err("coordinates must be finite");
        }
        if p[0].abs() > COORD_LIMIT || p[1].abs() > COORD_LIMIT {
            return Err("coordinates must be within 1e9");
        }
    }

    let mut clean = points.to_vec();
    clean.dedup();
    if clean.len() < 2 {
        return Err("at least two distinct adjacent points are required");
    }

    let mut ctx = FitCtx {
        tolerance,
        effort: 0,
        max_effort: clean.len().saturating_mul(2).saturating_add(8),
    };
    let mut out = Vec::new();
    fit_span(&clean, 0, clean.len() - 1, 0, &mut ctx, &mut out)?;
    Ok(out)
}

fn fit_span(
    points: &[[f64; 2]],
    start: usize,
    end: usize,
    depth: u32,
    ctx: &mut FitCtx,
    out: &mut Vec<[[f64; 2]; 4]>,
) -> Result<(), &'static str> {
    ctx.effort = ctx.effort.saturating_add(1);
    if ctx.effort > ctx.max_effort {
        return Err("fit effort limit exceeded");
    }

    if end <= start + 1 {
        out.push(line_curve(points[start], points[end]));
        return Ok(());
    }

    let (params, total_chord) = chord_parameters(points, start, end);
    let curve = fit_cubic(points, start, end, &params, total_chord);

    let mut max_error = 0.0;
    let mut split_index = start;
    for i in (start + 1)..end {
        let t = params[i - start];
        let q = eval_cubic(&curve, t);
        let error = (points[i][0] - q[0]).hypot(points[i][1] - q[1]);
        if error > max_error {
            max_error = error;
            split_index = i;
        }
    }

    if max_error <= ctx.tolerance || split_index <= start || split_index >= end {
        out.push(curve);
        return Ok(());
    }

    if depth >= MAX_DEPTH {
        out.extend(
            points[start..=end]
                .windows(2)
                .map(|p| line_curve(p[0], p[1])),
        );
        return Ok(());
    }
    fit_span(points, start, split_index, depth + 1, ctx, out)?;
    fit_span(points, split_index, end, depth + 1, ctx, out)?;
    Ok(())
}

fn chord_parameters(points: &[[f64; 2]], start: usize, end: usize) -> (Vec<f64>, f64) {
    let count = end - start + 1;
    let mut chords = Vec::with_capacity(count.saturating_sub(1));
    let mut total = 0.0;
    for i in (start + 1)..=end {
        let dx = points[i][0] - points[i - 1][0];
        let dy = points[i][1] - points[i - 1][1];
        let d = dx.hypot(dy);
        chords.push(d);
        total += d;
    }

    let mut params = Vec::with_capacity(count);
    params.push(0.0);
    if total > 0.0 && total.is_finite() {
        let mut acc = 0.0;
        for d in chords {
            acc += d;
            params.push((acc / total).clamp(0.0, 1.0));
        }
        if let Some(last) = params.last_mut() {
            *last = 1.0;
        }
    } else {
        let denominator = (count - 1) as f64;
        for j in 1..count {
            params.push(j as f64 / denominator);
        }
    }
    (params, total)
}

fn fit_cubic(
    points: &[[f64; 2]],
    start: usize,
    end: usize,
    params: &[f64],
    total_chord: f64,
) -> [[f64; 2]; 4] {
    let p0 = points[start];
    let p3 = points[end];
    if end <= start + 1 || total_chord <= 0.0 || !total_chord.is_finite() {
        return line_curve(p0, p3);
    }

    let Some(t0) = start_tangent(points, start, end) else {
        return line_curve(p0, p3);
    };
    let Some(t1) = end_tangent(points, start, end) else {
        return line_curve(p0, p3);
    };

    let mut a11 = 0.0;
    let mut a12 = 0.0;
    let mut a22 = 0.0;
    let mut rhs1 = 0.0;
    let mut rhs2 = 0.0;
    let t_dot = t0[0] * t1[0] + t0[1] * t1[1];

    for i in (start + 1)..end {
        let t = params[i - start];
        let om = 1.0 - t;
        let b1 = 3.0 * om * om * t;
        let b2 = 3.0 * om * t * t;
        let h00 = om * om * (1.0 + 2.0 * t);
        let h01 = t * t * (3.0 - 2.0 * t);

        let base_x = p0[0] * h00 + p3[0] * h01;
        let base_y = p0[1] * h00 + p3[1] * h01;
        let rx = points[i][0] - base_x;
        let ry = points[i][1] - base_y;

        let r_dot_t0 = rx * t0[0] + ry * t0[1];
        let r_dot_t1 = rx * t1[0] + ry * t1[1];

        a11 += b1 * b1;
        a12 -= b1 * b2 * t_dot;
        a22 += b2 * b2;
        rhs1 += b1 * r_dot_t0;
        rhs2 -= b2 * r_dot_t1;
    }

    let det = a11 * a22 - a12 * a12;
    let scale = a11 * a22;
    if !det.is_finite() || !scale.is_finite() || scale <= 0.0 || det <= DET_EPS * scale {
        return line_curve(p0, p3);
    }

    let alpha = (rhs1 * a22 - rhs2 * a12) / det;
    let beta = (a11 * rhs2 - a12 * rhs1) / det;
    let max_handle = HANDLE_FACTOR * total_chord;
    if !alpha.is_finite()
        || !beta.is_finite()
        || alpha <= 0.0
        || beta <= 0.0
        || alpha > max_handle
        || beta > max_handle
    {
        return line_curve(p0, p3);
    }

    let p1 = [p0[0] + t0[0] * alpha, p0[1] + t0[1] * alpha];
    let p2 = [p3[0] - t1[0] * beta, p3[1] - t1[1] * beta];
    if p1[0].is_finite() && p1[1].is_finite() && p2[0].is_finite() && p2[1].is_finite() {
        [p0, p1, p2, p3]
    } else {
        line_curve(p0, p3)
    }
}

fn start_tangent(points: &[[f64; 2]], start: usize, end: usize) -> Option<[f64; 2]> {
    for i in (start + 1)..=end {
        let p = points[i];
        let base = points[start];
        if let Some(t) = normalize([p[0] - base[0], p[1] - base[1]]) {
            return Some(t);
        }
    }
    None
}

fn end_tangent(points: &[[f64; 2]], start: usize, end: usize) -> Option<[f64; 2]> {
    for i in (start..end).rev() {
        let p = points[i];
        let base = points[end];
        if let Some(t) = normalize([base[0] - p[0], base[1] - p[1]]) {
            return Some(t);
        }
    }
    None
}

fn normalize(v: [f64; 2]) -> Option<[f64; 2]> {
    let scale = v[0].abs().max(v[1].abs());
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }

    let x = v[0] / scale;
    let y = v[1] / scale;
    let len = x.hypot(y);
    if !len.is_finite() || len <= 0.0 {
        return None;
    }

    let nx = x / len;
    let ny = y / len;
    if nx.is_finite() && ny.is_finite() {
        Some([nx, ny])
    } else {
        None
    }
}

fn line_curve(p0: [f64; 2], p3: [f64; 2]) -> [[f64; 2]; 4] {
    let dx = p3[0] - p0[0];
    let dy = p3[1] - p0[1];
    [
        p0,
        [p0[0] + dx / 3.0, p0[1] + dy / 3.0],
        [p0[0] + dx * (2.0 / 3.0), p0[1] + dy * (2.0 / 3.0)],
        p3,
    ]
}

fn eval_cubic(c: &[[f64; 2]; 4], t: f64) -> [f64; 2] {
    let om = 1.0 - t;
    let ab = [c[0][0] * om + c[1][0] * t, c[0][1] * om + c[1][1] * t];
    let bc = [c[1][0] * om + c[2][0] * t, c[1][1] * om + c[2][1] * t];
    let cd = [c[2][0] * om + c[3][0] * t, c[2][1] * om + c[3][1] * t];
    let abc = [ab[0] * om + bc[0] * t, ab[1] * om + bc[1] * t];
    let bcd = [bc[0] * om + cd[0] * t, bc[1] * om + cd[1] * t];
    [abc[0] * om + bcd[0] * t, abc[1] * om + bcd[1] * t]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(a: f64, b: f64, eps: f64) {
        assert!(
            (a - b).abs() <= eps,
            "expected {a} approximately equal to {b}"
        );
    }

    fn assert_point_close(a: [f64; 2], b: [f64; 2], eps: f64) {
        assert_close(a[0], b[0], eps);
        assert_close(a[1], b[1], eps);
    }

    fn all_finite(segments: &[[[f64; 2]; 4]]) -> bool {
        segments
            .iter()
            .all(|seg| seg.iter().all(|p| p[0].is_finite() && p[1].is_finite()))
    }

    fn max_sample_error(points: &[[f64; 2]], segments: &[[[f64; 2]; 4]], steps: usize) -> f64 {
        let inv = 1.0 / steps as f64;
        let mut worst = 0.0;
        for p in points {
            let mut best = f64::INFINITY;
            for seg in segments {
                for j in 0..=steps {
                    let t = j as f64 * inv;
                    let q = eval_cubic(seg, t);
                    let d = (p[0] - q[0]).hypot(p[1] - q[1]);
                    if d < best {
                        best = d;
                    }
                }
            }
            if best > worst {
                worst = best;
            }
        }
        worst
    }

    #[test]
    fn fits_straight_line_exactly() {
        let points: Vec<[f64; 2]> = (0..=20)
            .map(|i| {
                let x = i as f64 * 0.5;
                [x, 2.0 * x + 1.0]
            })
            .collect();
        let segments = fit(&points, 1.0e-9).expect("line fit should succeed");
        assert_eq!(segments.len(), 1);
        assert_point_close(segments[0][0], points[0], 1.0e-12);
        assert_point_close(segments[0][3], points[points.len() - 1], 1.0e-12);
    }

    #[test]
    fn fits_noisy_open_curve() {
        let count = 65usize;
        let points: Vec<[f64; 2]> = (0..count)
            .map(|i| {
                let x = -8.0 + 16.0 * i as f64 / (count - 1) as f64;
                let noise = 0.004 * ((i as f64) * 1.7).sin();
                [x, 0.05 * x * x + noise]
            })
            .collect();

        let tolerance = 0.05;
        let segments = fit(&points, tolerance).expect("smooth fit should succeed");
        assert!(!segments.is_empty());
        assert!(segments.len() <= 32);
        assert_point_close(segments[0][0], points[0], 1.0e-9);
        assert_point_close(segments[segments.len() - 1][3], points[count - 1], 1.0e-9);
        for pair in segments.windows(2) {
            assert_point_close(pair[0][3], pair[1][0], 1.0e-9);
        }

        let worst = max_sample_error(&points, &segments, 512);
        assert!(worst <= tolerance * 2.0, "worst sample distance {worst}");
    }

    #[test]
    fn handles_closed_and_duplicate_samples() {
        let count = 32usize;
        let mut points = Vec::with_capacity(count + 2);
        for i in 0..count {
            let angle = std::f64::consts::TAU * i as f64 / count as f64;
            points.push([10.0 * angle.cos(), 10.0 * angle.sin()]);
        }
        points.push(points[0]);
        points.insert(1, points[0]);

        let segments = fit(&points, 0.05).expect("closed fit should succeed");
        assert!(!segments.is_empty());
        assert!(segments.len() <= 64);
        assert_point_close(segments[0][0], points[0], 1.0e-9);
        let last_input = points[points.len() - 1];
        assert_point_close(segments[segments.len() - 1][3], last_input, 1.0e-9);
        for pair in segments.windows(2) {
            assert_point_close(pair[0][3], pair[1][0], 1.0e-9);
        }
        assert!(all_finite(&segments));
    }

    #[test]
    fn dedups_adjacent_and_falls_back_to_exact_line() {
        let points = [[0.0, 0.0], [0.0, 0.0], [3.0, 6.0], [3.0, 6.0]];
        let segments = fit(&points, 1.0e-6).expect("line fit should succeed");
        assert_eq!(segments.len(), 1);
        assert_point_close(segments[0][0], [0.0, 0.0], 1.0e-12);
        assert_point_close(segments[0][3], [3.0, 6.0], 1.0e-12);
        assert_point_close(segments[0][1], [1.0, 2.0], 1.0e-9);
        assert_point_close(segments[0][2], [2.0, 4.0], 1.0e-9);
    }

    #[test]
    fn closed_three_point_data_splits_into_lines() {
        let points = [[0.0, 0.0], [2.0, 0.0], [0.0, 0.0]];
        let segments = fit(&points, 1.0e-6).expect("closed tiny fit should succeed");
        assert_eq!(segments.len(), 2);
        assert_point_close(segments[0][0], points[0], 1.0e-12);
        assert_point_close(segments[0][3], points[1], 1.0e-12);
        assert_point_close(segments[1][0], points[1], 1.0e-12);
        assert_point_close(segments[1][3], points[2], 1.0e-12);
    }

    #[test]
    fn accepts_limits_and_rejects_invalid_inputs() {
        let two = [[0.0, 0.0], [1.0, 0.0]];

        assert!(fit(&[], 1.0).is_err());
        assert!(fit(&[[0.0, 0.0]], 1.0).is_err());
        let too_many = vec![[0.0, 0.0]; MAX_POINTS + 1];
        assert!(fit(&too_many, 1.0).is_err());

        assert!(fit(&two, 0.0).is_err());
        assert!(fit(&two, -1.0).is_err());
        assert!(fit(&two, TOL_LIMIT + 1.0).is_err());
        assert!(fit(&two, f64::NAN).is_err());
        assert!(fit(&two, f64::INFINITY).is_err());
        assert!(fit(&[[0.0, 0.0], [f64::NAN, 1.0]], 1.0).is_err());
        assert!(fit(&[[0.0, 0.0], [f64::INFINITY, 1.0]], 1.0).is_err());
        assert!(fit(&[[0.0, 0.0], [COORD_LIMIT + 1.0, 1.0]], 1.0).is_err());
        assert!(fit(&[[0.0, 0.0], [-COORD_LIMIT - 1.0, 1.0]], 1.0).is_err());
        assert!(fit(&[[1.0, 2.0], [1.0, 2.0]], 1.0).is_err());

        assert!(fit(&[[0.0, 0.0], [COORD_LIMIT, -COORD_LIMIT]], 1.0).is_ok());
        assert!(fit(&two, TOL_LIMIT).is_ok());
        assert!(fit(&two, f64::MIN_POSITIVE).is_ok());

        let line: Vec<[f64; 2]> = (0..MAX_POINTS).map(|i| [i as f64 * 0.001, 0.0]).collect();
        assert!(fit(&line, 1.0e-6).is_ok());
    }

    #[test]
    fn bounded_effort_on_large_zigzag() {
        let n = 512usize;
        let points: Vec<[f64; 2]> = (0..n)
            .map(|i| {
                let x = i as f64;
                let y = if i % 2 == 0 {
                    0.0
                } else {
                    100.0 + i as f64 * 0.001
                };
                [x, y]
            })
            .collect();

        let segments = fit(&points, 1.0e-6).expect("bounded fit should succeed");
        assert!(!segments.is_empty());
        assert!(segments.len() < n);
        assert_point_close(segments[0][0], points[0], 1.0e-9);
        assert_point_close(segments[segments.len() - 1][3], points[n - 1], 1.0e-9);
        assert!(all_finite(&segments));
    }
}
