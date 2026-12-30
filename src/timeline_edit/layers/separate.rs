use super::{Budget, Error, array, find, invalid};
use serde_json::Value;

pub(super) fn separate(
    tracks: &mut Vec<Value>,
    data: &Value,
    budget: &mut Budget,
) -> Result<(), Error> {
    let id_value = &data["track"];
    let index = find(tracks, id_value)?;
    let source = &tracks[index];
    let new_ids = array(&data["new_ids"])?;
    if new_ids.is_empty() || tracks.len() + new_ids.len() > 128 {
        return Err(invalid(
            "Provide one new ID per extra contour, within the 128-track limit.",
        ));
    }
    for (i, id) in new_ids.iter().enumerate() {
        if id.as_str().is_none_or(|s| s.trim().is_empty())
            || new_ids[..i].contains(id)
            || tracks.iter().any(|t| t["id"] == *id)
        {
            return Err(invalid("Choose distinct new nonempty track IDs."));
        }
    }
    if tracks.iter().any(|t| t["parent"] == *id_value)
        || source["mask"] == true
        || !source["clip_svg"].is_null()
    {
        return Err(invalid(
            "Separate an unclipped drawing track without children.",
        ));
    }
    let trim = |v: &Value| {
        v.as_object()
            .is_some_and(|o| o.keys().any(|k| k.starts_with("trim_")))
    };
    let keyframes = array(&source["keyframes"])?;
    if trim(&source["channels"]) || keyframes.iter().any(|k| trim(&k["pose"])) {
        return Err(invalid("Remove trim before separating contours."));
    }
    let expected = new_ids.len() + 1;
    let mut pieces = Vec::with_capacity(keyframes.len());
    for keyframe in keyframes {
        let svg = keyframe
            .get("svg")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("keyframe svg must be a string"))?;
        let split = crate::svg::separate_layers(svg)?;
        if split.len() != expected {
            return Err(invalid(
                "all keyframes must split into the same number of pieces",
            ));
        }

        for svg in &split {
            budget.reserve(svg.len() + 1)?;
        }
        pieces.push(split);
    }
    let mut extra_tracks = Vec::with_capacity(new_ids.len());
    for (offset, new_id) in new_ids.iter().enumerate() {
        let mut cloned = budget.copy(source)?;
        cloned["id"] = budget.copy(new_id)?;
        set_piece(&mut cloned, &mut pieces, offset + 1);
        extra_tracks.push(cloned);
    }
    set_piece(&mut tracks[index], &mut pieces, 0);
    tracks.splice(index + 1..index + 1, extra_tracks);
    Ok(())
}

fn set_piece(track: &mut Value, pieces: &mut [Vec<String>], index: usize) {
    for (key, parts) in track["keyframes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(pieces)
    {
        key["svg"] = std::mem::take(&mut parts[index]).into();
    }
}
