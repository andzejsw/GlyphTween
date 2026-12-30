//! Multi-key alignment uses one order, start and sampling grid per contour.
//! Adjacent pairs must never produce two versions of an intermediate key.
use super::{
    Error, Geometry,
    align::{
        Contour, MAX_CURVES, area, best_shift, contours, finish, fit_authored, fit_to_reference,
        pair, read_contours,
    },
};
use crate::svg::{
    Path,
    guidance::{Guide, at_input},
};

fn copy(c: &Contour) -> Contour {
    Contour {
        closed: c.closed,
        curves: c.curves.clone(),
    }
}

// Test direction and cyclic shift on equally sized copies. Keep the original
// curves intact for final subdivision against the richest reference.
fn orient(
    reference: &[Contour],
    others: &mut [Contour],
    independent: bool,
    notes: &mut Vec<String>,
) {
    let mut fits = Vec::new();
    let mut vote = 0.;
    let mut saving = 0.;
    for (a, b) in reference.iter().zip(others.iter()) {
        let mut p = copy(a);
        let mut q = copy(b);
        let n = p.curves.len().max(q.curves.len());
        p.expand(n);
        q.expand(n);
        let f = best_shift(&p, &q);
        let f_start = q.curves[f.shift].p0;
        q.reverse();
        let r = best_shift(&p, &q);
        let r_start = q.curves[r.shift].p0;
        let (x, y) = (area(a), area(b));
        let weight = x.abs().min(y.abs());
        let reverse = if weight == 0. {
            r.cost < f.cost
        } else {
            x.signum() != y.signum()
        };
        vote += if reverse { weight } else { -weight };
        saving += f.cost - r.cost;
        fits.push((reverse, f_start, r_start, f.ambiguous, r.ambiguous));
    }
    let global = vote > 0. || (vote == 0. && saving > 0.);
    let mut review = false;
    for (c, (preferred, start, backward, f_tie, r_tie)) in others.iter_mut().zip(fits) {
        let reverse = if independent { preferred } else { global };
        let origin = if reverse {
            c.reverse();
            backward
        } else {
            start
        };
        review |= reverse != preferred || if reverse { r_tie } else { f_tie };
        if c.closed && !c.is_point() {
            let index = c
                .curves
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    a.p0.distance_squared(origin)
                        .total_cmp(&b.p0.distance_squared(origin))
                })
                .unwrap()
                .0;
            c.curves.rotate_left(index);
        }
    }
    if review {
        notes.push("Inspect direction and start points on ambiguous contours.".into());
    }
}

fn limit() -> Error {
    Error::unsupported(
        "ALIGNMENT_LIMIT",
        "Reduce states or curves to fit 131072 animated commands.",
    )
}

fn independent(path: &Path) -> bool {
    path.style.get("fill-rule").is_some_and(|s| s == "evenodd")
        || path.style.get("fill").is_some_and(|s| s == "none")
}

impl Geometry {
    // Authored keys already specify correspondence. Keep the original order,
    // direction, seam and implicit close, even if a seam coincides at one key.
    pub(in crate::svg) fn align_authored(
        paths: &mut [&mut Path],
        budget: &mut usize,
    ) -> Result<(), Error> {
        let mut states = paths
            .iter()
            .map(|p| read_contours(&p.data, false))
            .collect::<Result<Vec<_>, _>>()?;
        if states.iter().any(|s| s.len() != states[0].len()) {
            return Err(Error::unsupported(
                "SUBPATH_COUNT_MISMATCH",
                "Keep the same subpaths in the same order on every key.",
            ));
        }
        for j in 0..states[0].len() {
            let closed = states[0][j].closed;
            if states.iter().any(|s| s[j].closed != closed) {
                return Err(Error::unsupported(
                    "CLOSURE_MISMATCH",
                    "Use matching open or closed subpaths on every key.",
                ));
            }
            let n = states.iter().map(|s| s[j].curves.len()).max().unwrap();
            *budget = budget
                .checked_sub((n + 1 + usize::from(closed)) * (paths.len() - 1))
                .ok_or_else(limit)?;
            let mut group: Vec<_> = states.iter_mut().map(|s| &mut s[j]).collect();
            fit_authored(&mut group);
        }
        for (path, state) in paths.iter_mut().zip(states) {
            path.data = finish(&state)?;
        }
        Ok(())
    }

