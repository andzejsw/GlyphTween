//! Assemble one track per outline, including invisible slots for missing keys.
use super::{
    Error, Keyframe, Motion, Path, Prepared, Track, correspond, header, paints, write_path,
};
use crate::svg::{
    Geometry, Icon, States,
    guidance::{State, at_input},
    repair::can_split,
};

type Column = Vec<Option<Path>>;

fn track(
    mut column: Column,
    index: usize,
    source: usize,
    rules: &[State],
    viewport: [f64; 4],
    budget: &mut usize,
    notes: &mut Vec<String>,
) -> Result<Track, Error> {
    let n = column.len();
    let mut present = Vec::new();
    let mut guides = Vec::new();
    for (slot, rule) in column.iter_mut().zip(rules) {
        let guide = rule.align.get(source);
        let input = guide.map_or(rule.input, |g| g.input);
        if let Some(path) = slot {
            if rule.repeat.is_none() || guide.is_some() {
                present.push(path);
                guides.push((input, guide));
            }
        } else if guide.is_some() {
            return Err(at_input(
                input,
                Error::invalid(
                    "INVALID_ALIGNMENT",
                    "The selected source path has no target. Supply a matching outline or correct this input's map.",
                ),
            ));
        }
    }
    let guided = guides.iter().any(|(_, g)| g.is_some());
    if guided {
        let count = present[0].data.stats().1;
        for (p, &(input, guide)) in present.iter().zip(&guides) {
            let target = p.data.stats().1;
            if count != target && (guide.is_some() || count == 1) {
                return Err(at_input(
                    input,
                    Error::invalid(
                        "INVALID_SUBPATH_MAP",
                        "Match subpath counts before pinning. Splitting a guided source or target changes its anchor numbers.",
                    ).counts(count,target),
                ));
            }
        }
    }
    if let Some(target) = present.iter().find(|p| p.data.stats().1 == 2)
        && present.iter().any(|p| p.data.stats().1 == 1)
        && present.iter().all(|p| can_split(&p.style))
    {
        let template = target.data.clone();
        for p in &mut present {
            if p.data.stats().1 == 1 {
                p.data.split_for(&template)?;
            }
        }
        notes.push(format!(
            "Split a filled polygon on path {index}. Inspect intermediate frames."
        ));
    }
    if guided {
        Geometry::align_guided_states(&mut present, &guides, n, budget, notes)?;
    } else {
        Geometry::align_states(&mut present, n, budget, notes)?;
    }
    for (i, rule) in rules.iter().enumerate() {
        if let Some(original) = rule.repeat {
            column[i] = column[original].clone();
        }
    }
    // A missing outline inherits its nearest visible state. It has no
    // influence on matching or subdivision, and is hidden by the group.
    let mut visible = Vec::new();
    for (i, p) in column.iter().enumerate() {
        if p.is_some() {
            visible.push(i);
        }
    }
    if visible.len() < n {
        notes.push(format!("Faded path {index} at absent keyframes."));
    }
    let paths: Vec<_> = (0..n)
        .map(|i| {
            let nearest = *visible.iter().min_by_key(|&&j| i.abs_diff(j)).unwrap();
            column[nearest].as_ref().unwrap()
        })
        .collect();
    let styles: Vec<_> = paths.iter().map(|p| &p.style).collect();
    let (base, poses) = paints(&styles)?;
    let mut keyframes = Vec::<Keyframe>::with_capacity(n);
    for (i, (path, mut pose)) in paths.into_iter().zip(poses).enumerate() {
        let at = i as f64 / (n - 1) as f64;
        if let Some(original) = rules[i].repeat {
            keyframes.push(Keyframe {
                at,
                ..keyframes[original].clone()
            });
            continue;
        }
        if column[i].is_none() {
            pose.opacity = 0.;
        }
        let mut svg = header(viewport);
        write_path(&mut svg, &path.data.sample(&path.data, 0.), &base);
        svg.push_str("/>\n</svg>\n");
        keyframes.push(Keyframe {
            at,
            svg,
            pose,
            easing: None,
        });
    }
    Ok(Track {
        id: format!("path{index}"),
        parent: None,
        clip_svg: None,
        mask: false,
        start_ms: 0,
        duration_ms: None,
        reverse: false,
        channels: Default::default(),
        hidden: false,
        keyframes,
    })
}

