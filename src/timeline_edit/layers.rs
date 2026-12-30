//! Layer edits operate on the private project shared by one timeline recipe.
mod artwork;
mod cross;
mod layout;
mod outline;
mod separate;
mod sets;
mod transforms;
use super::{Budget, array, check_id, find, invalid};
use crate::{Error, svg::Icon};
use serde_json::Value;
use transforms::{compose, group_poses, uncompose};

pub(super) fn minimum(op: &str) -> usize {
    match op {
        "align_tracks" | "morph_sets" => 1,
        "distribute_tracks" => 3,
        _ => 2,
    }
}

fn selection(tracks: &[Value], data: &Value, op: &str) -> Result<Vec<usize>, Error> {
    let ids = if op == "morph_tracks" {
        vec![&data["track"], &data["to"]]
    } else {
        let ids = array(&data["tracks"])?;
        let min = minimum(op);
        if !(min..=128).contains(&ids.len()) {
            return Err(invalid(&format!("Select {min} to 128 distinct tracks.")));
        }
        ids.iter().collect()
    };
    let mut indices = Vec::new();
    for id in ids {
        let i = find(tracks, id)?;
        let layer = &tracks[i];
        if indices.contains(&i) {
            return Err(invalid("Select each track only once."));
        }
        if data["cross_group"] != true
            && let Some(&first) = indices.first()
            && layer["parent"] != tracks[first]["parent"]
        {
            return Err(invalid(
                "Use reparent_track to place the operands under one parent first.",
            ));
        }
        if layer["mask"] == true
            || !layer["clip_svg"].is_null()
            || tracks.iter().any(|t| t["parent"] == *id)
        {
            return Err(invalid(
                "Choose unclipped drawing tracks without children. A common parent can clip them.",
            ));
        }
        if let Some(channels) = layer["channels"].as_object() {
            for keys in channels.values() {
                super::check_keys(array(keys)?)?;
            }
        }
        indices.push(i);
    }
    Ok(indices)
}

pub(super) fn edit(project: &mut Value, data: &Value, budget: &mut Budget) -> Result<(), Error> {
    let total = project["duration_ms"].as_u64().unwrap() as u32;
    let tracks = project["tracks"].as_array_mut().unwrap();
    let op = data["op"].as_str().unwrap();
    if op == "morph_tracks" {
        return morph_pair(tracks, data, total, budget);
    }
    if op == "morph_sets" {
        return sets::edit(tracks, data, total, budget);
    }
    if op == "separate_track" {
        return separate::separate(tracks, data, budget);
    }
    if op == "boolean_tracks" {
        let indices = selection(tracks, data, op)?;
        let mut saved = Vec::new();
        if data
            .get("cross_group")
            .map(super::parse::<bool>)
            .transpose()?
            .unwrap_or(false)
        {
            for &i in &indices[1..] {
                if let Some(original) = cross::map_target(tracks, indices[0], i, total, budget)?
                    && data["keep_target"] == true
                {
                    saved.push((i, original));
                }
            }
        }
        artwork::edit(tracks, indices, data, total, budget)?;
        for (i, original) in saved {
            tracks[i] = original;
        }
        return Ok(());
    }
    if matches!(op, "align_tracks" | "distribute_tracks") {
        let indices = selection(tracks, data, op)?;
        return layout::edit(tracks, indices, data);
    }
    let i = find(tracks, &data["track"])?;
    match op {
        "set_visibility" => {
            let visible = data["visible"]
                .as_bool()
                .ok_or_else(|| invalid("Set visible to true or false."))?;
            if visible {
                tracks[i].as_object_mut().unwrap().remove("hidden");
            } else {
                tracks[i]["hidden"] = true.into();
            }
            Ok(())
        }
        "duplicate_group" => duplicate(tracks, i, &data["new_id"], budget),
        "reparent_track" => reparent(tracks, i, &data["parent"], total, budget),
        "outline_track" => outline::apply(&mut tracks[i], budget),
        "edit_paths" => edit_paths(&mut tracks[i], data, budget).map_err(|mut e| {
            e.hint = format!("Track {}. {}", data["track"], e.hint);
            e
        }),
        "flatten_group" => flatten(tracks, &data["track"], total, budget),
        "convert_track" => {
            let mask = data["mask"]
                .as_bool()
                .ok_or_else(|| invalid("Set mask to true for clipping or false for drawing."))?;
            if mask {
                if !tracks[i]["clip_svg"].is_null() {
                    return Err(invalid(
                        "Move clip_svg to a separate parent before converting this track to a mask.",
                    ));
                }
                if !tracks
                    .iter()
                    .enumerate()
                    .any(|(j, t)| j != i && t["mask"] != true)
                {
                    return Err(invalid(
                        "Add a drawing track before converting the last drawing to a mask.",
                    ));
                }
                tracks[i]["mask"] = true.into();
            } else if tracks[i]["mask"] == true {
                tracks[i].as_object_mut().unwrap().remove("mask");
            }
            Ok(())
        }
        _ => unreachable!(),
    }
}

