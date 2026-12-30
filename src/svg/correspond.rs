//! Correspondence for animated paints and appearing or disappearing outlines.
use super::{
    Error, Geometry, Icon, MAX_PATHS, Path, Style,
    geometry::{MAX_COMMANDS, assignment},
};

type Paths = (Option<Path>, Option<Path>);

pub(super) struct Prepared {
    pub(super) viewport: [f64; 4],
    pub(super) pairs: Vec<Paths>,
    pub(super) warnings: Vec<String>,
}

struct Outline {
    bounds: [f64; 4],
    topology: (usize, usize),
}

impl Outline {
    fn new(p: &Path) -> Self {
        Self {
            bounds: p.data.bounds(),
            topology: p.data.topology(),
        }
    }

    fn cost(&self, b: &Self, scale: f64) -> f64 {
        let ((open, closed), (other_open, other_closed)) = (self.topology, b.topology);
        if open.min(other_open) == 0 && closed.min(other_closed) == 0 {
            return f64::INFINITY;
        }
        let distance = self
            .bounds
            .iter()
            .zip(b.bounds)
            .map(|(x, y)| ((x - y) / scale).powi(2))
            .sum::<f64>();
        distance
            + if self.topology == b.topology {
                0.
            } else {
                0.05
            }
    }
}

fn disjoint(a: [f64; 4], b: [f64; 4], padding: f64) -> bool {
    a[2] + padding < b[0] || b[2] + padding < a[0] || a[3] + padding < b[1] || b[3] + padding < a[1]
}

// Costs are bounded by 4.05. Give priority to retaining as many compatible
// pairs as possible, then minimize travel among all such correspondences.
const GAP: f64 = 5. * MAX_PATHS as f64;

// Sequence alignment allows gaps on either side while preserving both paint
// orders. Keep one row of costs and one byte per cell for backtracking.
fn ordered(left: &[Outline], right: &[Outline], scale: f64) -> Vec<Option<usize>> {
    let (n, m) = (left.len(), right.len());
    let mut steps = vec![0u8; n * m];
    let mut row: Vec<_> = (0..=m).map(|j| j as f64 * GAP).collect();
    for (i, a) in left.iter().enumerate() {
        let mut previous = row[0];
        row[0] += GAP;
        for (j, b) in right.iter().enumerate() {
            let pair = previous + a.cost(b, scale);
            previous = row[j + 1];
            let remove = previous + GAP;
            let insert = row[j] + GAP;
            let (best, step) = if pair <= remove.min(insert) {
                (pair, 0)
            } else if remove <= insert {
                (remove, 1)
            } else {
                (insert, 2)
            };
            row[j + 1] = best;
            steps[i * m + j] = step;
        }
    }
    let mut order = vec![None; n];
    let (mut i, mut j) = (n, m);
    while i > 0 && j > 0 {
        match steps[(i - 1) * m + j - 1] {
            1 => i -= 1,
            2 => j -= 1,
            _ => {
                i -= 1;
                j -= 1;
                order[i] = Some(j);
            }
        }
    }
    order
}

