use glyphtween::{command_schema, execute, schema, spec};
use serde_json::{Value, json};
use std::process::Command;

fn project() -> Value {
    serde_json::from_str(include_str!("../docs/two-tracks.json")).unwrap()
}

fn run(req: Value) -> Value {
    execute(req).unwrap()
}

#[test]
fn cli_spec_and_json_share_the_operation_reference() {
    let output = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .args(["spec", "timeline", "scale_time"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let reference = spec("scale_time").unwrap();
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        reference.trim()
    );
    assert_eq!(
        run(json!({"command":"spec","topic":"timeline,scale_time scale_time"}))["text"],
        reference
    );
    assert!(spec(&"x".repeat(513)).is_err());
    assert!(execute(json!({"command":"spec","topic":null})).is_err());
    let all = spec("all").unwrap();
    for cmd in run(json!({"command":"capabilities"}))["commands"]
        .as_array()
        .unwrap()
    {
        assert!(
            all.lines()
                .any(|line| line.split_whitespace().next() == cmd.as_str())
        );
    }
}

#[test]
fn launch_guidance_is_discoverable_and_the_batch_example_runs() {
    let guide = spec("").unwrap();
    for hint in ["mcp --compact", "spec batch", "spec windows"] {
        assert!(guide.contains(hint));
    }
    let reference = spec("batch windows").unwrap();
    let cli = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .args(["spec", "batch", "windows"])
        .output()
        .unwrap();
    assert!(cli.status.success());
    assert_eq!(
        String::from_utf8(cli.stdout).unwrap().trim(),
        reference.trim()
    );
    assert_eq!(
        run(json!({"command":"spec","topic":"batch windows"}))["text"],
        reference
    );
    assert!(reference.contains("['inherit', 'pipe', 'pipe']"));
    assert!(reference.contains("keep stdin piped"));
    assert!(spec("inspect").unwrap().contains("spec batch"));

    let example = reference
        .lines()
        .find(|line| line.starts_with("[{"))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("requests.json");
    std::fs::write(&file, example).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .arg("batch")
        .arg(file)
        .arg("--json")
        .output()
        .unwrap();
    assert!(output.status.success());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["results"][0]["paths"], 1);
}

#[test]
fn shared_definitions_preserve_focused_rules() {
    let mut full = schema();
    let mut timeline = full["$defs"]["timelineOps"].take();
    let geometry = full["$defs"]["geometryOps"].take();
    assert_eq!(
        timeline["items"]["properties"]["ops"]["$ref"],
        "#/$defs/geometryOps"
    );
    timeline["items"]["properties"]["ops"] = geometry.clone();
    for row in full["oneOf"].as_array_mut().unwrap() {
        let name = row["properties"]["command"]["const"]
            .as_str()
            .unwrap()
            .to_owned();
        if let Some(ops) = row["properties"].get_mut("ops") {
            *ops = match ops["$ref"].as_str().unwrap() {
                "#/$defs/geometryOps" => geometry.clone(),
                "#/$defs/timelineOps" => timeline.clone(),
                _ => panic!("unresolved ops"),
            };
        }
        assert_eq!(*row, command_schema(&name).unwrap()["oneOf"][0]);
    }
}

#[test]
fn summaries_keep_status_and_reject_ambiguous_requests() {
    let mut q = json!({"command":"morph","from":include_str!("../examples/play.svg"),"to":include_str!("../examples/pause.svg")});
    let full = run(q.clone());
    q["summary"] = true.into();
    let short = run(q.clone());
    for key in ["ok", "valid", "repairs", "warnings"] {
        assert_eq!(short[key], full[key]);
    }
    assert!(short.get("svg").is_none());
    q["fields"] = json!(["svg"]);
    assert_eq!(execute(q).unwrap_err().code, "INVALID_REQUEST");
    for q in [
        json!({"command":"preview","project":project(),"summary":true}),
        json!({"command":"capabilities","summary":null}),
    ] {
        assert!(execute(q).is_err());
    }
}

