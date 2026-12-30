//! Explicit repair pipeline with the same final compatibility checks as strict pairs.
use super::{
    Error, Geometry, Icon, Pair, Path, Style,
    geometry::{MAX_COMMANDS, assignment},
};
use std::collections::BTreeMap;

const MAX_ASSIGNMENT: usize = 128;

pub(super) fn can_split(style: &Style) -> bool {
    !style.contains_key("stroke") && !style.get("fill").is_some_and(|s| s == "none")
}

fn disjoint(a: [f64; 4], b: [f64; 4]) -> bool {
    a[2] < b[0] || b[2] < a[0] || a[3] < b[1] || b[3] < a[1]
}

impl Icon {
    pub fn edit(
        &mut self,
        path: usize,
        subpath: usize,
        reverse: bool,
        shift: usize,
    ) -> Result<(), Error> {
        let selected = path
            .checked_sub(1)
            .and_then(|i| self.paths.get_mut(i))
            .ok_or_else(|| {
                Error::invalid(
                    "INVALID_PATH_INDEX",
                    "Select an existing path, starting at 1.",
                )
            })?;
        selected
            .data
            .edit(subpath, reverse, shift)
            .map_err(|e| e.at_path(path))?;
        self.check_size()
    }

    pub(super) fn check_size(&self) -> Result<(), Error> {
        if self.paths.iter().map(|p| p.data.stats().0).sum::<usize>() > MAX_COMMANDS {
            return Err(Error::unsupported(
                "TOO_MANY_COMMANDS",
                "Simplify the outlines before repair.",
            ));
        }
        Ok(())
    }

    fn combine_disjoint(&mut self) -> Result<(), Error> {
        let first = &self.paths[0];
        if !can_split(&first.style)
            || self.paths.iter().enumerate().any(|(i, p)| {
                p.style != first.style
                    || self.paths[..i]
                        .iter()
                        .any(|q| !disjoint(q.data.bounds(), p.data.bounds()))
            })
        {
            return Err(Error::unsupported(
                "PATH_COUNT_MISMATCH",
                "Only disjoint fills with identical paint can be combined automatically. Match the path counts manually.",
            ));
        }
        for path in self.paths.split_off(1) {
            self.paths[0].data.append(path.data);
        }
        Ok(())
    }
}

fn mapping_error() -> Error {
    Error::invalid(
        "INVALID_MAP",
        "Supply one unique 1-based target index per source path, for example --map 2,1.",
    )
}

fn style_error() -> Error {
    Error::unsupported(
        "STYLE_MISMATCH",
        "Match fill and stroke attributes or choose a different target ordering with --map.",
    )
}

fn automatic_order(
    a: &[Path],
    b: &[Path],
    bounds: &[[f64; 4]],
    warnings: &mut Vec<String>,
) -> Result<Vec<usize>, Error> {
    // Independent paint groups keep impossible matches out of the cost matrix.
    let mut groups = BTreeMap::<_, (Vec<usize>, Vec<usize>)>::new();
    for (i, p) in a.iter().enumerate() {
        groups.entry(&p.style).or_default().0.push(i);
    }
    for (j, p) in b.iter().enumerate() {
        groups.entry(&p.style).or_default().1.push(j);
    }
    let left: Vec<_> = a.iter().map(|p| p.data.topology()).collect();
    let right: Vec<_> = b.iter().map(|p| p.data.topology()).collect();
    let mut order = vec![0; a.len()];
    for (style, (mut sources, mut targets)) in groups {
        if sources.len() > targets.len() {
            return Err(style_error().at_path(sources[targets.len()] + 1));
        }
        if sources.len() < targets.len() {
            // Equal total path counts guarantee another group has a shortage.
            continue;
        }
        if sources.len() == 1 {
            order[sources[0]] = targets[0] + 1;
            continue;
        }
        if sources.len() <= MAX_ASSIGNMENT {
            // Only allow one-to-two polygon splits in the direction required
            // by the count imbalance. Never split two already compatible pairs.
            let singles_a = sources.iter().filter(|&&i| left[i] == (0, 1)).count();
            let singles_b = targets.iter().filter(|&&j| right[j] == (0, 1)).count();
            let split = if can_split(style) && singles_a != singles_b {
                Some(if singles_a > singles_b {
                    ((0, 1), (0, 2))
                } else {
                    ((0, 2), (0, 1))
                })
            } else {
                None
            };
            let costs: Vec<Vec<f64>> = sources
                .iter()
                .map(|&i| {
                    let from = a[i].data.bounds();
                    targets
                        .iter()
                        .map(|&j| {
                            if left[i] != right[j] && split != Some((left[i], right[j])) {
                                return f64::INFINITY;
                            }
                            from.iter()
                                .zip(bounds[j])
                                .map(|(x, y)| (x - y).powi(2))
                                .sum()
                        })
                        .collect()
                })
                .collect();
            if let Some((matching, ambiguous)) = assignment(&costs) {
                if ambiguous {
                    warnings.push(format!(
                        "Several target path orders have equal cost for the paint group containing path {}. Inspect the midpoint or specify --map.",
                        sources[0] + 1
                    ));
                }
                for (i, k) in sources.into_iter().zip(matching) {
                    order[i] = targets[k] + 1;
                }
                continue;
            }
        } else {
            warnings.push(format!(
                "More than {MAX_ASSIGNMENT} paths share the paint of path {}. Keeping document order within each topology. Use --map to override.",
                sources[0] + 1
            ));
        }
        // Bounded fallback. For incompatible groups this also leaves the
        // specific closure, split or subpath diagnostic to the repair step.
        sources.sort_by_key(|&i| left[i]);
        targets.sort_by_key(|&j| right[j]);
        for (i, j) in sources.into_iter().zip(targets) {
            order[i] = j + 1;
        }
    }
    Ok(order)
}

