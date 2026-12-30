use glyphtween::execute;
use serde_json::{Value, json};
use std::{fs, process::Command};

const SQUARE: &str = "<svg viewBox='0 0 24 24'><path d='M2 2H8V8H2Z'/></svg>";

fn project(channels: Value) -> Value {
    json!({
        "version":2, "duration_ms":1000, "delay_ms":750,
        "tracks":[{"id":"mark", "channels":channels, "keyframes":[
            {"at":0, "svg":SQUARE}, {"at":1, "svg":SQUARE}
        ]}]
    })
}

fn blink() -> Value {
    let mut p = project(json!({"opacity":[
        {"at":0, "value":1}, {"at":0.21, "value":0},
        {"at":0.22, "value":0}, {"at":1, "value":1}
    ]}));
    let track = &mut p["tracks"][0];
    track["start_ms"] = 100.into();
    track["duration_ms"] = 500.into();
    track["reverse"] = true.into();
    p
}

#[test]
fn catches_reversed_local_hold_between_uniform_samples() {
    let mut req = json!({"command":"validate","project":blink(),"frames":5});
    let uniform = execute(req.clone()).unwrap();
    assert_eq!(uniform["valid"], true);
    assert!(uniform.get("sampling").is_none());
    req["key_aware"] = true.into();
    let result = execute(req.clone()).unwrap();
    assert_eq!(result["valid"], false);
    assert_eq!(result["unexpected_empty_frames"], 5);
    assert_eq!(result["sampling"]["base_frames"], 5);
    assert_eq!(
        result["sampling"]["added_frames"].as_u64().unwrap() + 5,
        result["frames"]
    );
    let findings = result["findings"].as_array().unwrap();
    for (i, kind) in ["key", "after", "midpoint", "before", "key"]
        .into_iter()
        .enumerate()
    {
        let f = &findings[i];
        assert_eq!(f["context"]["kind"], kind);
        assert_eq!(f["context"]["track"], "mark");
        assert_eq!(f["context"]["property"], "opacity");
        assert_eq!(f["code"], "UNEXPECTED_EMPTY");
        assert!(f["hint"].is_string());
    }
    assert_eq!(findings[0]["context"]["key"], 3);
    assert_eq!(findings[0]["at_ms"], 490.);
    assert_eq!(findings[4]["context"]["key"], 2);
    assert_eq!(findings[4]["at_ms"], 495.);
    req["command"] = "score".into();
    let score = execute(req).unwrap();
    for field in ["frames", "sampling", "findings", "total_findings", "valid"] {
        assert_eq!(score[field], result[field]);
    }
    assert!(score["score"].as_u64().unwrap() < 100);
}

#[test]
fn collapse_inside_a_short_geometry_interval_is_repairable() {
    let p: Value = serde_json::from_str(include_str!("../docs/twist.json")).unwrap();
    let mut req = json!({"command":"score","frames":2,"size":64,"project":p});
    let track = &mut req["project"]["tracks"][0];
    track["start_ms"] = 23.into();
    track["duration_ms"] = 2.into();
    // Independent timing must not displace the geometry midpoint.
    track["channels"] = json!({"opacity":[
        {"at":0, "value":1}, {"at":0.3, "value":0.9}, {"at":1, "value":1}
    ]});
    assert_eq!(execute(req.clone()).unwrap()["valid"], true);
    req["key_aware"] = true.into();
    let result = execute(req.clone()).unwrap();
    let issue = &result["findings"][0];
    assert_eq!(issue["context"]["property"], "keyframes");
    assert_eq!(issue["context"]["kind"], "midpoint");
    assert!((issue["at_ms"].as_f64().unwrap() - 24.).abs() < 1e-10);
    req["retries"] = 4.into();
    let repair = execute(req).unwrap();
    assert_eq!(repair["valid"], true);
    assert_eq!(repair["original_score"], result["score"]);
    assert_eq!(repair["sampling"], result["sampling"]);
    assert_eq!(repair["repaired"], true);
}