#[test]
fn pipeline_matches_separate_checks_and_artifacts() {
    let ops: Value = serde_json::from_str(include_str!("../docs/retime.json")).unwrap();
    let mut source = project();
    let blocked = run(
        json!({"command":"pipeline","project":source,"ops":ops,"format":"avd","fields":["xml"]}),
    );
    assert_eq!(
        blocked["preflight"]["diagnostic"]["code"],
        "UNSUPPORTED_ANDROID"
    );
    assert_eq!(blocked["compatible"], false);
    assert!(blocked.get("xml").is_none());
    source["loop"] = false.into();
    let edited = run(
        json!({"command":"timeline","project":source,"ops":ops,"fields":["project","changes"]}),
    );
    let project_after = &edited["project"];
    let validated = run(
        json!({"command":"validate","project":project_after,"frames":17,"size":96,"key_aware":true}),
    );
    for (format, key) in [
        ("svg", "svg"),
        ("avd", "xml"),
        ("vector", "xml"),
        ("zip", "zip_base64"),
        ("web", "zip_base64"),
        ("svg-frames", "frames"),
        ("png-frames", "frames"),
        ("sheet", "svg"),
    ] {
        let mut q = json!({"command":"pipeline","project":source,"ops":ops,"frames":17,"size":96,"key_aware":true,"format":format});
        let mut out = json!({"command":"preflight","project":project_after,"format":format});
        if format == "vector" {
            q["at"] = json!(0.5);
            out["at"] = json!(0.5);
        }
        if matches!(format, "svg-frames" | "png-frames" | "sheet") {
            q["export_frames"] = 3.into();
            out["frames"] = 3.into();
        }
        if format == "png-frames" {
            q["export_size"] = 64.into();
            out["size"] = 64.into();
        }
        if format == "sheet" {
            q["columns"] = 2.into();
            out["columns"] = 2.into();
        }
        if matches!(format, "web" | "zip") {
            q["fps"] = 6.into();
            out["fps"] = 6.into();
        }
        let report = run(q);
        assert_eq!(report["changes"], edited["changes"]);
        assert_eq!(report["validation"], validated);
        assert_eq!(report["preflight"], run(out.clone()));
        assert_eq!(report["compatible"], true, "{report}");
        out["command"] = "export".into();
        assert!(report.get(key).is_some());
        assert_eq!(report[key], run(out)[key]);
    }
}

#[test]
fn blocked_pipeline_keeps_diagnostics_even_with_fields() {
    let mut input = project();
    input["tracks"][0]["keyframes"][0]["svg"] = json!(
        "<svg viewBox='0 0 24 24'><path d='M-50 11 L12 6 L19 11' fill='none' stroke='#4f46e5' stroke-width='3' stroke-linecap='round' stroke-linejoin='round'/></svg>"
    );
    let failed = run(json!({"command":"pipeline","project":input,"fields":["project","svg"]}));
    assert_eq!(failed["valid"], false);
    assert_eq!(failed["stage"], "validate");
    assert!(failed["validation"]["clipped_frames"].as_u64().unwrap() > 0);
    for field in ["project", "svg", "preflight"] {
        assert!(failed.get(field).is_none());
    }
    for invalid in [
        json!({"format":"vector"}),
        json!({"format":"unknown"}),
        json!({"at":0.2}),
        json!({"ops":null}),
        json!({"format":"svg","export_frames":5}),
        json!({"format":"png-frames","export_frames":5,"fps":5}),
        json!({"format":"web","columns":4}),
    ] {
        let mut r = invalid;
        r["command"] = "pipeline".into();
        r["project"] = project();
        assert!(execute(r).is_err());
    }
}

