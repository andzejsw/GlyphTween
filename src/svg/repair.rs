//! Explicit repair pipeline. Keep strict parsing available as the final check.
use super::{Error, Geometry, Icon, Pair, Path, Style, geometry::MAX_COMMANDS};

fn can_split(style: &Style) -> bool {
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

    fn check_size(&self) -> Result<(), Error> {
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
    let mut order: Vec<usize> = (1..=b.len()).collect();
    if let Some(map) = explicit {
        if map.len() != b.len() {
            return Err(mapping_error());
        }
        for (i, &id) in map.iter().enumerate() {
            let j = order[i..]
                .iter()
                .position(|&n| n == id)
                .ok_or_else(mapping_error)?
                + i;
            order.swap(i, j);
            b.swap(i, j);
        }
        warnings.push(
            "Explicit target order selected. Inspect overlap and paint order in the final frame."
                .to_owned(),
        );
        return Ok(());
    }

    // Only reorder paths with disjoint paint, so z-order cannot change their appearance.
    let mut bounds: Vec<_> = b.iter().map(|p| p.data.bounds()).collect();
    let reorder = b.iter().enumerate().all(|(i, p)| {
        !p.style.contains_key("stroke") && bounds[..i].iter().all(|&q| disjoint(q, bounds[i]))
    });
    if b.len() > 1 && !reorder {
        warnings.push(
            "Keeping document order for strokes or overlapping paths. Use --map to override."
                .into(),
        );
    }
    if reorder {
        for (i, path) in a.iter().enumerate() {
            let from = path.data.bounds();
            let mut best = f64::INFINITY;
            let mut index = i;
            let mut tied = false;
            for j in i..b.len() {
                if b[j].style != path.style {
                    continue;
                }
                let cost = from
                    .iter()
                    .zip(bounds[j])
                    .map(|(x, y)| (x - y).powi(2))
                    .sum::<f64>();
                if cost < best {
                    best = cost;
                    index = j;
                    tied = false;
                } else if cost == best {
                    tied = true;
                }
            }
            if tied {
                warnings.push(format!(
                    "Path {} has equally close matches. Inspect the midpoint or specify --map.",
                    i + 1
                ));
            }
            b.swap(i, index);
            bounds.swap(i, index);
            order.swap(i, index);
        }
        if order.iter().enumerate().any(|(i, &n)| i + 1 != n) {
            warnings.push(format!("Matched target paths in order {order:?}."));
        }
    }
    Ok(())
}

impl Pair {
    pub fn repair(
        from: &str,
        to: &str,
        map: Option<&[usize]>,
    ) -> Result<(Self, Vec<String>), Error> {
        let mut a = Icon::normalize(from, None, true).map_err(|e| e.side("from"))?;
        let mut b = Icon::normalize(to, Some(a.viewport), true).map_err(|e| e.side("to"))?;
        let mut warnings = Vec::new();
        if map.is_none() && a.paths.len() != b.paths.len() {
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
                return Err(at(Error::unsupported(
                    "STYLE_MISMATCH",
                    "Match fill and stroke attributes or choose a different target ordering with --map.",
                )));
            }
            let (n, m) = (left.data.stats().1, right.data.stats().1);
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
            let notes = Geometry::align(&mut left.data, &mut right.data, evenodd).map_err(at)?;
            warnings.extend(notes.into_iter().map(|s| format!("Path {}: {s}", i + 1)));
        }
        a.check_size()?;
        b.check_size()?;
        Ok((Self::parse(&a.render(), &b.render())?, warnings))
    }
}
