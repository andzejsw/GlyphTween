use glyphtween::execute;
use serde_json::{Value, json};

const SVG: &str = r##"<svg viewBox="0 0 24 24"><path d="M2 2 L22 2 L22 22 Z" fill="none" stroke="#000" stroke-width="2"/></svg>"##;
const POLY: &str = r##"<svg viewBox="0 0 24 24"><path d="M2,6 L12,2 L22,6" fill="none" stroke="#000" stroke-width="4"/></svg>"##;
const P0: &str = r##"<svg viewBox="0 0 24 24"><path d="M2 2 L22 2 L22 22 Z" fill="#000"/></svg>"##;
const P1: &str = r##"<svg viewBox="0 0 24 24"><path d="M4 2 L20 2 L20 20 Z" fill="#000"/></svg>"##;
const PB: &str = r##"<svg viewBox="0 0 24 24"><path d="M6 4 L18 4 L18 18 Z" fill="#000"/></svg>"##;
const SRC: &str = r##"<svg viewBox="0 0 24 24"><g id="grp"><path id="p1" d="M2 2 L10 2 L10 10 Z" fill="#000"/><path id="p2" d="M12 12 L20 12 L20 20 Z" fill="#000"/></g></svg>"##;

fn project() -> Value {
    with_tracks(json!([{"id":"a","keyframes":[{"at":0,"svg":SVG},{"at":1,"svg":SVG}]}]))
}

fn with_tracks(tracks: Value) -> Value {
    json!({"version":2,"duration_ms":1000,"tracks":tracks})
}

fn timeline(p: &Value, ops: Value) -> Value {
    let out = execute(json!({"command":"timeline","project":p,"ops":ops})).unwrap();
    for k in ["project", "edits", "tracks"] {
        assert!(out.get(k).is_some(), "{k}");
    }
    out
}

fn timeline_err(p: &Value, ops: Value) -> Option<usize> {
    execute(json!({"command":"timeline","project":p,"ops":ops}))
        .unwrap_err()
        .command
}

fn track<'a>(p: &'a Value, id: &str) -> &'a Value {
    p["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"].as_str() == Some(id))
        .unwrap()
}