    // Fit each target against an untouched copy of input 1. The pair solver
    // records how many output curves occupy each original source edge.
    // Refine each edge independently so later keys cannot dislodge a pin.
    pub(in crate::svg) fn align_guided_states(
        paths: &mut [&mut Path],
        guides: &[(usize, Option<&Guide>)],
        frames: usize,
        budget: &mut usize,
        notes: &mut Vec<String>,
    ) -> Result<(), Error> {
        let intervals = frames - 1;
        if paths.iter().any(|p| p.data.stats().0 * intervals > *budget) {
            return Err(limit());
        }
        let (source, others) = paths.split_first_mut().unwrap();
        let first = contours(&source.data)?;
        let widths: Vec<_> = first.iter().map(|c| vec![1; c.curves.len()]).collect();
        let mut grids = vec![widths];
        let mut states = vec![first];
        for (path, &(input, rule)) in others.iter_mut().zip(&guides[1..]) {
            let mut widths = Vec::new();
            let separate = independent(path);
            let warnings = Self::align_impl(
                &mut source.data.clone(),
                &mut path.data,
                separate,
                false,
                rule.and_then(|r| r.subpaths.as_deref()),
                rule.map_or(&[], |r| r.pins.as_slice()),
                Some(&mut widths),
            )
            .map_err(|e| at_input(input, e))?;
            notes.extend(warnings);
            states.push(contours(&path.data)?);
            grids.push(widths);
        }
        for (j, edges) in grids[0].iter().enumerate() {
            let mut offsets = vec![0; states.len()];
            let mut result = vec![Vec::new(); states.len()];
            let mut total = 0;
            *budget = budget
                .checked_sub((1 + usize::from(states[0][j].closed)) * intervals)
                .ok_or_else(limit)?;
            for k in 0..edges.len() {
                let richest = (0..states.len()).max_by_key(|&i| grids[i][j][k]).unwrap();
                let width = grids[richest][j][k];
                total += width;
                if total > MAX_CURVES {
                    return Err(at_input(
                        guides[richest].0,
                        Error::unsupported(
                            "ALIGNMENT_LIMIT",
                            format!(
                                "Simplify subpath {} or adjust its pins to fit {MAX_CURVES} aligned curves.",
                                j + 1
                            ),
                        ),
                    ));
                }
                *budget = budget.checked_sub(width * intervals).ok_or_else(limit)?;
                let span =
                    |i: usize, start: usize| &states[i][j].curves[start..start + grids[i][j][k]];
                if width == 1 {
                    for (i, start) in offsets.iter_mut().enumerate() {
                        result[i].push(states[i][j].curves[*start]);
                        *start += 1;
                    }
                    continue;
                }
                let reference = Contour {
                    closed: false,
                    curves: span(richest, offsets[richest]).to_vec(),
                };
                for (i, start) in offsets.iter_mut().enumerate() {
                    let mut edge = Contour {
                        closed: false,
                        curves: span(i, *start).to_vec(),
                    };
                    *start += edge.curves.len();
                    fit_to_reference(&reference, &mut edge);
                    result[i].extend(edge.curves);
                }
            }
            for (state, curves) in states.iter_mut().zip(result) {
                state[j].curves = curves;
            }
        }
        for (path, state) in paths.iter_mut().zip(states) {
            path.data = finish(&state)?;
        }
        Ok(())
    }

    pub(in crate::svg) fn align_states(
        paths: &mut [&mut Path],
        frames: usize,
        budget: &mut usize,
        notes: &mut Vec<String>,
    ) -> Result<(), Error> {
        let mut states = Vec::<Vec<Contour>>::new();
        for path in paths.iter() {
            let mut list = contours(&path.data)?;
            if let Some(first) = states.first() {
                let order = pair(first, &list, notes)?;
                let mut slots: Vec<_> = list.into_iter().map(Some).collect();
                list = order
                    .into_iter()
                    .map(|j| slots[j].take().unwrap())
                    .collect();
            }
            states.push(list);
        }
        // Check the entire grid before the quadratic cyclic search. One
        // detailed key followed by many small ones can exceed the budget.
        let mut references = Vec::new();
        for j in 0..states[0].len() {
            let index = (0..states.len())
                .max_by_key(|&i| states[i][j].curves.len())
                .unwrap();
            let reference = &states[index][j];
            let commands = reference.curves.len() + 1 + usize::from(reference.closed);
            *budget = budget
                .checked_sub(commands * (frames - 1))
                .ok_or_else(limit)?;
            references.push(index);
        }
        let (first, others) = states.split_first_mut().unwrap();
        for (path, state) in paths[1..].iter().zip(others) {
            orient(first, state, independent(path), notes);
        }
        // Pick the densest oriented key independently for each contour.
        for (j, index) in references.into_iter().enumerate() {
            let reference = copy(&states[index][j]);
            for state in &mut states {
                fit_to_reference(&reference, &mut state[j]);
            }
        }
        for (path, state) in paths.iter_mut().zip(states) {
            path.data = finish(&state)?;
        }
        Ok(())
    }
}
