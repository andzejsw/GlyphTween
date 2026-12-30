//! Small, read-only requests for clients that do not need artwork in the reply.
use super::{COMMANDS, Request, shape};
use crate::{Error, project::Animation, svg::timeline::channel};
use serde_json::{Value, json};

/// JSON Schema (2020-12) for both native project versions.
pub fn project_schema() -> Value {
    serde_json::from_str(include_str!("project.schema.json")).expect("built-in project schema")
}

pub(super) fn capabilities() -> Value {
    let commands: Vec<_> = COMMANDS.iter().map(|c| c.0).collect();
    let ops: Vec<_> = crate::timeline_edit::OPS.iter().map(|op| op.0).collect();
    json!({
        "package_version":env!("CARGO_PKG_VERSION"), "project_versions":[1,2],
        "commands":commands, "formats":shape("format")["enum"], "properties":channel::PROPERTIES,
        "timeline_ops":ops,"edit_ops":crate::svg::edit_ops(),
        "mcp":cfg!(feature="mcp"),
        "limits":{"input_bytes":16777216,"batch_items":256,"workers":16,
            "tracks":128,"keys":256,"timeline_ops":256}
    })
}

pub(super) fn points(r: &Request) -> Result<Value, Error> {
    let source = match (r.has("svg"), r.has("project")) {
        (true, false) if !r.has("track") && !r.has("index") => r.text("svg")?,
        (false, true) => {
            let Animation::Multi(_) = r.project()? else {
                return Err(super::issue("points requires a v2 project"));
            };
            let track_id = r.text("track")?;
            let index = r
                .opt::<usize>("index")?
                .ok_or_else(|| super::issue("points requires index"))?;
            let tracks = r.0["project"]
                .get("tracks")
                .and_then(Value::as_array)
                .ok_or_else(|| super::issue("project tracks must be an array"))?;
            let track = tracks
                .iter()
                .find(|track| track.get("id").and_then(Value::as_str) == Some(track_id))
                .ok_or_else(|| super::issue("project track not found"))?;
            let keyframes = track
                .get("keyframes")
                .and_then(Value::as_array)
                .ok_or_else(|| super::issue("track keyframes must be an array"))?;
            let keyframe = index
                .checked_sub(1)
                .and_then(|index| keyframes.get(index))
                .ok_or_else(|| super::issue("keyframe index out of range"))?;
            keyframe
                .get("svg")
                .and_then(Value::as_str)
                .ok_or_else(|| super::issue("keyframe svg must be a string"))?
        }
        _ => {
            return Err(super::issue(
                "Supply svg alone or a v2 project with track and one-based index.",
            ));
        }
    };

    crate::svg::Icon::normalize(source, None, true)?.points(
        r.opt::<usize>("path")?.unwrap_or(1),
        r.opt::<usize>("subpath")?.unwrap_or(1),
    )
}

pub(super) fn describe(r: &Request) -> Result<Value, Error> {
    let (duration, delay, repeat) = r.project()?.timing();
    let data = &r.0["project"];
    let selected = r.has("track").then(|| r.text("track")).transpose()?;
    let channel = r.has("channel").then(|| r.text("channel")).transpose()?;
    if channel.is_some() && selected.is_none() {
        return Err(super::issue("Select a track when inspecting a channel."));
    }
    let mut tracks = Vec::new();
    if let Some(items) = data["tracks"].as_array() {
        for t in items {
            if selected.is_some_and(|id| t["id"] != id) {
                continue;
            }
            let start = t["start_ms"].as_u64().unwrap_or(0);
            let mut item = json!({"id":t["id"],"start_ms":start,
                "duration_ms":t["duration_ms"].as_u64().unwrap_or(u64::from(duration)-start),
                "keys":t["keyframes"].as_array().map_or(0,Vec::len)});
            for field in ["mask", "hidden", "reverse"] {
                if t[field] == true {
                    item[field] = true.into();
                }
            }
            if !t["parent"].is_null() {
                item["parent"] = t["parent"].clone();
            }
            if t["clip_svg"].is_string() {
                item["clip"] = true.into();
            }
            if let Some(name) = channel {
                let keys = t["channels"][name].as_array().ok_or_else(|| {
                    super::issue("Choose a channel listed in this track's summary.")
                })?;
                item["channels"][name] = keys.len().into();
                item["channel_keys"] = json!(keys);
            } else if let Some(channels) = t["channels"].as_object() {
                for (name, keys) in channels {
                    item["channels"][name] = json!(keys.as_array().map_or(0, Vec::len));
                }
            }
            if selected.is_some() && channel.is_none() {
                item["keyframes"] = t["keyframes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|key| {
                        let mut summary = json!({"at":key["at"]});
                        for field in ["easing", "pose"] {
                            if let Some(value) = key.get(field) {
                                summary[field] = value.clone();
                            }
                        }
                        summary
                    })
                    .collect();
            }
            tracks.push(item);
        }
    }
    if selected.is_some() && tracks.is_empty() {
        return Err(super::issue(
            "Choose an existing track id in a version 2 project.",
        ));
    }
    let mut out = json!({"project_version":data["version"],"duration_ms":duration,"delay_ms":delay,
        "loop":repeat,"tracks":tracks});
    if let Some(keys) = data["opacity"].as_array() {
        out["opacity"] = json!(keys);
    }
    if data["generated_fades"] == true {
        out["generated_fades"] = true.into();
    }
    Ok(out)
}

// Run the real encoder. Unsupported target combinations are a useful answer;
// malformed projects and invalid requests still use the usual error path.
pub(super) fn preflight(r: &Request, project: Animation) -> Result<Value, Error> {
    let format = r.0.get("format").and_then(Value::as_str).unwrap_or("svg");
    let fidelity = r.flag("fidelity")?.then(|| match &project {
        Animation::Simple(..) => json!([]),
        Animation::Multi(timeline) => timeline.fidelity(format, &r.0["project"]),
    });
    match r.export(&project, true) {
        Ok(_) => {
            let mut result = json!({"format":format,"compatible":true});
            if let Some(notes) = fidelity {
                result["fidelity"] = notes;
            }
            Ok(result)
        }
        Err(err) if err.exit == 3 => {
            Ok(json!({"format":format,"compatible":false,"diagnostic":err}))
        }
        Err(err) => Err(err),
    }
}
