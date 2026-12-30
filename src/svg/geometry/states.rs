//! Multi-key alignment uses one order, start and sampling grid per contour.
//! Adjacent pairs must never produce two versions of an intermediate key.
use super::{
    Error, Geometry,
    align::{Contour, area, best_shift, contours, finish, fit_to_reference, pair},
};
use crate::svg::Path;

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

impl Geometry {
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
            *budget = budget.checked_sub(commands * (frames - 1)).ok_or_else(|| {
                Error::unsupported(
                    "ALIGNMENT_LIMIT",
                    "Reduce states or curves to fit 131072 animated commands.",
                )
            })?;
            references.push(index);
        }
        let (first, others) = states.split_first_mut().unwrap();
        for (path, state) in paths[1..].iter().zip(others) {
            let independent = path.style.get("fill-rule").is_some_and(|s| s == "evenodd")
                || path.style.get("fill").is_some_and(|s| s == "none");
            orient(first, state, independent, notes);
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
