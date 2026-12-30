//! Assemble one track per outline, including invisible slots for missing keys.
use super::{
    Error, Keyframe, Motion, Path, Prepared, Track, correspond, header, paints, write_path,
};
use crate::svg::{Geometry, Icon, repair::can_split};

type Column = Vec<Option<Path>>;

fn track(
    mut column: Column,
    index: usize,
    viewport: [f64; 4],
    budget: &mut usize,
    notes: &mut Vec<String>,
) -> Result<Track, Error> {
    let n = column.len();
    let mut present: Vec<_> = column.iter_mut().flatten().collect();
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
    Geometry::align_states(&mut present, n, budget, notes)?;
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
    let mut keyframes = Vec::with_capacity(n);
    for (i, (path, mut pose)) in paths.into_iter().zip(poses).enumerate() {
        if column[i].is_none() {
            pose.opacity = 0.;
        }
        let mut svg = header(viewport);
        write_path(&mut svg, &path.data.sample(&path.data, 0.), &base);
        svg.push_str("/>\n</svg>\n");
        keyframes.push(Keyframe {
            at: i as f64 / (n - 1) as f64,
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
        keyframes,
    })
}

pub(crate) fn many(frames: Vec<String>) -> Result<Prepared, Error> {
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
            columns = icon.paths.into_iter().map(|p| vec![Some(p)]).collect();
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
    for (i, column) in columns.into_iter().enumerate() {
        tracks.push(
            track(column, i + 1, viewport.unwrap(), &mut budget, &mut notes)
                .map_err(|e| e.at_path(i + 1))?,
        );
    }
    notes.sort();
    notes.dedup();
    Ok(Prepared {
        repairs: tracks.len(),
        motion: Motion::Layers(tracks),
        warnings: notes,
    })
}
