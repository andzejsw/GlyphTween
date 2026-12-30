use glyphtween::execute;
use serde_json::{Value, json};

const SVG: &str = r#"<svg viewBox='0 0 24 24'><path d='M2 4 C5 6 8 6 12 4'/></svg>"#;
const SVG2: &str = r#"<svg viewBox='0 0 24 24'><path d='M3 5 C6 7 9 7 13 5'/></svg>"#;
const NEW: &str = r#"<svg viewBox='0 0 24 24'><path d='M4 6 C7 8 10 8 14 6'/></svg>"#;

fn keys(p: &Value) -> &Value {
    &p["tracks"][0]["keyframes"]
}

fn fixture() -> Value {
    json!({"version":2,"duration_ms":900,"tracks":[{"id":"a","keyframes":[
        {"at":0,"svg":SVG},
        {"at":0.3,"svg":SVG2},
        {"at":0.7,"svg":SVG2,"pose":{"opacity":0.6}},
        {"at":1,"svg":SVG}
    ]}]})
}
fn points_project(p: &Value, index: u64) -> Value {
    execute(json!({"command":"points","project":p,"track":"a","index":index})).unwrap()
}
fn points_svg(svg: &str) -> Value {
    execute(json!({"command":"points","svg":svg})).unwrap()
}

fn rejected(req: Value) {
    assert!(execute(req).is_err());
}
fn timeline(p: Value, ops: Value) -> Value {
    json!({"command":"timeline","project":p,"ops":ops,"fields":["changes","project"]})
}

#[test]
fn points_local_and_sources() {
    let p = fixture();
    assert_eq!(points_project(&p, 1), points_svg(SVG));
    assert_eq!(points_project(&p, 2), points_svg(SVG2));
    assert_eq!(points_project(&p, 3), points_svg(SVG2));
    assert_eq!(points_svg(SVG)["anchors"][0]["xy"], json!([2., 4.]));
    rejected(json!({"command":"points","project":p,"svg":SVG,"track":"a","index":0}));
    rejected(json!({"command":"points","project":fixture(),"track":"a","index":99}));
}

#[test]
fn linked_edit_propagates_and_preserves_pose() {
    let out = execute(timeline(
        fixture(),
        json!([
            {"op":"edit_paths","track":"a","index":2,"linked":true,
             "ops":[{"op":"move","point":2,"to":[13,7]}]}
        ]),
    ))
    .unwrap();
    assert_eq!(out["changes"]["updated"][0]["keys"], json!([2, 3]));
    let p = &out["project"];
    assert_eq!(points_project(p, 2), points_project(p, 3));
    assert_ne!(points_project(p, 2), points_svg(SVG2));
    assert_eq!(keys(p)[2]["pose"]["opacity"], json!(0.6));
}

#[test]
fn edit_without_linked_changes_only_index() {
    let out = execute(timeline(
        fixture(),
        json!([
            {"op":"edit_paths","track":"a","index":2,
             "ops":[{"op":"move","point":2,"to":[13,7]}]}
        ]),
    ))
    .unwrap();
    assert_eq!(out["changes"]["updated"][0]["keys"], json!([2]));
    let p = &out["project"];
    assert_eq!(points_project(p, 3), points_svg(SVG2));
    assert_ne!(points_project(p, 2), points_svg(SVG2));
    assert_eq!(keys(p)[2]["pose"]["opacity"], json!(0.6));
}

#[test]
fn set_key_linked_copies_geometry_only() {
    let out = execute(timeline(
        fixture(),
        json!([{"op":"set_key","track":"a","index":3,
        "linked":true,"svg":NEW,"pose":{"opacity":0.5}}]),
    ))
    .unwrap();
    let p = &out["project"];
    let new_points = points_svg(NEW);
    assert_eq!(points_project(p, 2), new_points);
    assert_eq!(points_project(p, 3), new_points);
    assert!(keys(p)[1].get("pose").is_none());
    assert_eq!(keys(p)[2]["pose"]["opacity"], json!(0.5));
}

#[test]
fn rejects_linked_and_point_errors() {
    let bad = [
        timeline(
            fixture(),
            json!([{"op":"edit_paths","track":"a","index":2,"linked":"yes","ops":[{"op":"move","point":2,"to":[13,7]}]}]),
        ),
        timeline(
            fixture(),
            json!([{"op":"edit_paths","track":"a","linked":true,"ops":[{"op":"move","point":2,"to":[13,7]}]}]),
        ),
        timeline(
            fixture(),
            json!([{"op":"edit_paths","track":"a","index":99,"ops":[{"op":"move","point":2,"to":[13,7]}]}]),
        ),
        timeline(
            fixture(),
            json!([{"op":"edit_paths","track":"a","index":2,"ops":[{"op":"move","point":99,"to":[13,7]}]}]),
        ),
        timeline(
            fixture(),
            json!([{"op":"edit_paths","track":"a","index":2,"ops":[{"op":"move","point":2,"to":[13]}]}]),
        ),
        timeline(
            fixture(),
            json!([{"op":"set_key","track":"a","index":3,"linked":"yes","svg":NEW}]),
        ),
        timeline(
            fixture(),
            json!([{"op":"set_key","track":"a","index":3,"linked":true,"pose":{"opacity":0.5}}]),
        ),
        timeline(
            fixture(),
            json!([{"op":"set_key","track":"a","index":99,"linked":true,"svg":NEW}]),
        ),
    ];
    for req in bad {
        rejected(req);
    }
}
