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
        "timeline_ops":ops,
        "mcp":cfg!(feature="mcp"),
        "limits":{"input_bytes":16777216,"batch_items":256,"workers":16,
            "tracks":128,"keys":256,"timeline_ops":256}
    })
}

pub(super) fn describe(r: &Request) -> Result<Value, Error> {
    let (duration, delay, repeat) = r.project()?.timing();
    let data = &r.0["project"];
    let mut tracks = Vec::new();
    if let Some(items) = data["tracks"].as_array() {
        for t in items {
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
            if let Some(channels) = t["channels"].as_object() {
                for (name, keys) in channels {
                    item["channels"][name] = json!(keys.as_array().map_or(0, Vec::len));
                }
            }
            tracks.push(item);
        }
    }
    Ok(
        json!({"project_version":data["version"],"duration_ms":duration,"delay_ms":delay,
        "loop":repeat,"tracks":tracks}),
    )
}

// Run the real encoder. Unsupported target combinations are a useful answer;
// malformed projects and invalid requests still use the usual error path.
pub(super) fn preflight(r: &Request, project: Animation) -> Result<Value, Error> {
    let format = r.0.get("format").and_then(Value::as_str).unwrap_or("svg");
    match r.export(project, true) {
        Ok(_) => Ok(json!({"format":format,"compatible":true})),
        Err(err) if err.exit == 3 => {
            Ok(json!({"format":format,"compatible":false,"diagnostic":err}))
        }
        Err(err) => Err(err),
    }
}