pub(crate) fn many(frames: Vec<String>, states: States) -> Result<Prepared, Error> {
    let rules = states.resolve(&frames)?;
    let mut notes = Vec::new();
    let mut columns: Vec<Column> = Vec::new();
    let mut viewport = None;
    let mut input = 0;
    for (i, frame) in frames.into_iter().enumerate() {
        let at = |mut e: Error| {
            e.hint = format!("Keyframe {}. {}", i + 1, e.hint);
            e
        };
        let icon = Icon::normalize(&frame, viewport, true).map_err(at)?;
        viewport = Some(icon.viewport);
        let limit = || {
            at(Error::unsupported(
                "MORPH_LIMIT",
                "Reduce the animation to 128 tracks.",
            ))
        };
        if icon.paths.len() > 128 {
            return Err(limit());
        }
        input += icon.paths.iter().map(|p| p.data.stats().0).sum::<usize>();
        if input > 262144 {
            return Err(at(Error::unsupported(
                "ALIGNMENT_LIMIT",
                "Simplify the input paths before alignment.",
            )));
        }
        if i == 0 {
            for rule in &rules {
                rule.align.check(icon.paths.len())?;
            }
            columns = icon.paths.into_iter().map(|p| vec![Some(p)]).collect();
            continue;
        }
        let rule = &rules[i];
        if let Some(map) = &rule.map
            && (map.len() != icon.paths.len()
                || map.len() != columns.iter().filter(|c| c[0].is_some()).count())
        {
            return Err(at_input(
                rule.input,
                Error::invalid(
                    "INVALID_MAP",
                    "Supply one target per path in input 1. Mapped inputs must have equal path counts.",
                ),
            ));
        }
        if let Some(original) = rule.repeat {
            for c in &mut columns {
                c.push(c[original].clone());
            }
            continue;
        }
        if let Some(map) = &rule.map {
            // An intervening key may have inserted extra tracks. Explicit
            // orders always address the paths of input 1, never those slots.
            let mut paths: Vec<_> = icon.paths.into_iter().map(Some).collect();
            let mut targets = map.iter();
            for c in &mut columns {
                let path = c[0]
                    .as_ref()
                    .and_then(|_| paths[*targets.next().unwrap() - 1].take());
                c.push(path);
            }
            notes.push(format!(
                "Input {} uses explicit path order. Inspect overlap and paint order.",
                rule.input
            ));
            continue;
        }
        // Match against the first appearance of each outline. Ordered matches
        // insert new tracks without changing the order of earlier layers.
        let refs = columns
            .iter()
            .map(|c| c.iter().flatten().next().unwrap().clone())
            .collect();
        let pairs = correspond::matches(refs, icon.paths, None, false, &mut notes).map_err(at)?;
        if pairs.len() > 128 {
            return Err(limit());
        }
        let mut existing = columns.into_iter();
        columns = pairs
            .into_iter()
            .map(|(old, new)| {
                let mut row = if old.is_some() {
                    existing.next().unwrap()
                } else {
                    vec![None; i]
                };
                row.push(new);
                row
            })
            .collect();
    }
    let mut budget = 131072;
    let mut tracks = Vec::new();
    let mut next_source = 0;
    let mut faded = false;
    for (i, column) in columns.into_iter().enumerate() {
        faded |= rules
            .iter()
            .enumerate()
            .any(|(i, rule)| column[rule.repeat.unwrap_or(i)].is_none());
        let source = if column[0].is_some() {
            next_source += 1;
            next_source
        } else {
            0
        };
        tracks.push(
            track(
                column,
                i + 1,
                source,
                &rules,
                viewport.unwrap(),
                &mut budget,
                &mut notes,
            )
            .map_err(|e| {
                let path = if e.code.starts_with("INVALID_") && source != 0 {
                    source
                } else {
                    i + 1
                };
                e.at_path(path)
            })?,
        );
    }
    notes.sort();
    notes.dedup();
    Ok(Prepared {
        repairs: tracks.len(),
        motion: Motion::Layers {
            tracks,
            generated_fades: faded,
        },
        warnings: notes,
    })
}
