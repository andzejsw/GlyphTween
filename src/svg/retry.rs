//! Bounded alternatives for point correspondence on native timeline tracks.
use super::{
    Geometry, Icon, Path,
    timeline::{Spec, Track},
};

// Bound both the quadratic knot matching and the cubic contour assignment
// across the project. A complex path need not prevent fixing a small sibling.
const WORK_LIMIT: usize = 1_000_000;

// A key can be painted solely by its pose. Compare it in the track's local
// coordinates so opacity, transforms and occlusion cannot hide a change.
pub(crate) fn artwork(key: &super::timeline::Keyframe) -> Result<String, super::Error> {
    let (viewport, mut paths) = super::parse_svg(&key.svg)?;
    for path in &mut paths {
        key.pose.apply(&mut path.style);
    }
    Ok(Icon { viewport, paths }.render())
}

pub(crate) fn candidate(spec: &Spec, attempt: u32) -> Option<(Spec, String)> {
    let strategy = match attempt {
        1 => "Align corresponding contours and anchors",
        2 => "Advance closed contour starts by one anchor",
        3 => "Move closed contour starts back one anchor",
        4 => "Reverse path direction",
        _ => return None,
    };
    let mut budget = WORK_LIMIT;
    let mut next = spec.clone();
    let mut count = 0;
    for track in &mut next.tracks {
        if track.mask
            || track.hidden
            || track.channels.keys().any(|name| {
                name.starts_with("trim_")
                    || matches!(name.as_str(), "fill" | "stroke" | "stroke_width")
            })
            || track.keyframes.iter().any(|k| {
                k.pose.trim_start != 0. || k.pose.trim_end != 1. || k.pose.trim_offset != 0.
            })
        {
            continue;
        }
        if repair(track, attempt, &mut budget).is_some() {
            count += 1;
        }
    }
    (count > 0).then(|| {
        let unit = if count == 1 { "track" } else { "tracks" };
        (next, format!("{strategy} ({count} {unit})"))
    })
}

fn repair(track: &mut Track, attempt: u32, budget: &mut usize) -> Option<()> {
    let mut icons: Vec<_> = track
        .keyframes
        .iter()
        .map(|k| Icon::normalize(&k.svg, None, true).ok())
        .collect::<Option<_>>()?;
    let mut changed = vec![false; icons.first()?.paths.len()];
    if icons.iter().any(|icon| icon.paths.len() != changed.len()) {
        return None;
    }
    for (index, modified) in changed.iter_mut().enumerate() {
        // Strict timeline compilation requires the same commands in every key.
        let (commands, contours) = icons[0].paths[index].data.stats();
        let cost = commands
            .saturating_pow(2)
            .saturating_add(contours.saturating_pow(3))
            .saturating_mul(icons.len() - 1);
        if cost > *budget {
            continue;
        }
        *budget -= cost;
        let mut paths: Vec<_> = icons.iter().map(|icon| icon.paths[index].clone()).collect();
        // A pose can paint an otherwise unfilled path. The aligner must
        // preserve relative winding in that case too. Copy back geometry only.
        if track.keyframes[0].pose.fill.is_some() {
            for path in &mut paths {
                path.style.remove("fill");
            }
        }
        if propose(&mut paths, attempt).is_some() {
            for (icon, path) in icons.iter_mut().zip(paths) {
                icon.paths[index].data = path.data;
            }
            *modified = true;
        }
    }
    if !changed.contains(&true) || icons.iter().any(|icon| icon.check_size().is_err()) {
        return None;
    }
    // Keep sibling commands intact. Elevating an unrelated stroke to cubics
    // can alter its rasterization and would make the comparison less useful.
    if changed.contains(&false) {
        for (key, icon) in track.keyframes.iter().zip(&mut icons) {
            let (_, original) = super::parse_svg(&key.svg).ok()?;
            if original.len() != changed.len() {
                return None;
            }
            for (i, path) in original.into_iter().enumerate() {
                if !changed[i] {
                    icon.paths[i] = path;
                }
            }
        }
    }
    for (key, icon) in track.keyframes.iter_mut().zip(icons) {
        key.svg = icon.render();
    }
    Some(())
}

// Compare the explicit form of each closing edge. Normalization or spelling
// out an implicit Z alone does not constitute a new correspondence.
fn outline(data: &Geometry) -> Option<Vec<String>> {
    Some(
        data.components()
            .ok()?
            .iter()
            .map(|g| g.sample(g, 0.))
            .collect(),
    )
}