fn key_at(t: &Value, at: f64) -> &Value {
    t["keyframes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| (k["at"].as_f64().unwrap() - at).abs() < 1e-9)
        .unwrap()
}

fn filled_no_stroke(svg: &str) -> bool {
    let s = svg.to_ascii_lowercase();
    s.contains("fill=")
        && !s.contains("fill=\"none\"")
        && !s.contains("stroke=\"#")
        && (!s.contains("stroke=\"") || s.contains("stroke=\"none\""))
}

fn nonempty(v: &Value) -> bool {
    v.as_array().is_some_and(|a| !a.is_empty()) || v.as_object().is_some_and(|o| !o.is_empty())
}

#[test]
fn import_tracks_preserves_and_remaps() {
    let p = project();
    let op = json!({"op":"import_tracks","source":SRC,"prefix":"add","parent":"a"});
    let out = timeline(&p, json!([op.clone(), op]));
    let a = track(&out["project"], "a");
    assert_eq!(a["keyframes"].as_array().unwrap().len(), 2);
    assert!(
        a["keyframes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|k| k["svg"].as_str() == Some(SVG))
    );
    let tracks = out["project"]["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 7);
    let mut ids: Vec<_> = tracks.iter().map(|t| t["id"].as_str().unwrap()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n);
    assert_eq!(ids.iter().filter(|id| id.starts_with("add/")).count(), 6);
    assert_eq!(ids.iter().filter(|id| id.contains("-2")).count(), 3);
    let imported: Vec<_> = tracks
        .iter()
        .filter(|t| t["id"].as_str() != Some("a"))
        .collect();
    let groups: Vec<_> = tracks
        .iter()
        .filter(|t| t["parent"].as_str() == Some("a"))
        .collect();
    assert_eq!(groups.len(), 2);
    for g in &groups {
        let gid = g["id"].as_str().unwrap();
        assert_eq!(
            imported
                .iter()
                .filter(|t| t["parent"].as_str() == Some(gid))
                .count(),
            2
        );
    }
}

#[test]
fn import_vector_preserves_timing_and_can_be_referenced_immediately() {
    let mut p = project();
    p["duration_ms"] = json!(2750);
    p["delay_ms"] = json!(110);
    p["loop"] = json!(true);
    let out = timeline(
        &p,
        json!([
            {"op":"import_tracks","source":include_str!("../examples/needle.xml"),"prefix":"dial"},
            {"op":"set_visibility","track":"dial/north","visible":false}
        ]),
    );
    let edited = &out["project"];
    for k in ["duration_ms", "delay_ms", "loop"] {
        assert_eq!(edited[k], p[k]);
    }
    let north = track(edited, "dial/north");
    assert_eq!(north["parent"], "dial/compass");
    assert_eq!(north["hidden"], true);
    assert!(north["duration_ms"].is_null());
}

#[test]
fn import_rejects_bad_input() {
    let p = project();
    let bad = [
        json!({"op":"import_tracks","source":SRC.replace("0 0 24 24","0 0 10 10"),"prefix":"add","parent":"a"}),
        json!({"op":"import_tracks","source":SRC,"prefix":"add","parent":"missing"}),
        json!({"op":"import_tracks","source":SRC,"prefix":" ","parent":"a"}),
        json!({"op":"import_tracks","source":"not svg","prefix":"add","parent":"a"}),
    ];
    for op in bad {
        assert_eq!(timeline_err(&p, json!([op])), Some(1));
    }
}

#[test]
fn outline_keeps_pose_and_rejects_animation() {
    let p = with_tracks(json!([{"id":"a","keyframes":[
        {"at":0,"svg":POLY,"pose":{"translate":[2.0,4.0],"opacity":0.25}},
        {"at":1,"svg":POLY,"pose":{"translate":[6.0,8.0],"opacity":0.5}}
    ]}]));
    let out = timeline(&p, json!([{"op":"outline_track","track":"a"}]));
    let a = track(&out["project"], "a");
    for (at, tr, op) in [
        (0.0, json!([2.0, 4.0]), 0.25),
        (1.0, json!([6.0, 8.0]), 0.5),
    ] {
        let k = key_at(a, at);
        assert_eq!(k["pose"]["translate"], tr);
        assert_eq!(k["pose"]["opacity"], json!(op));
        assert!(filled_no_stroke(k["svg"].as_str().unwrap()));
    }
    let outline = json!([{"op":"outline_track","track":"a"}]);
    let sw = with_tracks(json!([{"id":"a","keyframes":[
        {"at":0,"svg":POLY,"pose":{"stroke_width":4.0}},
        {"at":1,"svg":POLY,"pose":{"stroke_width":6.0}}
    ]}]));
    assert_eq!(timeline_err(&sw, outline.clone()), Some(1));
    let geom = with_tracks(json!([{"id":"a","keyframes":[
        {"at":0,"svg":POLY},
        {"at":1,"svg":POLY.replace("2,6 L12,2 L22,6","2,8 L12,4 L22,8")}
    ]}]));
    assert_eq!(timeline_err(&geom, outline), Some(1));
}

#[test]
fn morph_uses_hold_and_preserves_channel() {
    let p = with_tracks(json!([
        {"id":"a","channels":{"rotation":[{"at":0,"value":10},{"at":1,"value":30}]},"keyframes":[
            {"at":0,"svg":P1,"pose":{"opacity":0.25}},
            {"at":0.5,"svg":P0,"pose":{"opacity":0.75}},{"at":1,"svg":P0,"pose":{"opacity":0.75}}
        ]},
        {"id":"b","hidden":true,"keyframes":[{"at":0,"svg":PB},{"at":1,"svg":PB}]}
    ]));
    let before = execute(json!({"command":"frame","project":&p,"at":0.3})).unwrap()["svg"].clone();
    let out = timeline(
        &p,
        json!([{"op":"morph_tracks","track":"a","to":"b","at":0.6,"end":0.9}]),
    );
    let a = track(&out["project"], "a");
    assert_eq!(a["channels"], p["tracks"][0]["channels"]);
    let ats: Vec<f64> = a["keyframes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["at"].as_f64().unwrap())
        .collect();
    assert_eq!(ats.len(), 5, "{ats:?}");
    for (got, want) in ats.iter().zip([0.0, 0.5, 0.6, 0.9, 1.0]) {
        assert!((*got - want).abs() < 1e-9);
    }
    assert_eq!(key_at(a, 0.0)["svg"].as_str(), Some(P1));
    assert_eq!(key_at(a, 0.0)["pose"]["opacity"], json!(0.25));
    for t in [0.5, 0.6] {
        assert_eq!(key_at(a, t)["pose"]["opacity"], json!(0.75));
    }
    assert!(
        out["project"]["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["id"].as_str() != Some("b"))
    );
    let after =
        execute(json!({"command":"frame","project":&out["project"],"at":0.3})).unwrap()["svg"]
            .clone();
    assert_eq!(before, after);
    assert_eq!(
        timeline_err(
            &p,
            json!([{"op":"morph_tracks","track":"a","to":"b","at":0.3,"end":0.8}])
        ),
        Some(1)
    );
}

#[test]
fn dry_run_reports_only_changes() {
    let p = with_tracks(json!([
        {"id":"a","keyframes":[
            {"at":0,"svg":P1,"pose":{"opacity":0.5}},
            {"at":0.5,"svg":P0,"pose":{"opacity":0.5}},{"at":1,"svg":P0,"pose":{"opacity":0.5}}
        ]},
        {"id":"b","hidden":true,"keyframes":[{"at":0,"svg":PB},{"at":1,"svg":PB}]}
    ]));
    let out = execute(json!({
        "command":"timeline",
        "project":p,
        "dry_run":true,
        "ops":[
            {"op":"morph_tracks","track":"a","to":"b","at":0.6,"end":0.9},
            {"op":"import_tracks","source":SRC,"prefix":"add","parent":"a"},
            {"op":"set_visibility","track":"a","visible":false}
        ]
    }))
    .unwrap();
    assert_eq!(out["dry_run"], json!(true));
    assert!(out.get("project").is_none());
    let ch = out["changes"].as_object().unwrap();
    assert_eq!(ch.len(), 3);
    for k in ["added", "removed", "updated"] {
        assert!(ch.get(k).is_some_and(nonempty), "{k}");
    }
    let undone = execute(json!({
        "command":"timeline",
        "project":project(),
        "dry_run":true,
        "ops":[
            {"op":"set_visibility","track":"a","visible":false},
            {"op":"set_visibility","track":"a","visible":true}
        ]
    }))
    .unwrap();
    assert_eq!(undone["dry_run"], json!(true));
    assert!(undone.get("project").is_none());
    assert_eq!(undone["changes"], json!({}));
}
