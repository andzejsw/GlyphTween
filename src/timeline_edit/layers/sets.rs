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

pub(super) fn edit(
    tracks: &mut Vec<Value>,
    data: &Value,
    total: u32,
    budget: &mut Budget,
) -> Result<(), Error> {
    let track_ids = array(&data["tracks"])?;
    let target_ids = array(&data["targets"])?;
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
