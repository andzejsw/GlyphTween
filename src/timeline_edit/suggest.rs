//! Return only recipes that pass the very same validation as an applied edit.
use crate::Error;
use serde_json::{Value, json};
pub(crate) fn suggest(project: &Value, ops: &Value) -> Result<Value, Error> {
    let original_error = match validate(project, ops) {
        Ok(updated) => return Ok(response(ops, Vec::new(), project, &updated)),
        Err(error) => error,
    };
    let Some(list) = ops.as_array().filter(|v| v.len() <= 256) else {
        return Err(original_error);
    };
    if let Some(i) = original_error.command.and_then(|n| n.checked_sub(1))
        && let Some(op) = list.get(i)
        && let Some(at) = hold_start(project, op)
    {
        // A specified arrival might fall in an earlier hold. Fill only a
        // missing start and replay the whole recipe, including preceding edits.
        let mut candidate = ops.clone();
        candidate[i]["at"] = at.into();
        if let Ok(updated) = validate(project, &candidate) {
            return Ok(response(&candidate, vec![i + 1], project, &updated));
        }
        if op.get("cross_group").is_none() {
            candidate[i]["cross_group"] = true.into();
            if let Ok(updated) = validate(project, &candidate) {
                return Ok(response(&candidate, vec![i + 1], project, &updated));
            }
        }
    }
    let eligible: Vec<_> = list
        .iter()
        .enumerate()
        .filter_map(|(i, op)| flag_for(op).map(|flag| (i, flag)))
        .collect();
    if eligible.is_empty() {
        return Err(original_error);
    }
    let mut candidate = ops.clone();
    if let Some(&(i, flag)) = eligible
        .iter()
        .find(|(i, _)| Some(i + 1) == original_error.command)
    {
        candidate[i][flag] = true.into();
        if let Ok(updated) = validate(project, &candidate) {
            return Ok(response(&candidate, vec![i + 1], project, &updated));
        }
    }
    for &(i, flag) in &eligible {
        candidate[i][flag] = true.into();
    }
    let Ok(mut updated) = validate(project, &candidate) else {
        return Err(original_error);
    };
    // Keep retries bounded even for the longest possible batch recipe.
    let mut adjusted = Vec::new();
    for &(i, flag) in &eligible {
        if eligible.len() <= 6 {
            candidate[i].as_object_mut().unwrap().remove(flag);
            if let Ok(trial) = validate(project, &candidate) {
                updated = trial;
                continue;
            }
            candidate[i][flag] = true.into();
        }
        adjusted.push(i + 1);
    }
    Ok(response(&candidate, adjusted, project, &updated))
}

fn hold_start(project: &Value, op: &Value) -> Option<f64> {
    if op["op"] != "morph_tracks" || op.get("at").is_some() {
        return None;
    }
    let end = op["end"].as_f64()?;
    let track = project["tracks"]
        .as_array()?
        .iter()
        .find(|t| t["id"] == op["track"])?;
    let keys = track["keyframes"].as_array()?;
    keys.windows(2).find_map(|pair| {
        let [a, b] = pair else {
            return None;
        };
        let start = a["at"].as_f64()?;
        (start < end && end < b["at"].as_f64()? && a["svg"] == b["svg"] && a["pose"] == b["pose"])
            .then_some(start)
    })
}

fn validate(project: &Value, ops: &Value) -> Result<Value, Error> {
    let mut copy = project.clone();
    crate::project::edit(&mut copy, ops)?;
    Ok(copy)
}

fn response(ops: &Value, adjusted: Vec<usize>, project: &Value, updated: &Value) -> Value {
    json!({
        "ops": ops,
        "adjusted": adjusted,
        "changes": super::changes::summarize(project, updated),
    })
}

fn flag_for(op: &Value) -> Option<&'static str> {
    let object = op.as_object()?;
    let flag = match object.get("op")?.as_str()? {
        "edit_paths" | "add_key" => "repair",
        "set_key" if object.contains_key("svg") => "repair",
        "import_tracks" => "fit",
        "morph_tracks" | "morph_sets" | "boolean_tracks" => "cross_group",
        _ => return None,
    };
    (!object.contains_key(flag)).then_some(flag)
}
