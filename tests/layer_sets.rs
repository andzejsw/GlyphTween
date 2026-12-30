use glyphtween::execute;
use serde_json::{Value, json};

const COMPOUND: &str = r#"<svg viewBox="0 0 24 24"><path d="M2 2H8V8H2Z M14 14H20V20H14Z"/></svg>"#;
const TRIPLE_COMPOUND: &str =
    r#"<svg viewBox="0 0 24 24"><path d="M2 2H8V8H2Z M14 14H20V20H14Z M16 2H22V8H16Z"/></svg>"#;
const SQUARE_A: &str = r#"<svg viewBox="0 0 24 24"><path d="M2 2H10V10H2Z"/></svg>"#;
const SQUARE_B: &str = r#"<svg viewBox="0 0 24 24"><path d="M0 2H12V6H0Z"/></svg>"#;
const PLACEHOLDER: &str = r#"<svg viewBox="0 0 24 24"><path d="M0 0" fill="none"/></svg>"#;

fn track<'a>(project: &'a Value, id: &str) -> &'a Value {
    project["tracks"]
        .as_array()
        .and_then(|tracks| tracks.iter().find(|t| t["id"].as_str() == Some(id)))
        .unwrap_or_else(|| panic!("missing track {id}"))
}

fn result_field<'a>(value: &'a Value, key: &str) -> &'a Value {
    value
        .get(key)
        .or_else(|| value.get("result").and_then(|result| result.get(key)))
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn with_mark(svg: &str) -> Value {
    json!({
        "version": 2,
        "duration_ms": 1000,
        "tracks": [{
            "id": "mark",
            "keyframes": [
                {"at": 0.0, "svg": svg},
                {"at": 1.0, "svg": svg}
            ]
        }]
    })
}

fn run_timeline(project: Value, ops: Value) -> Value {
    execute(json!({
        "command": "timeline",
        "project": project,
        "ops": ops
    }))
    .expect("timeline should succeed")
}

fn timeline_fails(project: Value, ops: Value) -> bool {
    execute(json!({
        "command": "timeline",
        "project": project,
        "ops": ops
    }))
    .is_err()
}

fn bounds(value: &Value) -> [f64; 4] {
    let array = result_field(value, "bounds")
        .as_array()
        .expect("bounds array");
    assert_eq!(array.len(), 4);
    std::array::from_fn(|index| array[index].as_f64().expect("bound"))
}

#[test]
fn separate_track_splits_contours_and_preserves_opacity_timing() {
    let project = json!({
        "version": 2,
        "duration_ms": 1000,
        "tracks": [{
            "id": "mark",
            "channels": {
                "opacity": [
                    {"at": 0.0, "value": 0.25},
                    {"at": 1.0, "value": 0.75}
                ]
            },
            "keyframes": [
                {
                    "at": 0.0,
                    "svg": COMPOUND
                },
                {
                    "at": 1.0,
                    "svg": COMPOUND
                }
            ]
        }]
    });

    let output = run_timeline(
        project,
        json!([{
            "op": "separate_track",
            "track": "mark",
            "new_ids": ["right"]
        }]),
    );

    let output_project = output["project"].clone();
    let tracks = output_project["tracks"].as_array().expect("tracks");
    assert_eq!(tracks.len(), 2);

    for t in tracks {
        assert_eq!(
            t["channels"]["opacity"],
            json!([{"at":0.0,"value":0.25},{"at":1.0,"value":0.75}])
        );
    }

    let points = execute(json!({
        "command": "points",
        "project": output_project,
        "track": "right",
        "index": 1
    }))
    .expect("points should succeed");

    assert_eq!(result_field(&points, "subpaths").as_u64(), Some(1));
}

#[test]
fn separate_track_rejects_invalid_new_ids() {
    assert!(timeline_fails(
        with_mark(COMPOUND),
        json!([{
            "op": "separate_track",
            "track": "mark",
            "new_ids": ["mark"]
        }])
    ));

    assert!(timeline_fails(
        with_mark(TRIPLE_COMPOUND),
        json!([{
            "op": "separate_track",
            "track": "mark",
            "new_ids": ["right", "right"]
        }])
    ));

    assert!(timeline_fails(
        with_mark(COMPOUND),
        json!([{
            "op": "separate_track",
            "track": "mark",
            "new_ids": []
        }])
    ));

    assert!(timeline_fails(
        with_mark(TRIPLE_COMPOUND),
        json!([{
            "op": "separate_track",
            "track": "mark",
            "new_ids": ["right"]
        }])
    ));
}

#[test]
fn boolean_tracks_union_keeps_target_and_resolves_parent_transform() {
    let project = json!({
        "version": 2,
        "duration_ms": 1000,
        "tracks": [
            {
                "id": "g",
                "keyframes": [
                    {
                        "at": 0.0,
                        "svg": PLACEHOLDER,
                        "pose": {"translate": [5.0, 0.0]}
                    },
                    {
                        "at": 1.0,
                        "svg": PLACEHOLDER,
                        "pose": {"translate": [5.0, 0.0]}
                    }
                ]
            },
            {
                "id": "a",
                "keyframes": [
                    {"at": 0.0, "svg": SQUARE_A},
                    {"at": 1.0, "svg": SQUARE_A}
                ]
            },
            {
                "id": "b",
                "parent": "g",
                "keyframes": [
                    {"at": 0.0, "svg": SQUARE_B},
                    {"at": 1.0, "svg": SQUARE_B}
                ]
            }
        ]
    });

    let original_b = track(&project, "b").clone();

    let output = run_timeline(
        project,
        json!([{
            "op": "boolean_tracks",
            "tracks": ["a", "b"],
            "operation": "union",
            "cross_group": true,
            "keep_target": true
        }]),
    );

    let output_project = output["project"].clone();
    assert_eq!(track(&output_project, "b"), &original_b);

    let measured = execute(json!({
        "command": "measure",
        "project": output_project,
        "track": "a",
        "at": 0.5
    }))
    .expect("measure should succeed");

    assert_eq!(bounds(&measured), [2.0, 2.0, 17.0, 10.0]);
}
#[test]
fn expand_container_groups_and_preview_reparenting() {
    let layer =
        |id: &str, svg: &str| json!({"id":id,"keyframes":[{"at":0,"svg":svg},{"at":1,"svg":svg}]});
    let mut left = layer("a", SQUARE_A);
    left["parent"] = "g".into();
    let mut right = layer("b", SQUARE_B);
    right["parent"] = "h".into();
    let p = json!({"version":2,"duration_ms":1000,"tracks":[layer("g",PLACEHOLDER),layer("h",PLACEHOLDER),left,right]});
    let req = json!({"command":"timeline","project":p,"suggest":true,"ops":[{"op":"morph_sets","tracks":["g"],"targets":["h"]}]});
    let proposal = execute(req).unwrap();
    assert_eq!(proposal["adjusted"], json!([1]));
    let q = run_timeline(p.clone(), proposal["ops"].clone());
    assert_eq!(track(&q["project"], "a")["parent"], "g");
    assert!(timeline_fails(
        p,
        json!([{"op":"morph_sets","tracks":["g","a"],"targets":["h"],"cross_group":true}])
    ));
}
