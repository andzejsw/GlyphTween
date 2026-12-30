use std::collections::BTreeSet;

use super::{Budget, Error, Value, array, find, invalid};

const OPTIONAL_FIELDS: [&str; 6] = [
    "at",
    "end",
    "easing",
    "keep_target",
    "return_at",
    "cross_group",
];

// Expand only nonpainting containers. A parent with its own artwork must
// never silently lose that drawing or become an operand alongside its child.
fn expand(tracks: &[Value], ids: &[Value]) -> Result<Vec<Value>, Error> {
    if !(1..=64).contains(&ids.len()) {
        return Err(invalid("Choose 1 to 64 tracks or groups per side."));
    }
    let mut pending: Vec<_> = ids.iter().rev().collect();
    let mut visited = BTreeSet::new();
    let mut out = Vec::new();
    while let Some(id) = pending.pop() {
        let i = find(tracks, id)?;
        if !visited.insert(i) {
            return Err(invalid("Select each group and descendant only once."));
        }
        let t = &tracks[i];
        let before = pending.len();
        pending.extend(
            tracks
                .iter()
                .rev()
                .filter(|v| v["parent"] == *id)
                .map(|v| &v["id"]),
        );
        if before == pending.len() {
            out.push(id.clone());
        } else {
            if t["hidden"] == true || t["mask"] == true || !t["clip_svg"].is_null() {
                return Err(invalid("Expand visible, unclipped groups only."));
            }
            for k in array(&t["keyframes"])? {
                let xml = crate::svg::xml(
                    k["svg"]
                        .as_str()
                        .ok_or_else(|| invalid("Invalid group key."))?,
                )?;
                if !xml.descendants().any(|n| n.has_tag_name("path"))
                    || !xml
                        .descendants()
                        .filter(|n| n.has_tag_name("path"))
                        .all(|n| {
                            n.attribute("d") == Some("M0 0") && n.attribute("fill") == Some("none")
                        })
                {
                    return Err(invalid(
                        "Select leaves directly when the parent has artwork.",
                    ));
                }
            }
        }
    }
    Ok(out)
}

pub(super) fn edit(
    tracks: &mut Vec<Value>,
    data: &Value,
    total: u32,
    budget: &mut Budget,
) -> Result<(), Error> {
    let track_ids = expand(tracks, array(&data["tracks"])?)?;
    let target_ids = expand(tracks, array(&data["targets"])?)?;
    let (track_ids, target_ids) = (track_ids.as_slice(), target_ids.as_slice());
    if !(1..=64).contains(&track_ids.len()) {
        return Err(invalid("morph_sets tracks must contain 1 to 64 IDs"));
    }
    if !(1..=64).contains(&target_ids.len()) {
        return Err(invalid("morph_sets targets must contain 1 to 64 IDs"));
    }

    let mut seen = BTreeSet::new();
    for id in track_ids.iter().chain(target_ids) {
        let name = id
            .as_str()
            .ok_or_else(|| invalid("morph_sets IDs must be strings"))?;
        if !seen.insert(name) {
            return Err(invalid(&format!("morph_sets duplicate ID `{name}`")));
        }
        find(tracks, id)?;
    }

    let combine = match data.get("combine") {
        None => track_ids.len() != target_ids.len(),
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err(invalid("morph_sets combine must be a boolean")),
    };
    if !combine && track_ids.len() != target_ids.len() {
        return Err(invalid(
            "morph_sets pairwise requires equal track and target counts",
        ));
    }
    if combine && target_ids.len() > 1 && data["keep_target"] == true {
        return Err(invalid("Use pairwise morphs to keep multiple targets."));
    }
    let cross = data
        .get("cross_group")
        .map(crate::timeline_edit::parse::<bool>)
        .transpose()?
        .unwrap_or(false);
    if combine {
        for ids in [track_ids, target_ids] {
            if ids.len() > 1 {
                super::artwork::collapse(tracks, ids, total, budget, cross)?;
            }
        }
    }
    for (a, b) in track_ids.iter().zip(target_ids) {
        let mut pair = serde_json::json!({"op":"morph_tracks","track":a,"to":b});
        for key in OPTIONAL_FIELDS {
            if let Some(value) = data.get(key) {
                pair[key] = budget.copy(value)?;
            }
        }
        super::morph_pair(tracks, &pair, total, budget).map_err(|mut e| {
            e.hint = format!("Pair {a} to {b}. {}", e.hint);
            e
        })?;
        if combine {
            break;
        }
    }
    Ok(())
}