#[test]
fn overshoot_is_checked_at_its_turning_point() {
    let p = project(json!({"translate_x":[
        {"at":0,"value":0,"easing":"overshoot"},{"at":1,"value":15}
    ]}));
    let result = execute(json!({"command":"validate","frames":2,"project":p,
        "key_aware":true,"fields":["findings","total_findings"]}))
    .unwrap();
    assert_eq!(result["valid"], false);
    assert!(
        result["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["context"]["kind"] == "extremum"
                && issue["context"]["property"] == "translate_x"
                && issue["code"] == "CLIPPED")
    );
    assert!(result.get("warnings").is_none());
}

#[test]
fn shared_samples_keep_key_context_and_hidden_subtrees_add_no_probes() {
    let mut p = project(json!({"opacity":[
        {"at":0, "value":0}, {"at":0.25, "value":1}, {"at":0.5, "value":0},
        {"at":0.75, "value":1}, {"at":1,"value":0}
    ]}));
    let check = |project: &Value| {
        execute(json!({"command":"validate","project":project,
        "key_aware":true,"frames":3,"allow_empty_ends":true}))
        .unwrap()
    };
    let result = check(&p);
    assert_eq!(result["unexpected_empty_frames"], 1);
    assert_eq!(result["findings"][0]["context"]["key"], 3);
    assert_eq!(result["findings"][0]["context"]["property"], "opacity");
    let mut hidden = blink()["tracks"][0].take();
    hidden["id"] = "hidden".into();
    hidden["hidden"] = true.into();
    let mut child = hidden.clone();
    child["id"] = "child".into();
    child["hidden"] = false.into();
    child["parent"] = "hidden".into();
    p["tracks"].as_array_mut().unwrap().extend([child, hidden]);
    assert_eq!(check(&p), result);
}

#[test]
fn rejects_non_timeline_sources_and_excessive_work() {
    let v1 = json!({"version":1,"duration_ms":1000,"from":SQUARE,"to":SQUARE});
    for command in ["score", "validate"] {
        for req in [
            json!({"command":command,"key_aware":true,"svg":SQUARE}),
            json!({"command":command,"key_aware":true,"project":v1}),
        ] {
            assert_eq!(execute(req).unwrap_err().code, "INVALID_REQUEST");
        }
    }
    let keys: Vec<_> = (0..256)
        .map(|i| json!({"at":f64::from(i)/255.,"value":1}))
        .collect();
    let p = project(json!({"opacity":keys}));
    let mut req =
        json!({"command":"validate", "project":p, "size":16, "frames":120, "key_aware":true});
    assert_eq!(execute(req.clone()).unwrap_err().code, "ANALYSIS_LIMIT");
    req["frames"] = 2.into();
    let result = execute(req.clone()).unwrap();
    assert_eq!(result["frames"], 512);
    assert!(result["sampling"]["skipped_neighbors"].as_u64().unwrap() > 0);
    req["size"] = 1024.into();
    assert_eq!(execute(req).unwrap_err().code, "ANALYSIS_LIMIT");
    let score = json!({"command":"score", "project":p, "size":512, "frames":2, "key_aware":true,"retries":1});
    assert_eq!(execute(score).unwrap_err().code, "RETRY_LIMIT");
}

#[test]
fn cli_validation_is_strict_and_score_summary_includes_sampling() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("blink.json"), blink().to_string()).unwrap();
    let run = |cmd, extra| {
        let output = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
            .current_dir(dir.path())
            .args([
                cmd,
                "blink.json",
                "--key-aware",
                "--frames",
                "3",
                "--json",
                extra,
            ])
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(if cmd == "validate" { 3 } else { 0 }),
            "{output:?}"
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let check = run("validate", "--strict");
    assert_eq!(check["ok"], false);
    let score = run("score", "--summary");
    assert_eq!(check["sampling"], score["sampling"]);
    assert_eq!(score["total_findings"], 5);
    assert!(score.get("findings").is_none());
}