fn pair_paths(
    a: &[Path],
    b: &mut [Path],
    explicit: Option<&[usize]>,
    warnings: &mut Vec<String>,
) -> Result<(), Error> {
    if a.len() != b.len() {
        return Err(Error::unsupported(
            "PATH_COUNT_MISMATCH",
            "Match the number of paths before aligning them.",
        )
        .counts(a.len(), b.len()));
    }
    let automatic;
    let map = if let Some(map) = explicit {
        if map.len() != b.len() {
            return Err(mapping_error());
        }
        warnings.push(
            "Explicit target order selected. Inspect overlap and paint order in the final frame."
                .to_owned(),
        );
        map
    } else {
        if b.len() < 2 {
            return Ok(());
        }
        // Only reorder paths with disjoint paint, so z-order cannot change their appearance.
        let bounds: Vec<_> = b.iter().map(|p| p.data.bounds()).collect();
        if b.iter().enumerate().any(|(i, p)| {
            p.style.contains_key("stroke") || bounds[..i].iter().any(|&q| !disjoint(q, bounds[i]))
        }) {
            warnings.push(
                "Keeping document order for strokes or overlapping paths. Use --map to override."
                    .into(),
            );
            return Ok(());
        }
        automatic = automatic_order(a, b, &bounds, warnings)?;
        if automatic.iter().enumerate().any(|(i, &n)| i + 1 != n) {
            warnings.push(format!("Matched target paths in order {automatic:?}."));
        }
        &automatic
    };
    let mut order: Vec<usize> = (1..=b.len()).collect();
    for (i, &id) in map.iter().enumerate() {
        let j = order[i..]
            .iter()
            .position(|&n| n == id)
            .ok_or_else(mapping_error)?
            + i;
        order.swap(i, j);
        b.swap(i, j);
    }
    Ok(())
}

impl Pair {
    pub fn repair(
        from: &str,
        to: &str,
        map: Option<&[usize]>,
        guide: &super::Guidance,
    ) -> Result<(Self, Vec<String>), Error> {
        Self::repair_cached(from, to, map, guide, super::morph::Cached::default())
    }

    pub(crate) fn repair_cached(
        from: &str,
        to: &str,
        map: Option<&[usize]>,
        guide: &super::Guidance,
        cached: super::morph::Cached<'_>,
    ) -> Result<(Self, Vec<String>), Error> {
        let mut a = match cached.from {
            Some(icon) => icon.clone(),
            None => Icon::normalize(from, None, true).map_err(|e| e.side("from"))?,
        };
        // A different target viewport requires a fresh fit, including stroke scaling.
        let mut b = match cached.to {
            Some(icon) if icon.viewport == a.viewport => icon.clone(),
            _ => Icon::normalize(to, Some(a.viewport), true).map_err(|e| e.side("to"))?,
        };
        let mut warnings = Vec::new();
        guide.check(a.paths.len())?;
        if guide.is_empty() && map.is_none() && a.paths.len() != b.paths.len() {
            if a.paths.len() == 1 {
                b.combine_disjoint()?;
            } else if b.paths.len() == 1 {
                a.combine_disjoint()?;
            }
            warnings.push("Combined disjoint filled paths into one compound path.".into());
        }
        pair_paths(&a.paths, &mut b.paths, map, &mut warnings)?;
        for (i, (left, right)) in a.paths.iter_mut().zip(&mut b.paths).enumerate() {
            let at = |e: Error| e.at_path(i + 1);
            if left.style != right.style {
                return Err(at(style_error()));
            }
            let (n, m) = (left.data.stats().1, right.data.stats().1);
            if n != m && guide.get(i + 1).is_some() {
                return Err(at(Error::invalid(
                    "INVALID_SUBPATH_MAP",
                    "Use equal subpath counts for a guided pair. Split or combine contours before alignment.",
                )));
            }
            if n != m {
                if !can_split(&left.style) || !matches!((n, m), (1, 2) | (2, 1)) {
                    return Err(at(Error::unsupported("SUBPATH_COUNT_MISMATCH","Match the outlines manually. Automatic splitting supports one solid polygon and two separated fills.").counts(n,m)));
                }
                if n == 1 {
                    left.data.split_for(&right.data).map_err(at)?;
                } else {
                    right.data.split_for(&left.data).map_err(at)?;
                }
                warnings.push(format!(
                    "Split the filled polygon at path {}. Inspect the midpoint.",
                    i + 1
                ));
            }
            let evenodd = left.style.get("fill-rule").is_some_and(|s| s == "evenodd")
                || left.style.get("fill").is_some_and(|s| s == "none");
            let notes = if let Some(rule) = guide.get(i + 1) {
                Geometry::align_guided(
                    &mut left.data,
                    &mut right.data,
                    evenodd,
                    rule.subpaths.as_deref(),
                    &rule.pins,
                )
            } else {
                Geometry::align(&mut left.data, &mut right.data, evenodd)
            }
            .map_err(at)?;
            warnings.extend(notes.into_iter().map(|s| format!("Path {}: {s}", i + 1)));
        }
        a.check_size()?;
        b.check_size()?;
        // Both icons are already normalized into one viewport. Validate the
        // new controls directly, avoiding an XML write and reparse per icon.
        for (icon, side) in [(&a, "from"), (&b, "to")] {
            for (i, path) in icon.paths.iter().enumerate() {
                path.data
                    .validate_coordinates()
                    .map_err(|e| e.at_path(i + 1).side(side))?;
            }
        }
        Ok((Self::from_paths(a.viewport, a.paths, b.paths)?, warnings))
    }
}