pub(super) fn matches(
    a: Vec<Path>,
    b: Vec<Path>,
    map: Option<&[usize]>,
    components: bool,
    warnings: &mut Vec<String>,
) -> Result<Vec<Paths>, Error> {
    let (n, m) = (a.len(), b.len());
    let left: Vec<_> = a.iter().map(Outline::new).collect();
    let right: Vec<_> = b.iter().map(Outline::new).collect();
    let scale = (0..2)
        .map(|axis| {
            let all = left.iter().chain(&right);
            let lo = all
                .clone()
                .map(|p| p.bounds[axis])
                .fold(f64::INFINITY, f64::min);
            let hi = all
                .map(|p| p.bounds[axis + 2])
                .fold(f64::NEG_INFINITY, f64::max);
            hi - lo
        })
        .fold(1e-100, f64::max);
    let reorder = components
        || (n.max(m) <= 128
            && b.iter().enumerate().all(|(i, p)| {
                !p.style.contains_key("stroke")
                    && right[..i]
                        .iter()
                        .all(|q| disjoint(q.bounds, right[i].bounds, 0.))
            }));
    let order = if let Some(map) = map {
        let mut used = vec![false; m];
        if n != m
            || map.len() != n
            || map
                .iter()
                .any(|&v| v == 0 || v > m || std::mem::replace(&mut used[v - 1], true))
        {
            return Err(Error::invalid(
                "INVALID_MAP",
                "Supply one unique 1-based target index per source path. Use --map only with equal path counts.",
            ));
        }
        warnings.push(
            "Explicit target order selected. Inspect overlap and paint order in the final frame."
                .into(),
        );
        map.iter().map(|&v| Some(v - 1)).collect()
    } else if reorder {
        // Pad rectangular assignments with free dummy slots. A forced
        // open/closed conflict becomes two independent fades below.
        let mut costs = vec![vec![0.; n.max(m)]; n.max(m)];
        for (row, p) in costs.iter_mut().zip(&left) {
            for (value, q) in row.iter_mut().zip(&right) {
                *value = p.cost(q, scale).min(GAP);
            }
        }
        let (cols, ambiguous) = assignment(&costs).ok_or_else(|| {
            Error::unsupported(
                "CLOSURE_MISMATCH",
                "Check the path closures before matching.",
            )
        })?;
        if ambiguous && n.abs_diff(m) <= 1 {
            warnings
                .push("Several outlines have equally close matches. Inspect the midpoint.".into());
        }
        cols.into_iter()
            .take(n)
            .enumerate()
            .map(|(i, j)| (j < m && costs[i][j] < GAP).then_some(j))
            .collect()
    } else {
        ordered(&left, &right, scale)
    };
    if order.iter().all(Option::is_none) {
        return Err(Error::unsupported(
            "CLOSURE_MISMATCH",
            "Match open paths with open paths and closed paths with closed paths using Z.",
        ));
    }
    if !components && map.is_none() && !order.iter().flatten().is_sorted() {
        warnings.push("Matched disjoint filled paths by position and size.".into());
    }
    let mut targets: Vec<_> = b.into_iter().map(Some).collect();
    let mut pairs = Vec::new();
    let mut next = 0;
    for (p, index) in a.into_iter().zip(order) {
        if let Some(j) = index {
            if !reorder && map.is_none() {
                for slot in &mut targets[next..j] {
                    pairs.push((None, slot.take()));
                }
                next = j + 1;
            }
            pairs.push((Some(p), targets[j].take()));
        } else {
            pairs.push((Some(p), None));
        }
    }
    pairs.extend(targets.into_iter().flatten().map(|q| (None, Some(q))));
    Ok(pairs)
}

fn component_paths(path: &Path) -> Result<Vec<Path>, Error> {
    Ok(path
        .data
        .components()?
        .into_iter()
        .map(|data| Path {
            data,
            style: path.style.clone(),
        })
        .collect())
}

fn stroke_width(style: &Style) -> f64 {
    style
        .get("stroke-width")
        .and_then(|v| v.parse().ok())
        .unwrap_or(1.)
}

// Only unmatched contours would become separate paint operations. Matched
// contours may overlap if they can still be animated as one path.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Overlap {
    None,
    Matched,
    Unmatched,
}

fn overlap<'a>(
    parts: impl Iterator<Item = (&'a Option<Path>, &'a Option<Path>)>,
    style: &Style,
) -> Result<Overlap, Error> {
    let mut bounds = Vec::new();
    let mut joins = false;
    for (part, other) in parts {
        if let Some(p) = part {
            joins |= p.data.stats().0 > 2;
            bounds.push((p.data.curve_bounds()?, other.is_none(), &p.data));
        }
    }
    // Include cap radius and the actual miter limit in the separation test.
    let mut padding = 0.;
    if style.contains_key("stroke") {
        padding = stroke_width(style)
            * if !style.contains_key("stroke-linejoin") && joins {
                style
                    .get("stroke-miterlimit")
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(4.)
                    .max(std::f64::consts::SQRT_2)
            } else if style.get("stroke-linecap").is_some_and(|s| s == "square") {
                std::f64::consts::SQRT_2
            } else {
                1.
            };
    }
    let mut result = Overlap::None;
    let mut budget = 8192;
    for (i, &(r, gap, a)) in bounds.iter().enumerate() {
        for &(s, other_gap, b) in &bounds[..i] {
            if !disjoint(r, s, padding) {
                if gap || other_gap {
                    if style.get("fill").is_some_and(|s| s == "none")
                        && super::overlap::proved(a, b, padding, &mut budget)
                    {
                        continue;
                    }
                    return Ok(Overlap::Unmatched);
                }
                result = Overlap::Matched;
            }
        }
    }
    Ok(result)
}