fn morph_pair(
    tracks: &mut Vec<Value>,
    data: &Value,
    total: u32,
    budget: &mut Budget,
) -> Result<(), Error> {
    let cross = data
        .get("cross_group")
        .map(super::parse::<bool>)
        .transpose()?
        .unwrap_or(false);
    let indices = selection(tracks, data, "morph_tracks")?;
    let target = indices[1];
    let original = if cross {
        cross::map_target(tracks, indices[0], target, total, budget)?
    } else {
        None
    };
    artwork::edit(tracks, indices, data, total, budget)?;
    if data["keep_target"] == true
        && let Some(saved) = original
    {
        tracks[target] = saved;
    }
    Ok(())
}

fn edit_paths(track: &mut Value, data: &Value, budget: &mut Budget) -> Result<(), Error> {
    let keys = track["keyframes"].as_array_mut().unwrap();
    let selected = data
        .get("index")
        .map(|v| super::index(v, keys.len()))
        .transpose()?;
    let linked = match selected {
        Some(i) => Some((i, super::linked::span(keys, i, data)?)),
        None if data.get("linked").is_some() => {
            return Err(invalid("Provide index with linked for edit_paths."));
        }
        None => None,
    };
    // Apply identical de Casteljau splits to neighbors when we know exactly
    // which edges the recipe subdivides. Other edits stay on the selected key.
    let ops = &data["ops"];
    let splits = if selected.is_some() && data["repair"] == true {
        let edits = super::array(ops)?;
        if edits.iter().all(|e| {
            matches!(
                e["op"].as_str(),
                Some("insert" | "move" | "handle" | "corner" | "bend" | "smooth")
            )
        }) {
            Value::Array(
                edits
                    .iter()
                    .filter(|e| e["op"] == "insert")
                    .cloned()
                    .collect(),
            )
        } else {
            Value::Null
        }
    } else {
        Value::Null
    };
    for (i, key) in keys.iter_mut().enumerate() {
        let recipe = if selected.is_none_or(|j| i == j) {
            ops
        } else if linked.as_ref().is_some_and(|(_, range)| range.contains(&i)) {
            continue;
        } else if splits.as_array().is_some_and(|v| !v.is_empty()) {
            &splits
        } else {
            continue;
        };
        let source = key["svg"]
            .as_str()
            .ok_or_else(|| invalid("Provide SVG text on each key."))?;
        let svg = Icon::normalize(source, None, true)
            .and_then(|icon| icon.apply_edits(recipe, true))
            .map_err(|mut e| {
                e.hint = format!("Key {}. {}", i + 1, e.hint);
                e
            })?["svg"]
            .take();
        budget.charge(&svg, 1)?;
        key["svg"] = svg;
    }
    if let Some((index, range)) = linked {
        super::linked::propagate(keys, index, range, budget)?;
    }
    super::repair(keys, data, budget)
}

