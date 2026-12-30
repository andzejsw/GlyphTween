use glyphtween::execute;
use serde_json::{Value, json};

const A: &str = "<svg viewBox='0 0 24 24'><path d='M2 4 L12 8 L20 4 Z'/></svg>";
const B: &str = "<svg viewBox='0 0 24 24'><path d='M4 10 L12 14 L20 10 Z'/></svg>";
const X: &str = "<svg viewBox='0 0 24 24'><path d='M6 12 L12 16 L20 12 Z'/></svg>";
const Y: &str = "<svg viewBox='0 0 24 24'><path d='M8 14 L12 18 L20 14 Z'/></svg>";

fn shape(id: &str, svg: &str) -> Value {
    json!({"id": id, "keyframes": [{"at": 0, "svg": svg}, {"at": 1, "svg": svg}]})
}

fn child(id: &str, parent: &str, svg: &str) -> Value {
    json!({"id": id, "parent": parent, "keyframes": [{"at": 0, "svg": svg}, {"at": 1, "svg": svg}]})
}

fn group(id: &str, tx: f64, ty: f64, opacity: f64) -> Value {
    json!({"id": id, "keyframes": [
        {"at": 0, "svg": A, "pose": {"translate": [tx, ty], "opacity": opacity}},
        {"at": 1, "svg": A, "pose": {"translate": [tx, ty], "opacity": opacity}}
    ]})
}

fn project(tracks: Vec<Value>) -> Value {
    json!({"version": 2, "duration_ms": 900, "tracks": tracks})
}

fn timeline(p: &Value, ops: Value) -> Value {
    let out = execute(
        json!({"command": "timeline", "project": p, "ops": ops, "fields": ["changes", "project"]}),
    )
    .unwrap();
    assert!(out.get("changes").is_some());
    out
}

fn bounds(p: &Value, track: &str, at: f64) -> [f64; 4] {
    let v = execute(json!({"command": "measure", "project": p, "track": track, "at": at})).unwrap();
    let a = v["bounds"].as_array().expect("bounds");
    [
        a[0].as_f64().unwrap(),
        a[1].as_f64().unwrap(),
        a[2].as_f64().unwrap(),
        a[3].as_f64().unwrap(),
    ]
}

fn close(a: [f64; 4], b: [f64; 4]) {
    for (x, y) in a.iter().zip(b.iter()) {
        assert!((*x - *y).abs() < 1e-6, "{a:?} != {b:?}");
    }
}

#[test]
fn morph_tracks_cross_group_and_keep_target() {
    let p = project(vec![
        group("g", 10.0, 20.0, 1.0),
        child("b", "g", B),
        shape("a", A),
    ]);
    let b1 = bounds(&p, "b", 1.0);
    let b_mid = bounds(&p, "b", 0.5);
    close(b1, [14.0, 30.0, 30.0, 34.0]);
    let q = timeline(&p, json!([{"op": "morph_tracks", "track": "a", "to": "b", "cross_group": true, "keep_target": true}]))["project"].clone();
    close(bounds(&q, "a", 1.0), b1);
    close(bounds(&q, "b", 1.0), b1);
    close(bounds(&q, "b", 0.5), b_mid);
    let err = execute(json!({"command": "timeline", "project": p, "ops": [{"op": "morph_tracks", "track": "a", "to": "b", "keep_target": true}], "fields": ["changes", "project"]})).unwrap_err();
    assert_eq!(err.command, Some(1));
}

#[test]
fn morph_tracks_rejects_translucent_cross_group() {
    let p = project(vec![
        group("g1", 0.0, 0.0, 0.5),
        child("a", "g1", A),
        group("g2", 0.0, 0.0, 0.5),
        child("b", "g2", B),
    ]);
    let err = execute(json!({"command": "timeline", "project": p, "ops": [{"op": "morph_tracks", "track": "a", "to": "b", "cross_group": true, "keep_target": true}], "fields": ["changes", "project"]})).unwrap_err();
    assert_eq!(err.command, Some(1));
}

#[test]
fn cross_group_refuses_unshared_clipping_hidden_or_moving_parents() {
    for (name, value) in [
        ("clip_svg", json!(A)),
        ("hidden", json!(true)),
        ("mask", json!(true)),
        (
            "channels",
            json!({"translate_x":[{"at":0,"value":0},{"at":1,"value":4}]}),
        ),
    ] {
        let mut g = group("g", 2., 0., 1.);
        g[name] = value;
        let p = project(vec![g, child("b", "g", B), shape("a", A)]);
        let err = execute(json!({"command":"timeline","project":p,"ops":[{"op":"morph_tracks","track":"a","to":"b","cross_group":true}]})).unwrap_err();
        assert_eq!(err.command, Some(1), "{name}: {err:?}");
    }
}

#[test]
fn morph_sets_maps_pairs_and_removes_targets() {
    let p = project(vec![
        shape("a", A),
        shape("b", B),
        shape("x", X),
        shape("y", Y),
    ]);
    let (a0, b0, x1, y1) = (
        bounds(&p, "a", 0.0),
        bounds(&p, "b", 0.0),
        bounds(&p, "x", 1.0),
        bounds(&p, "y", 1.0),
    );
    let q = timeline(
        &p,
        json!([{"op": "morph_sets", "tracks": ["a", "b"], "targets": ["x", "y"]}]),
    )["project"]
        .clone();
    close(bounds(&q, "a", 0.0), a0);
    close(bounds(&q, "a", 1.0), x1);
    close(bounds(&q, "b", 0.0), b0);
    close(bounds(&q, "b", 1.0), y1);
    assert!(
        q["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["id"].as_str() != Some("x") && t["id"].as_str() != Some("y"))
    );
    let err = execute(json!({"command": "timeline", "project": p, "ops": [{"op": "morph_sets", "tracks": ["a", "b"], "targets": ["x", "a"]}], "fields": ["changes", "project"]})).unwrap_err();
    assert_eq!(err.command, Some(1));
}

#[test]
fn unequal_sets_default_to_a_compound_path() {
    let target = "<svg viewBox='0 0 24 24'><path d='M6 12L12 16L20 12Z M8 18L12 22L20 18Z'/></svg>";
    let p = project(vec![shape("a", A), shape("b", B), shape("x", target)]);
    let q = timeline(
        &p,
        json!([{"op":"morph_sets","tracks":["a","b"],"targets":["x"]}]),
    )["project"]
        .clone();
    assert_eq!(q["tracks"].as_array().unwrap().len(), 1);
    close(bounds(&q, "a", 0.0), [2., 4., 20., 8.]);
    close(bounds(&q, "a", 1.0), [6., 12., 20., 16.]);
    for (at, expected) in [(0, [4., 10., 20., 14.]), (1, [8., 18., 20., 22.])] {
        let out = execute(json!({"command":"measure","project":q,"track":"a","subpath":2,"at":at}))
            .unwrap();
        assert_eq!(out["bounds"], json!(expected));
    }
}

#[test]
fn morph_tracks_combines_multiple_paths() {
    let p = project(vec![
        shape("a", A),
        shape("b", B),
        shape("x", X),
        shape("y", Y),
    ]);
    let q = timeline(&p, json!([{"op": "morph_sets", "tracks":["a","b"],"targets":["x","y"], "combine": true, "keep_target": false}]))["project"].clone();
    let tracks = q["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["id"].as_str(), Some("a"));
    let pts =
        execute(json!({"command": "points", "project": q, "track": "a", "index": 1})).unwrap();
    assert_eq!(pts["subpaths"], 2);
}
