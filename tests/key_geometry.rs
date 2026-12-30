use glyphtween::execute;
use serde_json::{Value, json};

const CUBIC: &str = "M2 12 C5 6 8 6 12 12 C16 18 20 18 22 12";
const THREE: &str = "M2 12 C4 8 6 8 8 12 C10 16 13 16 15 12 C17 8 19 8 22 12";
const HORIZONTAL: &str = "M2 4 L10 4";

fn svg(d: &str) -> String {
    format!(r#"<svg viewBox="0 0 24 24"><path d="{d}"/></svg>"#)
}
fn call(req: Value) -> Value {
    execute(req).expect("command failed")
}
fn bad(req: Value) {
    assert!(execute(req).is_err(), "expected error");
}
fn close(got: f64, want: f64) {
    assert!((got - want).abs() <= 1e-6, "{got} != {want}");
}

fn xy(value: &Value) -> (f64, f64) {
    let (x, y) = (&value["xy"][0], &value["xy"][1]);
    (x.as_f64().expect("x"), y.as_f64().expect("y"))
}

fn project() -> Value {
    let s = svg(CUBIC);
    json!({"version": 2, "duration_ms": 1000, "tracks": [{
        "id": "a",
        "keyframes": [
            {"at": 0.0, "svg": s},
            {"at": 0.5, "svg": s, "easing": "linear"},
            {"at": 1.0, "svg": s}
        ]
    }]})
}

fn timeline_req(project: Value, ops: Vec<Value>) -> Value {
    json!({"command": "timeline", "project": project, "fields": ["changes", "project"], "ops": ops})
}
fn timeline(project: Value, ops: Vec<Value>) -> Value {
    call(timeline_req(project, ops))
}

fn measure_req(project: Value, at: f64) -> Value {
    json!({"command": "measure", "project": project, "track": "a", "at": at,
           "distance": 2.0, "nearest": [8.0, 20.0]})
}

fn measure_fixture() -> Value {
    let seg = svg(HORIZONTAL);
    json!({"version": 2, "duration_ms": 1000, "tracks": [
        {"id": "p", "keyframes": [{"at": 0.0, "svg":seg, "pose":{"translate":[0,0],"scale":[1,1]}}, {"at": 1.0, "svg":seg, "pose":{"translate":[8,4],"scale":[1,3]}}]},
        {"id": "a", "parent": "p", "reverse": true, "keyframes": [
            {"at": 0.0, "svg": seg, "pose":{"translate":[0,0]}},
            {"at": 1.0, "svg": seg, "pose":{"translate":[0,4]}}
        ]}
    ]})
}

#[test]
fn edit_paths_only_changes_targeted_key() {
    let out = timeline(
        project(),
        vec![json!({
            "op": "edit_paths", "track": "a", "index": 2,
            "ops": [{"op": "move", "point": 2, "to": [13, 6]}]
        })],
    );
    assert_eq!(
        out["changes"]["updated"][0],
        json!({"track": "a", "keys": [2]})
    );
    let keys = &out["project"]["tracks"][0]["keyframes"];
    assert_eq!(keys[0]["svg"], keys[2]["svg"]);
    assert_ne!(keys[1]["svg"], keys[0]["svg"]);
    assert!(keys[1]["svg"].as_str().expect("svg").contains("13"));
    for (key, want) in keys.as_array().expect("keys").iter().zip([0.0, 0.5, 1.0]) {
        close(key["at"].as_f64().expect("at"), want);
    }
    assert_eq!(keys[1]["easing"].as_str().unwrap_or("linear"), "linear");
}

#[test]
fn insert_segment_requires_repair_and_valid_types() {
    let insert_op = |repair: Option<Value>| {
        let mut edit = json!({
            "op": "edit_paths", "track": "a", "index": 2,
            "ops": [{"op": "insert", "segment": 1, "at": 0.5}]
        });
        if let Some(repair) = repair {
            edit["repair"] = repair;
        }
        edit
    };
    bad(timeline_req(project(), vec![insert_op(None)]));
    let fixed = timeline(project(), vec![insert_op(Some(json!(true)))])["project"].clone();
    for at in [0.0, 0.25, 0.5, 0.75, 1.0] {
        call(measure_req(fixed.clone(), at));
    }
    let mut bad_index = insert_op(Some(json!(true)));
    bad_index["index"] = json!(4);
    bad(timeline_req(project(), vec![bad_index]));
    let wrong_type = insert_op(Some(json!("true")));
    bad(timeline_req(project(), vec![wrong_type]));
}

#[test]
fn set_key_repairs_segment_count_but_rejects_closed_mismatch() {
    let new_svg = svg(THREE);
    let fixed = timeline(
        project(),
        vec![json!({
            "op": "set_key", "track": "a", "index": 2,
            "svg": new_svg, "repair": true
        })],
    )["project"]
        .clone();
    for at in [0.0, 0.25, 0.5, 0.75, 1.0] {
        call(measure_req(fixed.clone(), at));
    }
    let closed = svg(&format!("{THREE} Z"));
    bad(timeline_req(
        project(),
        vec![json!({
            "op": "set_key", "track": "a", "index": 2,
            "svg": closed, "repair": true
        })],
    ));
}

#[test]
fn repaired_subdivisions_preserve_motion_outside_the_edited_interval() {
    let mut p = project();
    p["tracks"][0]["keyframes"][0]["svg"] = json!(svg("M2 3 C2 4 3 4 5 5 C6 15 18 2 22 7"));
    p["tracks"][0]["keyframes"][1]["easing"] = json!("ease-out");
    let fixed = timeline(
        p.clone(),
        vec![json!({"op":"set_key","track":"a","index":3,"svg":svg(THREE),"repair":true})],
    );
    let new = &fixed["project"];
    assert_eq!(new["tracks"][0]["keyframes"][1]["easing"], "ease-out");
    for i in 0..=10 {
        let at = f64::from(i) / 20.;
        let before = call(measure_req(p.clone(), at));
        let after = call(measure_req(new.clone(), at));
        assert_eq!(after["segments"], 3);
        close(
            before["length"].as_f64().unwrap(),
            after["length"].as_f64().unwrap(),
        );
        let (x, y) = xy(&before["point"]);
        let (u, v) = xy(&after["point"]);
        close(x, u);
        close(y, v);
    }
}

#[test]
fn inserted_anchor_uses_same_parameter_on_all_curves() {
    let fixed = timeline(
        project(),
        vec![
            json!({"op":"edit_paths","track":"a","index":2,"repair":true,
        "ops":[{"op":"insert","segment":2,"at":0.31}]}),
        ],
    );
    let keys = &fixed["project"]["tracks"][0]["keyframes"];
    assert_eq!(keys[0]["svg"], keys[1]["svg"]);
    assert_eq!(keys[1]["svg"], keys[2]["svg"]);
}

#[test]
fn new_geometry_key_can_be_repaired_without_changing_other_times() {
    let fixed = timeline(
        project(),
        vec![json!({"op":"add_key","track":"a","repair":true,
        "key":{"at":0.7,"svg":svg(THREE)}})],
    );
    let keys = &fixed["project"]["tracks"][0]["keyframes"];
    for (i, t) in [0., 0.5, 0.7, 1.].into_iter().enumerate() {
        close(keys[i]["at"].as_f64().unwrap(), t);
        assert!(keys[i].get("repair").is_none());
    }
    bad(timeline_req(
        project(),
        vec![json!({"op":"set_key","track":"a","index":2,"repair":true})],
    ));
}

#[test]
fn measure_resolves_channel_overrides_and_uses_project_time() {
    let mut p = measure_fixture();
    let t = &mut p["tracks"][1];
    t["reverse"] = json!(false);
    t["start_ms"] = json!(500);
    t["duration_ms"] = json!(250);
    t["hidden"] = json!(true);
    t["channels"] = json!({
        "translate_y":[{"at":0,"value":0},{"at":1,"value":2}],
        "pivot":[{"at":0,"value":[2,4]},{"at":1,"value":[2,4]}],
        "rotation":[{"at":0,"value":0},{"at":1,"value":90}]
    });
    let first = call(json!({"command":"measure","project":p,"track":"a"}));
    assert_eq!(first["bounds"], json!([2., 4., 10., 4.]));
    // At 75% the rotated child has finished, while its parent is still moving.
    let last = call(measure_req(p, 0.75));
    assert_eq!(last["bounds"], json!([8., 18., 8., 38.]));
    close(last["length"].as_f64().unwrap(), 20.);
}

#[test]
fn measure_applies_inherited_transforms_and_reverse_clock() {
    let p = measure_fixture();
    let m = call(measure_req(p.clone(), 0.25));
    let bounds = m["bounds"].as_array().expect("bounds");
    assert_eq!(bounds.len(), 4);
    for (got, want) in bounds.iter().zip([4.0, 11.5, 12.0, 11.5]) {
        close(got.as_f64().expect("number"), want);
    }
    close(m["length"].as_f64().expect("length"), 8.0);
    let (px, py) = xy(&m["point"]);
    close(px, 6.0);
    close(py, 11.5);
    let (nx, ny) = xy(&m["nearest"]);
    close(nx, 8.0);
    close(ny, 11.5);
    let base = json!({"command": "measure", "project": p, "track": "a",
                      "at": 0.25, "distance": 2.0, "nearest": [8.0, 20.0]});
    let mut missing = base.clone();
    missing["track"] = json!("missing");
    bad(missing);
    let mut mixed = base.clone();
    mixed["svg"] = json!(svg(HORIZONTAL));
    bad(mixed);
    let mut late = base;
    late["at"] = json!(1.5);
    bad(late);
}