#[test]
fn selected_operations_preserve_their_constraints() {
    let full = command_schema("timeline").unwrap();
    let focused = glyphtween::operation_schema("timeline", &["set_key", "scale_time"]).unwrap();
    let item = &focused["oneOf"][0]["properties"]["ops"]["items"];
    let all = &full["oneOf"][0]["properties"]["ops"]["items"];
    assert_eq!(item["oneOf"].as_array().unwrap().len(), 2);
    for variant in item["oneOf"].as_array().unwrap() {
        assert!(all["oneOf"].as_array().unwrap().contains(variant));
    }
    assert!(item["properties"].get("ops").is_none());
    assert_eq!(item["properties"]["factor"]["exclusiveMinimum"], 0);
    let api = run(json!({"command":"spec","topic":"timeline set_key scale_time","schema":true}));
    assert_eq!(api["schema"], focused);
    let output = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .args([
            "schema",
            "--command",
            "timeline",
            "--op",
            "set_key",
            "--op",
            "scale_time",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        focused
    );
    assert!(glyphtween::operation_schema("morph", &["scale_time"]).is_err());
    assert!(glyphtween::operation_schema("timeline", &["typo"]).is_err());
    let geometry = glyphtween::operation_schema("edit", &["move"]).unwrap();
    assert_eq!(
        geometry["oneOf"][0]["properties"]["ops"]["items"]["properties"]["path"]["minimum"],
        1
    );
}

#[test]
fn create_and_export_share_targets_without_ambiguous_payload_keys() {
    let a = include_str!("../examples/play.svg");
    let b = include_str!("../examples/pause.svg");
    for command in ["animate", "morph"] {
        let mut req = json!({"command":command,"from":a,"to":b,"format":"avd","duration_ms":225});
        let single = run(req.clone());
        assert!(
            single["xml"]
                .as_str()
                .unwrap()
                .contains("android:duration=\"225\"")
        );
        assert!(!single.as_object().unwrap().contains_key("project"));
        assert!(single.get("svg").is_none());
        let formats = json!([
            "svg",
            "avd",
            "vector",
            "sheet",
            "svg-frames",
            "png-frames",
            "zip",
            "web"
        ]);
        req.as_object_mut().unwrap().remove("format");
        req["formats"] = formats.clone();
        req["fields"] = json!(["outputs", "project"]);
        let multi = run(req);
        assert_eq!(multi["outputs"]["avd"], single["xml"]);
        let project = &multi["project"];
        assert!(project.is_object());
        let mut q = json!({"command":"export","project":project,"formats":formats});
        assert_eq!(run(q.clone())["outputs"], multi["outputs"]);
        for (format, key) in [
            ("svg", "svg"),
            ("avd", "xml"),
            ("vector", "xml"),
            ("sheet", "svg"),
            ("svg-frames", "frames"),
            ("png-frames", "frames"),
            ("zip", "zip_base64"),
            ("web", "zip_base64"),
        ] {
            let direct = run(json!({"command":"export","project":project,"format":format}));
            assert!(!direct[key].is_null());
            assert_eq!(multi["outputs"][format], direct[key], "{command} {format}");
        }
        q["summary"] = true.into();
        assert_eq!(run(q), json!({"ok":true,"version":1,"formats":formats}));
    }
}

#[test]
fn invalid_formats_and_strict_fidelity_cannot_be_hidden_by_summary() {
    for mut args in [
        json!({"formats":[]}),
        json!({"formats":[null]}),
        json!({"format":false}),
        json!({"formats":["avd","avd"]}),
        json!({"formats":["unknown"]}),
        json!({"formats":["svg"],"format":"avd"}),
        json!({"formats":["sheet"],"frames":2}),
    ] {
        args["command"] = "export".into();
        args["project"] = project();
        args["summary"] = true.into();
        assert_eq!(execute(args).unwrap_err().code, "INVALID_REQUEST");
    }
    let mut q = json!({"command":"morph","from":include_str!("../examples/play.svg"),
        "to":include_str!("../examples/pause.svg"),"strict_fidelity":true,"summary":true,
        "easing":"bounce","formats":["avd"]});
    let ok = run(q.clone());
    assert_eq!(ok["valid"], true);
    assert!(ok.get("outputs").is_none());
    q["formats"] = json!(["avd", "svg"]);
    assert_eq!(execute(q).unwrap_err().code, "FIDELITY_LOSS");
}

#[test]
fn short_references_cover_export_targets() {
    for name in run(json!({"command":"capabilities"}))["formats"]
        .as_array()
        .unwrap()
    {
        let text = spec(name.as_str().unwrap()).unwrap();
        assert!(text.contains("glyphtween morph"));
        assert!(text.len() < 230);
        assert_eq!(run(json!({"command":"spec","topic":name}))["text"], text);
    }
    assert!(spec("avd").unwrap().contains("-o icon.xml"));
    assert!(spec("formats assets").unwrap().contains("store_asset"));
}
