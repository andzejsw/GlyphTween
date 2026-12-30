use glyphtween::execute;
use serde_json::{Value, json};

const CLOSED: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path d="M0 0 L5 0 L10 0 L10 10 L0 10 Z"/></svg>"#;

fn run(command: &str, mut input: Value) -> Value {
    input["command"] = json!(command);
    execute(input).expect("command should succeed")
}

fn edit(svg: &str, ops: Value) -> Value {
    run("edit", json!({ "svg": svg, "ops": ops }))
}

#[test]
fn fit_replaces_first_contour_with_open_cubic() {
    let out = edit(
        CLOSED,
        json!([{
            "op": "fit",
            "points": [[0.0, 0.0], [5.0, 0.0], [10.0, 0.0]],
            "tolerance": 0.1
        }]),
    );
    let svg = out["svg"].as_str().expect("edit output svg");
    let points = run("points", json!({ "svg": svg }));
    assert_eq!(points["segments"].as_u64(), Some(1));
    assert_eq!(points["closed"].as_bool(), Some(false));
    let anchors = points["anchors"].as_array().expect("anchors array");
    assert_eq!(anchors.len(), 2);
}

#[test]
fn simplify_reduces_collinear_segments_and_keeps_closed_corners() {
    let before = run("points", json!({ "svg": CLOSED }));
    let out = edit(CLOSED, json!([{ "op": "simplify", "tolerance": 0.01 }]));
    let svg = out["svg"].as_str().expect("edit output svg");
    let after = run("points", json!({ "svg": svg }));

    let before_segments = before["segments"].as_u64().expect("segments");
    let after_segments = after["segments"].as_u64().expect("segments");
    assert!(after_segments < before_segments);
    assert_eq!(after["closed"].as_bool(), Some(true));
    let anchors = after["anchors"].as_array().expect("anchors array");
    assert!(
        anchors.len() >= 4,
        "closed contour corners must be preserved"
    );
}

#[test]
fn edit_rejects_bad_tolerance_and_invalid_points() {
    for tolerance in [json!(-0.1), json!("0.1"), json!(null)] {
        let fit = execute(json!({
            "command": "edit",
            "svg": CLOSED,
            "ops": [{"op": "fit", "points": [[0, 0], [1, 1]], "tolerance": &tolerance}]
        }));
        assert!(fit.is_err(), "fit accepted bad tolerance {tolerance}");

        let simplify = execute(json!({
            "command": "edit",
            "svg": CLOSED,
            "ops": [{"op": "simplify", "tolerance": &tolerance}]
        }));
        assert!(
            simplify.is_err(),
            "simplify accepted bad tolerance {tolerance}"
        );
    }

    for points in [
        json!([]),
        json!([[0, 0]]),
        json!([[0, 0], [1]]),
        json!([["x", 0], [1, 1]]),
    ] {
        let res = execute(json!({
            "command": "edit",
            "svg": CLOSED,
            "ops": [{"op": "fit", "points": &points, "tolerance": 0.1}]
        }));
        assert!(res.is_err(), "fit accepted invalid points {points}");
    }
}

#[test]
fn timeline_edit_paths_simplifies_project_keyframes() {
    let output = run(
        "timeline",
        json!({
            "ops": [{
                "op": "edit_paths",
                "track": "p",
                "ops": [{"op": "simplify", "tolerance": 0.01}]
            }],
            "project": {
                "version": 2,
                "duration_ms": 300,
                "tracks": [{
                    "id": "p",
                    "keyframes": [
                        {"at": 0, "svg": CLOSED},
                        {"at": 1, "svg": CLOSED}
                    ]
                }]
            }
        }),
    );
    let project = output["project"].clone();
    let points = run(
        "points",
        json!({ "project": project, "track": "p", "index": 2 }),
    );
    let before = run("points", json!({ "svg": CLOSED }));

    let before_segments = before["segments"].as_u64().expect("segments");
    let after_segments = points["segments"].as_u64().expect("segments");
    assert!(after_segments < before_segments);
    assert_eq!(points["closed"].as_bool(), Some(true));
    let anchors = points["anchors"].as_array().expect("anchors array");
    assert!(anchors.len() >= 4, "simplified keyframe must keep corners");
}