fn propose(paths: &mut [Path], attempt: u32) -> Option<()> {
    let original: Vec<_> = paths
        .iter()
        .map(|p| outline(&p.data))
        .collect::<Option<_>>()?;
    if original.windows(2).all(|pair| pair[0] == pair[1]) {
        return None;
    }
    if attempt == 1 {
        if let [a, b] = paths {
            let independent = a.style.get("fill-rule").is_some_and(|s| s == "evenodd")
                || a.style.get("fill").is_some_and(|s| s == "none");
            Geometry::align(&mut a.data, &mut b.data, independent).ok()?;
        } else {
            let frames = paths.len();
            let mut keys: Vec<_> = paths.iter_mut().collect();
            Geometry::align_states(&mut keys, frames, &mut 131072, &mut Vec::new()).ok()?;
        }
    } else {
        // Alternate the edited endpoint of each interval. Repeated keys
        // keep the same parameterization, so a held shape stays still.
        let mut edit = false;
        for (i, path) in paths.iter_mut().enumerate() {
            if i > 0 && original[i] != original[i - 1] {
                edit = !edit;
            }
            let mut parts = path.data.components().ok()?;
            if edit {
                for part in &mut parts {
                    if attempt == 4 {
                        // Reverse every contour together, including holes.
                        part.edit(1, true, 0).ok()?;
                    } else if part.topology().1 == 1 {
                        let curves = part.stats().0 - 2;
                        let shift = if attempt == 2 { 1 } else { curves - 1 };
                        part.edit(1, false, shift).ok()?;
                    }
                }
            }
            path.data = parts.into_iter().reduce(|mut data, other| {
                data.append(other);
                data
            })?;
        }
        for path in &paths[1..] {
            paths[0].data.check(&path.data).ok()?;
        }
    }
    for (path, old) in paths.iter().zip(original) {
        if outline(&path.data)? != old {
            return Some(());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{analysis, quality::raster};

    const BOX: &str = "M4 4L20 4L20 20L4 20Z";
    const ROTATED: &str = "M20 20L4 20L4 4L20 4Z";
    const REVERSED: &str = "M4 4L4 20L20 20L20 4Z";

    fn sequence(keys: &[&str]) -> Spec {
        let frames = keys
            .iter()
            .map(|d| format!("<svg viewBox='0 0 24 24'><path fill='#cc4488' d='{d}'/></svg>"))
            .collect();
        Spec::sequence(frames, 1200, 60, true, false, Some("linear".into()))
    }

    fn pixels(spec: &Spec, t: f64) -> Vec<u8> {
        raster(&spec.compile().unwrap().frame(t), 48)
            .unwrap()
            .1
            .take()
    }

    #[test]
    fn aligns_bad_start_and_winding_without_changing_key_images() {
        for bad in [ROTATED, REVERSED] {
            let spec = sequence(&[BOX, bad]);
            assert!(pixels(&spec, 0.5).iter().all(|&b| b == 0));
            let (fixed, _) = candidate(&spec, 1).unwrap();
            assert_eq!(pixels(&fixed, 0.), pixels(&spec, 0.));
            assert_eq!(pixels(&fixed, 0.5), pixels(&spec, 0.));
            assert_eq!(pixels(&fixed, 1.), pixels(&spec, 1.));
            assert!(candidate(&fixed, 1).is_none());
        }
    }

    #[test]
    fn repairs_crossings_on_a_concave_outline() {
        let spec = sequence(&[
            "M3 9L12 9L12 4L21 12L12 20L12 15L3 15Z",
            "M21 12L12 20L12 15L3 15L3 9L12 9L12 4Z",
        ]);
        let crossings = |spec: &Spec| {
            let timeline = spec.compile().unwrap();
            (1..10)
                .map(|i| {
                    let (tree, image) = raster(&timeline.frame(i as f64 / 10.), 96).unwrap();
                    analysis::analyze(&tree, &image).unwrap().intersections
                })
                .sum::<usize>()
        };
        assert!(crossings(&spec) > 0);
        assert_eq!(crossings(&candidate(&spec, 1).unwrap().0), 0);
    }

    #[test]
    fn preserves_layers_timing_and_all_keys_including_holds() {
        let mut spec = sequence(&[BOX, ROTATED, ROTATED, REVERSED]);
        let mut mask = spec.tracks[0].clone();
        mask.id = "mask".into();
        mask.mask = true;
        spec.tracks.push(mask);
        let track = &mut spec.tracks[0];
        track.parent = Some("mask".into());
        track.start_ms = 80;
        track.duration_ms = Some(960);
        track.reverse = true;
        track.clip_svg = Some(track.keyframes[0].svg.clone());
        for key in &mut track.keyframes {
            key.pose.fill = Some("#e08010".into());
            key.pose.translate = [key.at, 0.];
            key.pose.opacity = 0.5 + key.at * 0.5;
        }
        spec.compile().unwrap();
        for attempt in 1..=4 {
            let (mut fixed, _) = candidate(&spec, attempt).unwrap();
            fixed.compile().unwrap();
            let keys = &mut fixed.tracks[0].keyframes;
            assert_eq!(keys[1].svg, keys[2].svg);
            for (key, original) in keys.iter_mut().zip(&spec.tracks[0].keyframes) {
                assert_eq!(
                    raster(&key.svg, 48).unwrap().1.data(),
                    raster(&original.svg, 48).unwrap().1.data()
                );
                key.svg.clone_from(&original.svg);
            }
            assert_eq!(
                serde_json::to_value(fixed).unwrap(),
                serde_json::to_value(&spec).unwrap()
            );
        }
    }

    #[test]
    fn keeps_nonzero_holes_even_with_pose_fill() {
        // The hole is present at the first key and filled at the second.
        // Independently reversing one ring would change the target image.
        let mut spec = sequence(&[
            &format!("{BOX} M8 8L8 16L16 16L16 8Z"),
            &format!("{ROTATED} M8 8L16 8L16 16L8 16Z"),
        ]);
        for key in &mut spec.tracks[0].keyframes {
            key.svg = key.svg.replace("#cc4488", "none");
            key.pose.fill = Some("#445588".into());
        }
        assert_ne!(pixels(&spec, 0.), pixels(&spec, 1.));
        for attempt in 1..=4 {
            let (fixed, _) = candidate(&spec, attempt).unwrap();
            for t in [0., 1.] {
                assert_eq!(pixels(&fixed, t), pixels(&spec, t));
            }
        }
    }

    #[test]
    fn reverses_open_strokes_and_leaves_siblings_and_trim_tracks_alone() {
        let line = |d: &str| format!("<path stroke='#222' fill='none' d='{d}'/>");
        let frame = |paths: String| format!("<svg viewBox='0 0 24 24'>{paths}</svg>");
        let sibling = line("M2 3Q10 1 22 3");
        let keys = ["M2 12L22 12", "M22 12L2 12"].map(|d| frame(line(d) + &sibling));
        let mut spec = Spec::sequence(keys.into(), 500, 0, false, false, None);
        let mut trim = spec.tracks[0].clone();
        trim.id = "trim".into();
        for key in &mut trim.keyframes {
            key.svg = frame(sibling.clone());
            key.pose.trim_end = key.at;
        }
        spec.tracks.push(trim);
        spec.compile().unwrap();
        for attempt in [2, 3] {
            assert!(candidate(&spec, attempt).is_none());
        }
        for attempt in [1, 4] {
            let (fixed, _) = candidate(&spec, attempt).unwrap();
            fixed.compile().unwrap();
            assert_eq!(
                fixed.tracks[0].keyframes[0].svg,
                fixed.tracks[0].keyframes[1].svg
            );
            assert!(fixed.tracks[0].keyframes[0].svg.contains("Q10 1 22 3"));
            assert_eq!(
                serde_json::to_value(&fixed.tracks[1]).unwrap(),
                serde_json::to_value(&spec.tracks[1]).unwrap()
            );
        }
    }

    #[test]
    fn skips_static_and_over_budget_paths_and_invalid_attempts() {
        let huge = "L20 4".repeat(1000);
        let large = sequence(&[&format!("M4 4{huge}"), &format!("M4 5{huge}")]);
        large.compile().unwrap();
        for attempt in 1..=4 {
            assert!(candidate(&large, attempt).is_none());
            assert!(candidate(&sequence(&[BOX, BOX]), attempt).is_none());
        }
        let spec = sequence(&[BOX, ROTATED]);
        assert!(candidate(&spec, 0).is_none());
        assert!(candidate(&spec, 5).is_none());
    }
}