fn duplicate(
    tracks: &mut Vec<Value>,
    root: usize,
    new_id: &Value,
    budget: &mut Budget,
) -> Result<(), Error> {
    check_id(tracks, new_id)?;
    // A child can precede its parent. Discover the subtree first, then append
    // in the original array order so sibling paint order is unchanged.
    let mut selected = vec![false; tracks.len()];
    let mut pending = vec![root];
    while let Some(i) = pending.pop() {
        selected[i] = true;
        for (j, track) in tracks.iter().enumerate() {
            if track["parent"] == tracks[i]["id"] {
                pending.push(j);
            }
        }
    }
    if tracks.len() + selected.iter().filter(|&&b| b).count() > 128 {
        return Err(invalid("Keep at most 128 tracks after copying the group."));
    }
    for (i, _) in selected.into_iter().enumerate().filter(|&(_, b)| b) {
        let mut rename = |id: &Value| {
            if *id == tracks[root]["id"] {
                return budget.copy(new_id);
            }
            budget.charge(new_id, 1)?;
            budget.charge(id, 1)?;
            Ok(Value::String(format!(
                "{}/{}",
                new_id.as_str().unwrap(),
                id.as_str().unwrap()
            )))
        };
        let id = rename(&tracks[i]["id"])?;
        check_id(tracks, &id)?;
        let parent = (i != root)
            .then(|| rename(&tracks[i]["parent"]))
            .transpose()?;
        let mut copy = budget.copy(&tracks[i])?;
        copy["id"] = id;
        if let Some(parent) = parent {
            copy["parent"] = parent;
        }
        tracks.push(copy);
    }
    Ok(())
}

fn flatten(
    tracks: &mut Vec<Value>,
    target: &Value,
    total: u32,
    budget: &mut Budget,
) -> Result<(), Error> {
    // Both the group and its children may paint. Promote only direct children
    // immediately after the group's own drawing, even in an interleaved list.
    let (mut children, mut rest): (Vec<_>, Vec<_>) = std::mem::take(tracks)
        .into_iter()
        .partition(|t| t["parent"] == *target);
    if children.is_empty() {
        return Err(invalid("Choose a group track with at least one child."));
    }
    let i = find(&rest, target)?;
    let group = &rest[i];
    if group["mask"] == true || !group["clip_svg"].is_null() {
        return Err(invalid(
            "Keep the clipping group to preserve its mask or clip_svg on all children.",
        ));
    }
    let poses = group_poses(group, true)?;
    if poses.iter().any(|p| p.opacity != 1.) {
        return Err(invalid(
            "Keep the group to preserve compositing, or use constant group opacity 1.",
        ));
    }
    for child in &mut children {
        compose(group, &poses, child, total).map_err(|mut e| {
            e.hint = format!("Child {}. {}", child["id"], e.hint);
            e
        })?;
        if group["hidden"] == true {
            child["hidden"] = true.into();
        }
        if group["parent"].is_null() {
            child.as_object_mut().unwrap().remove("parent");
        } else {
            child["parent"] = budget.copy(&group["parent"])?;
        }
    }
    rest.splice(i + 1..i + 1, children);
    *tracks = rest;
    Ok(())
}

fn ancestors<'a>(
    tracks: &'a [Value],
    mut id: &'a Value,
    child: usize,
) -> Result<Vec<usize>, Error> {
    let mut path = Vec::new();
    while !id.is_null() {
        let i = find(tracks, id)?;
        if i == child || path.contains(&i) {
            return Err(invalid("Reparenting would create a parent cycle."));
        }
        path.push(i);
        id = &tracks[i]["parent"];
    }
    Ok(path)
}

fn reparent(
    tracks: &mut [Value],
    i: usize,
    parent: &Value,
    total: u32,
    budget: &mut Budget,
) -> Result<(), Error> {
    let mut old = ancestors(tracks, &tracks[i]["parent"], i)?;
    let mut new = ancestors(tracks, parent, i)?;
    // Shared transforms, including non-invertible ones, cancel symbolically.
    while !old.is_empty() && old.last() == new.last() {
        old.pop();
        new.pop();
    }
    let mut child = tracks[i].take();
    for j in old {
        let group = &tracks[j];
        compose(group, &group_poses(group, false)?, &mut child, total)?;
    }
    for j in new.into_iter().rev() {
        let group = &tracks[j];
        uncompose(group, group_poses(group, false)?, &mut child, total)?;
    }
    if parent.is_null() {
        child.as_object_mut().unwrap().remove("parent");
    } else {
        child["parent"] = budget.copy(parent)?;
    }
    tracks[i] = child;
    Ok(())
}
