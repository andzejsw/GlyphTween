use glyphtween::execute;
use serde_json::{Value, json};

const L: &str = "<svg viewBox='0 0 24 24'><path d='M2 4 L12 8 L20 4 Z'/></svg>";

fn project() -> Value {
    json!({"version": 2, "duration_ms": 900, "tracks": [{"id": "a", "keyframes": [{"at": 0, "svg": L}, {"at": 1, "svg": L}]}]})
}

fn edit() -> Value {
    json!({"op": "edit_paths", "track": "a", "index": 1, "ops": [{"op": "insert", "segment": 1, "at": 0.3}]})
}

fn has_true(v: &Value, key: &str) -> bool {
    v["ops"][0][key] == true
}

fn bounds(value: &Value) -> [f64; 4] {
    let arr = value
        .get("bounds")
        .unwrap_or(value)
        .as_array()
        .expect("bounds");
    assert_eq!(arr.len(), 4);
    [
        arr[0].as_f64().expect("n"),
        arr[1].as_f64().expect("n"),
        arr[2].as_f64().expect("n"),
        arr[3].as_f64().expect("n"),
    ]
}

fn replay(ops: Value) -> Value {
    execute(json!({"command": "timeline", "project": project(), "ops": ops, "fields": ["project", "changes"]}))
        .expect("replay")
}

#[test]
fn suggest_repairs_and_replays() {
    let original = project();
    let out = execute(json!({
        "command": "timeline", "project": original.clone(), "ops": [edit()], "suggest": true
    }))
    .expect("suggest repair");
    assert_eq!(out["dry_run"], json!(true));
    assert_eq!(out["adjusted"], json!([1]));
    assert!(has_true(&out, "repair"));
    assert!(out.get("project").is_none());
    assert_eq!(original, project());
    let replay = replay(out["ops"].clone());
    assert_eq!(replay["changes"], out["changes"]);
}

#[test]
fn explicit_repair_false_fails() {
    let mut op = edit();
    op["repair"] = json!(false);
    let result = execute(json!({
        "command": "timeline", "project": project(), "ops": [op], "suggest": true
    }));
    assert!(result.is_err());
}

#[test]
fn valid_recipe_is_unchanged() {
    let ops = json!([{"op": "set_visibility", "track": "a", "visible": false}]);
    let out = execute(
        json!({"command": "timeline", "project": project(), "ops": ops.clone(), "suggest": true}),
    )
    .expect("suggest valid");
    assert_eq!(out["dry_run"], json!(true));
    assert_eq!(out["ops"], ops);
    assert_eq!(out["adjusted"], json!([]));
    assert!(out.get("project").is_none());
}

#[test]
fn import_fits_and_measures() {
    let source = "<svg viewBox='0 0 12 6'><path id='tri' d='M0 0 L12 6'/></svg>";
    let out = execute(json!({
        "command": "timeline", "project": project(),
        "ops": [{"op": "import_tracks", "source": source, "prefix": "new"}], "suggest": true
    }))
    .expect("suggest import");
    assert_eq!(out["dry_run"], json!(true));
    assert!(has_true(&out, "fit"));
    assert!(out.get("project").is_none());
    let replay = replay(out["ops"].clone());
    assert_eq!(replay["changes"], out["changes"]);
    let project = replay["project"].clone();
    let track = project["tracks"]
        .as_array()
        .expect("tracks")
        .iter()
        .find(|t| t["id"] != "a")
        .expect("imported");
    let id = track["id"].as_str().expect("id").to_owned();
    let measured =
        execute(json!({"command": "measure", "project": project, "track": id, "at": 0.5}))
            .expect("measure imported");
    assert_eq!(bounds(&measured), [0.0, 6.0, 24.0, 18.0]);
}

#[test]
fn fit_preserves_nested_transforms_and_nonzero_origins() {
    let mut p = project();
    for k in p["tracks"][0]["keyframes"].as_array_mut().unwrap() {
        k["svg"] = L.replace("0 0 24 24", "10 5 48 48").into();
    }
    let xml = include_str!("../examples/needle.xml");
    let svg = "<svg viewBox='5 4 12 6'><g transform='translate(5 4)'><path id='seg' d='M0 0L12 6'/></g></svg>";
    for (source, id, expected) in [
        (xml, "north", [28.803848, 15.143594, 42., 32.]),
        (svg, "seg", [10., 17., 58., 41.]),
    ] {
        let out = execute(json!({"command":"timeline","project":p,
            "ops":[{"op":"import_tracks","source":source,"fit":true,"prefix":"in"}]}))
        .unwrap();
        let q = &out["project"];
        let name = q["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|t| t["id"].as_str().filter(|n| n.ends_with(id)))
            .unwrap();
        let measured =
            execute(json!({"command":"measure","project":q,"track":name,"at":0.5})).unwrap();
        for (x, y) in bounds(&measured).into_iter().zip(expected) {
            assert!((x - y).abs() < 0.0001, "{id} {measured}");
        }
    }
}

#[test]
fn proposal_adds_only_needed_flags_for_multiple_edits() {
    let ops = json!([
        edit(),
        {"op":"import_tracks","source":L,"prefix":"same"},
        {"op":"import_tracks","source":L.replace("24 24","32 32"),"prefix":"large"}
    ]);
    let out = execute(json!({"command":"timeline","project":project(),"ops":ops,"suggest":true}))
        .unwrap();
    assert_eq!(out["adjusted"], json!([1, 3]));
    assert_eq!(out["ops"][0]["repair"], true);
    assert_eq!(out["ops"][1], ops[1]);
    assert_eq!(out["ops"][2]["fit"], true);
    assert_eq!(out["changes"], replay(out["ops"].clone())["changes"]);
}

#[test]
fn unknown_operation_still_fails() {
    let ops = json!([
        {"op": "set_visibility", "track": "a", "visible": false},
        {"op": "not_a_real_op"}
    ]);
    let err =
        execute(json!({"command": "timeline", "project": project(), "ops": ops, "suggest": true}))
            .expect_err("unknown op");
    assert_eq!(err.command, Some(2));
}