// Check the side where the contour is missing. A butt cap paints nothing
// at zero length. A square cap may protrude even at a diagonal stroke's end.
fn cap_anchors(endpoint: &Path) -> Result<Option<Vec<kurbo::Line>>, Error> {
    let style = &endpoint.style;
    let Some(stroke) = style.get("stroke") else {
        return Ok(None);
    };
    if stroke_width(style) == 0.
        || (stroke.len() == 9 && stroke.ends_with("00"))
        || ["opacity", "stroke-opacity"]
            .iter()
            .any(|key| style.get(*key).is_some_and(|s| s == "0"))
    {
        return Ok(None);
    }
    match style.get("stroke-linecap").map(String::as_str) {
        Some(cap @ ("round" | "square")) => {
            let radius = stroke_width(style) * 0.5;
            let mut anchors = endpoint.data.cap_anchors(
                cap == "square",
                style.get("stroke-linejoin").is_some_and(|s| s == "round"),
                radius,
            )?;
            if cap == "round" {
                endpoint.data.add_curve_anchors(radius, &mut anchors)?;
            } else if anchors.is_empty()
                && let Some(crossing) = endpoint.data.square_crossing(radius)?
            {
                anchors.push(crossing);
            }
            Ok(Some(anchors))
        }
        _ => Ok(None),
    }
}

fn align(
    a: &mut Path,
    b: &mut Path,
    paired: bool,
    warnings: &mut Vec<String>,
) -> Result<(), Error> {
    // Reversal only changes the target. Preserve its nonzero compound winding.
    let independent = b.style.get("fill-rule").is_some_and(|s| s == "evenodd")
        || b.style.get("fill").is_some_and(|s| s == "none");
    let solver = if paired {
        Geometry::align_components
    } else {
        Geometry::align
    };
    warnings.extend(solver(&mut a.data, &mut b.data, independent)?);
    a.data.check(&b.data)
}

fn crossfade(a: Path, b: Path, result: &mut Prepared, reason: &str) {
    result.warnings.push(format!(
        "Crossfading compound paths because {reason}. Inspect the midpoint for opacity changes."
    ));
    result.pairs.extend([(Some(a), None), (None, Some(b))]);
}

