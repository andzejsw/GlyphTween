//! Keep edits private until validation and the target export succeed.
use super::{Request, issue};
use crate::{
    Error,
    quality::{self, Source},
};
use serde_json::{Value, json};

fn stage_error(mut error: crate::Error, stage: &str) -> crate::Error {
    error.hint = format!("{stage}: {}", error.hint);
    error
}

pub(super) fn run(mut req: Value, include: impl Fn(&str) -> bool) -> Result<Value, Error> {
    let want_project = req.get("fields").is_some() && include("project");
    let format = match req.get("format") {
        None => "svg",
        Some(Value::String(s)) if s == "svg" => "svg",
        Some(Value::String(s)) if s == "avd" => "avd",
        Some(Value::String(s)) if s == "vector" => "vector",
        Some(Value::String(s)) if s == "sheet" => "sheet",
        Some(Value::String(s)) if s == "png-frames" => "png-frames",
        Some(Value::String(s)) if s == "svg-frames" => "svg-frames",
        Some(Value::String(s)) if s == "web" => "web",
        Some(Value::String(s)) if s == "zip" => "zip",
        _ => return Err(issue("Unknown export format.")),
    };
    if (format == "vector") != req.get("at").is_some() {
        return Err(issue(
            "Provide at only for vector output, where it is required.",
        ));
    }
    let mut output = json!({});
    if let Some(ops) = req.get_mut("ops").map(Value::take) {
        let mut timeline = json!({"command":"timeline","fields":["project","changes"]});
        timeline["project"] = req["project"].take();
        timeline["ops"] = ops;
        let mut edited = crate::execute(timeline).map_err(|e| stage_error(e, "timeline"))?;
        req["project"] = edited["project"].take();
        output["changes"] = edited["changes"].take();
    }
    let mut r = Request(req);
    let source = Source::Project(r.project().map_err(|e| stage_error(e, "validate"))?);
    let columns = r.0.as_object_mut().unwrap().remove("columns");
    let (frames, size, _) = r.resolution()?;
    let report = quality::assess_project(
        &source,
        frames,
        size,
        false,
        r.flag("allow_empty_ends")?,
        r.flag("key_aware")?,
        Some(&r.0["project"]),
    )
    .map_err(|e| stage_error(e, "validate"))?;
    output["validation"] = json!(report);
    output["valid"] = output["validation"]["valid"].clone();
    if output["valid"] != true {
        output["stage"] = "validate".into();
        return Ok(output);
    }
    // A successful preflight renders the final artifact.
    // Reuse it instead of decoding and rendering a second time.
    let Source::Project(project) = source else {
        unreachable!()
    };
    let args = r.0.as_object_mut().expect("checked request");
    args.remove("frames");
    args.remove("size");
    if let Some(value) = columns {
        args.insert("columns".into(), value);
    }
    for (from, to) in [("export_frames", "frames"), ("export_size", "size")] {
        if let Some(value) = args.remove(from) {
            args.insert(to.into(), value);
        }
    }
    let key = match format {
        "avd" | "vector" => "xml",
        "web" | "zip" => "zip_base64",
        "svg-frames" | "png-frames" => "frames",
        _ => "svg",
    };
    let mut preflight = json!({"ok":true,"version":1,"format":format});
    match r.export(project, !include(key)) {
        Ok(mut artifact) => {
            if include(key) {
                output[key] = artifact[key].take();
            }
            if want_project {
                output["project"] = r.0["project"].take();
            }
            output["compatible"] = true.into();
        }
        Err(e) if e.exit == 3 => {
            output["stage"] = "preflight".into();
            output["compatible"] = false.into();
            preflight["diagnostic"] = json!(e);
        }
        Err(e) => return Err(stage_error(e, "preflight")),
    }
    preflight["compatible"] = output["compatible"].clone();
    output["preflight"] = preflight;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    const TWO_TRACKS: &str = include_str!("../../docs/two-tracks.json");
    const RETIME: &str = include_str!("../../docs/retime.json");
    const TRACE: &str = include_str!("../../docs/trace.json");

    fn project(source: &str) -> Value {
        serde_json::from_str(source).expect("fixture is valid JSON")
    }

    fn pipeline(request: Value) -> Value {
        crate::execute(request).expect("pipeline request")
    }

    #[test]
    fn defaults_to_svg_without_exposing_the_project() {
        let result = pipeline(json!({
            "command": "pipeline",
            "project": project(TWO_TRACKS),
        }));
        assert_eq!(result["valid"].as_bool(), Some(true));
        assert_eq!(result["compatible"].as_bool(), Some(true));
        assert!(result.get("svg").is_some());
        assert!(result.get("validation").is_some());
        assert!(result.get("preflight").is_some());
        assert!(result.get("project").is_none());
        assert!(result.get("changes").is_none());
    }

    #[test]
    fn returns_project_only_when_requested() {
        let result = pipeline(json!({
            "command": "pipeline",
            "project": project(TWO_TRACKS),
            "fields": ["project", "svg"],
        }));
        assert!(result.get("project").is_some());
        assert!(result.get("svg").is_some());
        assert!(result.get("validation").is_none());
        assert!(result.get("preflight").is_none());
    }

    #[test]
    fn retime_fixture_runs() {
        let retime: Value = serde_json::from_str(RETIME).expect("fixture is valid JSON");
        let result =
            pipeline(json!({"command":"pipeline","project":project(TWO_TRACKS),"ops":retime}));
        assert!(result["changes"].is_object());
        assert_eq!(result["valid"].as_bool(), Some(true));
        assert_eq!(result["compatible"].as_bool(), Some(true));
        assert!(result.get("svg").is_some());
    }

    #[test]
    fn strict_trace_is_incompatible_with_svg() {
        let result = pipeline(json!({
            "command": "pipeline",
            "project": project(TRACE),
            "format": "svg",
            "strict_fidelity": true,
        }));
        assert_eq!(result["valid"].as_bool(), Some(true));
        assert_eq!(result["compatible"].as_bool(), Some(false));
        assert_eq!(result["stage"].as_str(), Some("preflight"));
        assert_eq!(result["preflight"]["diagnostic"]["code"], "FIDELITY_LOSS");
        assert!(result.get("preflight").is_some());
        assert!(result.get("validation").is_some());
        assert!(result.get("project").is_none());
        assert!(result.get("svg").is_none());
        assert!(result.get("changes").is_none());
    }
}
