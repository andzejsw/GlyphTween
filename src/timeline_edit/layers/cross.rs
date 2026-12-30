//! Only transforms along non-shared ancestry need to be mapped.
use super::{Budget, Error, Value, ancestors, group_poses, invalid, reparent};
pub(super) fn map_target(
    tracks: &mut [Value],
    source: usize,
    target: usize,
    total: u32,
    budget: &mut Budget,
) -> Result<Option<Value>, Error> {
    if tracks[source]["parent"] == tracks[target]["parent"] {
        return Ok(None);
    }
    let mut old = ancestors(tracks, &tracks[target]["parent"], target)?;
    let mut new = ancestors(tracks, &tracks[source]["parent"], target)?;
    while !old.is_empty() && old.last() == new.last() {
        old.pop();
        new.pop();
    }
    for idx in old.into_iter().chain(new) {
        let v = &tracks[idx];
        if v["mask"] == true || !v["clip_svg"].is_null() || v["hidden"] == true {
            return Err(invalid(
                "Cannot move a morph across a clip or hidden group.",
            ));
        }
        let poses = group_poses(v, true)?;
        let first = &poses[0];
        if poses.iter().any(|p| {
            p.opacity != 1.
                || p.rotation != first.rotation
                || p.translate != first.translate
                || p.scale != first.scale
                || p.pivot != first.pivot
        }) {
            return Err(invalid(
                "Keep non-shared groups opaque with fixed transforms for a cross-group morph.",
            ));
        }
    }
    let parent = tracks[source]["parent"].clone();
    let original = budget.copy(&tracks[target])?;
    reparent(tracks, target, &parent, total, budget)?;
    Ok(Some(original))
}