fn reconcile(mut a: Path, mut b: Path, result: &mut Prepared) -> Result<(), Error> {
    if a.data.topology() == b.data.topology() {
        align(&mut a, &mut b, false, &mut result.warnings)?;
        result.pairs.push((Some(a), Some(b)));
        return Ok(());
    }

    let (left, right) = (component_paths(&a)?, component_paths(&b)?);
    let stroke = a.style.contains_key("stroke") || b.style.contains_key("stroke");
    let parts = matches(left, right, None, true, &mut result.warnings)?;
    let overlap = if stroke {
        overlap(parts.iter().map(|(p, q)| (p, q)), &a.style)?
            .max(overlap(parts.iter().map(|(p, q)| (q, p)), &b.style)?)
    } else {
        Overlap::None
    };
    if overlap != Overlap::None
        && a.style != b.style
        && let Err(error) = super::morph::styles(&a.style, &b.style)
    {
        crossfade(
            a,
            b,
            result,
            &format!("the paints cannot interpolate ({})", error.code),
        );
        return Ok(());
    }
    let fade = stroke && overlap != Overlap::Unmatched;
    let (left_anchors, right_anchors) = if overlap == Overlap::Unmatched {
        (cap_anchors(&a)?, cap_anchors(&b)?)
    } else {
        (None, None)
    };
    let mut compound: Option<(Geometry, Geometry)> = None;
    for pair in parts {
        let aligned = match pair {
            (Some(p), Some(q)) => Some((p.data, q.data)),
            gap if fade => {
                result.pairs.push(gap);
                continue;
            }
            (Some(p), None) => p
                .data
                .collapsed(right_anchors.as_deref())
                .map(|d| (p.data, d)),
            (None, Some(q)) => q
                .data
                .collapsed(left_anchors.as_deref())
                .map(|d| (d, q.data)),
            (None, None) => unreachable!(),
        };
        let Some((left, right)) = aligned else {
            crossfade(a, b, result, "a collapsed stroke cap could remain visible");
            return Ok(());
        };
        if let Some((p, q)) = &mut compound {
            p.append(left);
            q.append(right);
        } else {
            compound = Some((left, right));
        }
    }
    (a.data, b.data) = compound.ok_or_else(|| {
        Error::unsupported(
            "CLOSURE_MISMATCH",
            "Provide at least one pair of open or closed subpaths.",
        )
    })?;
    align(&mut a, &mut b, true, &mut result.warnings)?;
    result.warnings.push(if fade {
        "Separated disjoint stroked subpaths for independent fades.".into()
    } else if stroke {
        "Collapsed unmatched subpaths within one compound to preserve overlapping stroke opacity. Inspect the midpoint.".into()
    } else {
        "Collapsed unmatched filled subpaths to points. Inspect the midpoint for intersections."
            .into()
    });
    result.pairs.push((Some(a), Some(b)));
    Ok(())
}

#[cfg(test)]
fn prepare(from: &str, to: &str, map: Option<&[usize]>) -> Result<Prepared, Error> {
    guided(from, to, map, &super::Guidance::default())
}

pub(super) fn guided(
    from: &str,
    to: &str,
    map: Option<&[usize]>,
    guide: &super::Guidance,
) -> Result<Prepared, Error> {
    let a = Icon::normalize(from, None, true).map_err(|e| e.side("from"))?;
    let b = Icon::normalize(to, Some(a.viewport), true).map_err(|e| e.side("to"))?;
    let mut out = Prepared {
        viewport: a.viewport,
        pairs: Vec::new(),
        warnings: Vec::new(),
    };
    guide.check(a.paths.len())?;
    if !guide.is_empty() && a.paths.len() != b.paths.len() {
        return Err(Error::invalid(
            "INVALID_ALIGNMENT",
            "Use equal path counts with explicit alignment.",
        ));
    }
    let pairs = matches(a.paths, b.paths, map, false, &mut out.warnings)?;
    if !guide.is_empty() && pairs.iter().any(|(a, b)| a.is_none() || b.is_none()) {
        return Err(Error::invalid(
            "INVALID_ALIGNMENT",
            "Pair open paths with open paths and closed paths with closed paths before pinning anchors.",
        ));
    }
    for (i, pair) in pairs.into_iter().enumerate() {
        let at = |e: Error| e.at_path(i + 1);
        if let Some(rule) = guide.get(i + 1) {
            let (Some(mut p), Some(mut q)) = pair else {
                return Err(at(Error::invalid(
                    "INVALID_ALIGNMENT",
                    "The selected path needs a matching target.",
                )));
            };
            let independent = q.style.get("fill-rule").is_some_and(|s| s == "evenodd")
                || q.style.get("fill").is_some_and(|s| s == "none");
            let notes = Geometry::align_guided(
                &mut p.data,
                &mut q.data,
                independent,
                rule.subpaths.as_deref(),
                &rule.pins,
            )
            .map_err(at)?;
            out.warnings
                .extend(notes.into_iter().map(|s| format!("Path {}: {s}", i + 1)));
            out.pairs.push((Some(p), Some(q)));
            continue;
        }
        match pair {
            (Some(p), Some(q)) => reconcile(p, q, &mut out).map_err(at)?,
            (Some(p), None) => {
                p.data.check_alignment().map_err(at)?;
                out.pairs.push((Some(p), None));
            }
            (None, Some(q)) => {
                q.data.check_alignment().map_err(at)?;
                out.pairs.push((None, Some(q)));
            }
            (None, None) => unreachable!(),
        }
    }
    if out.pairs.len() > MAX_PATHS {
        return Err(Error::unsupported(
            "TOO_MANY_PATHS",
            format!("Simplify the animation to at most {MAX_PATHS} paths."),
        ));
    }
    let commands = out
        .pairs
        .iter()
        .filter_map(|(a, b)| a.as_ref().or(b.as_ref()))
        .map(|p| p.data.stats().0)
        .sum::<usize>();
    if commands > MAX_COMMANDS {
        return Err(Error::unsupported(
            "TOO_MANY_COMMANDS",
            format!("Simplify the animation to at most {MAX_COMMANDS} commands."),
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(body: &str) -> String {
        format!("<svg viewBox='0 0 24 24'>{body}</svg>")
    }

    fn strokes(body: &str) -> String {
        icon(&format!(
            "<g fill='none' stroke='currentColor' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'>{body}</g>"
        ))
    }

    #[test]
    fn paint_changes_preserve_styles_and_align_cubic_commands() {
        let a = icon("<circle cx='12' cy='12' r='8' fill='red'/>");
        let b = icon("<rect x='4' y='4' width='16' height='16' fill='green'/>");
        let out = prepare(&a, &b, None).unwrap();
        let [(Some(a), Some(b))] = out.pairs.as_slice() else {
            panic!()
        };
        a.data.check(&b.data).unwrap();
        assert_eq!(a.style["fill"], "#ff0000");
        assert_eq!(b.style["fill"], "#008000");
        assert_eq!(a.data.topology(), (0, 1));
        assert_eq!(a.data.sample(&b.data, 0.5).matches('C').count(), 4);
    }

    #[test]
    fn symmetric_arc_lengths_do_not_add_near_zero_curves() {
        for r in [2.7, 2.9, 3.5, 4., 4.2, 6., 6.25, 7., 8.] {
            let a = icon(&format!("<circle cx='10' cy='10' r='{r}'/>"));
            let b = icon(&format!(
                "<rect x='{0}' y='{0}' width='{1}' height='{1}'/>",
                10. - r,
                2. * r
            ));
            for (from, to) in [(&a, &b), (&b, &a)] {
                let out = prepare(from, to, None).unwrap();
                let [(Some(a), Some(b))] = out.pairs.as_slice() else {
                    panic!()
                };
                a.data.check(&b.data).unwrap();
                assert_eq!(a.data.sample(&b.data, 0.5).matches('C').count(), 4, "r={r}");
            }
        }
    }

    #[test]
    fn gaps_between_strokes_keep_both_paint_orders() {
        let a = strokes("<path d='M1 1H5'/><path d='M1 15H5'/>");
        let b = strokes("<path d='M1 1H5'/><path d='M1 8H5'/><path d='M1 15H5'/>");
        for (src, dst, insert) in [(&a, &b, true), (&b, &a, false)] {
            let out = prepare(src, dst, None).unwrap();
            assert_eq!(out.pairs.len(), 3);
            assert_eq!(out.pairs[1].0.is_none(), insert);
            assert_eq!(out.pairs[1].1.is_none(), !insert);
            for (p, q) in [&out.pairs[0], &out.pairs[2]] {
                assert_eq!(
                    p.as_ref().unwrap().data.bounds(),
                    q.as_ref().unwrap().data.bounds()
                );
            }
        }
    }

    #[test]
    fn overlapping_fills_keep_their_order_across_an_insertion() {
        let a = icon("<circle cx='14' cy='12' r='8'/><circle cx='10' cy='12' r='8'/>");
        let b = icon(
            "<circle cx='10' cy='12' r='8' fill='red'/><path d='M1 1L4 2L5 3'/><circle cx='14' cy='12' r='8' fill='blue'/>",
        );
        let out = prepare(&a, &b, None).unwrap();
        let [
            (Some(_), Some(first)),
            (None, Some(_)),
            (Some(_), Some(last)),
        ] = out.pairs.as_slice()
        else {
            panic!()
        };
        assert_eq!(first.style["fill"], "#ff0000");
        assert_eq!(last.style["fill"], "#0000ff");
    }

    #[test]
    fn stroke_subpaths_match_the_existing_wave_without_a_round_dot() {
        // Stroke extents are disjoint, even though padded control hulls overlap.
        let a = strokes("<path d='M6 4Q17 10 6 16'/>");
        let b = strokes("<path d='M14 2Q21 10 14 18 M6 4Q17 10 6 16'/>");
        let out = prepare(&a, &b, None).unwrap();
        let [(None, Some(extra)), (Some(p), Some(q))] = out.pairs.as_slice() else {
            panic!()
        };
        assert_eq!(extra.data.bounds()[0], 14.);
        assert_eq!(p.data.sample(&q.data, 0.), p.data.sample(&q.data, 1.));
        assert!(out.warnings.iter().any(|w| w.contains("disjoint")));
    }

    #[test]
    fn overlapping_strokes_keep_one_paint_when_a_round_cap_fits() {
        let a = strokes("<path d='M2 12H20'/>");
        let b = strokes("<path d='M2 12H20 M11 4V20' opacity='.5'/>");
        let out = prepare(&a, &b, None).unwrap();
        let [(Some(source), Some(target))] = out.pairs.as_slice() else {
            panic!()
        };
        assert_eq!(
            source.data.components().unwrap()[1].bounds(),
            [11., 12., 11., 12.]
        );
        assert_eq!(target.data.topology(), (2, 0));
        assert_eq!(target.style["opacity"], "0.5");
        assert!(out.warnings.iter().any(|w| w.contains("Collapsed")));
    }

    #[test]
    fn holes_collapse_in_place_without_changing_nonzero_winding() {
        let a = icon("<path d='M0 0H20V20H0Z'/>");
        let b = icon("<path d='M5 5H15V15H5Z M0 0V20H20V0Z'/>");
        let out = prepare(&a, &b, None).unwrap();
        let [(Some(p), Some(q))] = out.pairs.as_slice() else {
            panic!()
        };
        let left = p.data.components().unwrap();
        let right = q.data.components().unwrap();
        assert_eq!(left[1].bounds(), [10.; 4]);
        assert_eq!(left[0].bounds(), right[0].bounds());
        assert_eq!(right[1].bounds(), [5., 5., 15., 15.]);
        let end = q.data.sample(&q.data, 0.);
        assert!(end.starts_with("M0 0 C6."), "{end}");
        assert!(end.contains("M5 5 C5 8."), "{end}");
        assert_eq!(out.warnings.len(), 1);
    }

    #[test]
    fn disjoint_fills_allow_reordering_and_explicit_maps_override_it() {
        let a = icon("<circle cx='5' cy='5' r='2'/><circle cx='16' cy='16' r='2'/>");
        let b = icon("<circle cx='16' cy='16' r='3' fill='red'/><circle cx='5' cy='5' r='2'/>");
        let matched_x = |map| {
            prepare(&a, &b, map).unwrap().pairs[0]
                .1
                .as_ref()
                .unwrap()
                .data
                .bounds()[0]
        };
        assert_eq!(matched_x(None), 3.);
        assert_eq!(matched_x(Some(&[1, 2])), 13.);
        for map in [&[2, 2][..], &[0, 2], &[1], &[1, 3]] {
            assert_eq!(
                prepare(&a, &b, Some(map)).err().unwrap().code,
                "INVALID_MAP"
            );
        }
    }

    #[test]
    fn incompatible_closure_and_unmatched_heavy_paths_fail_safely() {
        let a = strokes("<path d='M0 0H4'/>");
        let b = strokes("<path d='M0 0H4V6Z'/>");
        assert_eq!(
            prepare(&a, &b, None).err().unwrap().code,
            "CLOSURE_MISMATCH"
        );
        let heavy = strokes(&format!(
            "<path d='M0 0H4'/><path d='M0 0{}Z'/>",
            "h1 ".repeat(1025)
        ));
        assert_eq!(
            prepare(&a, &heavy, None).err().unwrap().code,
            "ALIGNMENT_LIMIT"
        );
    }
}
