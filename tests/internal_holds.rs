use glyphtween::{Error, execute};
use serde_json::{Value, json};

const TRI: &str = "<svg viewBox='0 0 24 24'><path d='M2 4 L12 8 L20 4 Z'/></svg>";
const DIA: &str = "<svg viewBox='0 0 24 24'><path d='M12 2 L20 12 L4 12 Z'/></svg>";
const TARGET: &str = "<svg viewBox='0 0 24 24'><path d='M6 6 L18 6 L18 18 Z'/></svg>";
const A_SQ: &str =
    "<svg viewBox='0 0 24 24'><path d='M2 2 L14 2 L14 14 L2 14 Z' fill='#ff0000'/></svg>";
const B_SQ: &str =
    "<svg viewBox='0 0 24 24'><path d='M8 8 L20 8 L20 20 L8 20 Z' fill='#0000ff'/></svg>";

fn run(p: &Value, ops: Value) -> Result<Value, Error> {
    execute(json!({"command":"timeline","project":p,"ops":ops,"fields":["changes","project"]}))
}
fn apply(p: &Value, ops: Value) -> Value {
    let r = run(p, ops).unwrap();
    assert!(r.get("changes").is_some());
    r["project"].clone()
}
fn frame(p: &Value, at: f64) -> String {
    execute(json!({"command":"frame","project":p,"at":at})).unwrap()["svg"]
        .as_str()
        .unwrap()
        .to_owned()
}
fn bounds(p: &Value, track: &str, at: f64) -> Vec<f64> {
    let r = execute(json!({"command":"measure","project":p,"track":track,"at":at})).unwrap();
    let b = r.get("bounds").unwrap_or(&r);
    b.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}
fn assert_bounds(p: &Value, track: &str, at: f64, want: [f64; 4]) {
    let got = bounds(p, track, at);
    assert_eq!(got.len(), 4);
    for (g, w) in got.into_iter().zip(want) {
        assert!((g - w).abs() < 1e-6, "{g} vs {w}");
    }
}
fn near(v: &Value, want: f64) {
    let got = v.as_f64().unwrap();
    assert!((got - want).abs() < 1e-6, "{got} vs {want}");
}

fn morph_project() -> Value {
    json!({"version":2,"duration_ms":900,"tracks":[
        {"id":"a","keyframes":[{"at":0.0,"svg":DIA},{"at":0.3,"svg":TRI},
            {"at":0.7,"svg":TRI,"easing":"ease-in"},{"at":1.0,"svg":DIA}]},
        {"id":"b","hidden":true,"keyframes":[{"at":0.0,"svg":TARGET},{"at":1.0,"svg":TARGET}]}
    ]})
}
fn bool_project(a_keys: Value) -> Value {
    json!({"version":2,"duration_ms":900,"tracks":[
        {"id":"a","channels":{"fill_opacity":[{"at":0,"value":0.5},{"at":1,"value":1}]},"keyframes":a_keys},
        {"id":"b","keyframes":[{"at":0,"svg":B_SQ},{"at":1,"svg":B_SQ}]}
    ]})
}

#[test]
fn arrival_only_suggestion_fills_start_and_replays() {
    let p = morph_project();
    let out=execute(json!({"command":"timeline","project":p,"suggest":true,"ops":[{"op":"morph_tracks","track":"a","to":"b","end":0.55}]})).unwrap();
    assert_eq!(out["adjusted"], json!([1]));
    assert_eq!(out["ops"][0]["at"], 0.3);
    let q = apply(&p, out["ops"].clone());
    assert_bounds(&q, "a", 0.55, [6., 6., 18., 18.]);
}

#[test]
fn omitted_interval_uses_available_internal_hold() {
    let p = morph_project();
    let q = apply(&p, json!([{"op":"morph_tracks","track":"a","to":"b"}]));
    assert_bounds(&q, "a", 0.5, [6., 6., 18., 18.]);
    assert_eq!(frame(&q, 0.8), frame(&p, 0.8));
}

#[test]
fn internal_morph_interpolates_fill_and_restores_pose_alpha() {
    let mut p = morph_project();
    for k in p["tracks"][1]["keyframes"].as_array_mut().unwrap() {
        k["svg"] = TARGET
            .replace("<path ", "<path fill='#ff8000' fill-opacity='0.5' ")
            .into();
        k["pose"] = json!({"fill_opacity":0.5});
    }
    let q = apply(&p, json!([{"op":"morph_tracks","track":"a","to":"b"}]));
    let center = frame(&q, 0.5);
    assert!(
        center.contains("#ff8000") && center.contains(r#"fill-opacity="0.25""#),
        "{center}"
    );
    assert!(frame(&q, 0.4).contains("#804000"));
    assert!(frame(&q, 0.85).contains("#000000"));
    p["tracks"][0]["channels"] =
        json!({"fill":[{"at":0,"value":"#ffffff"},{"at":1,"value":"#333333"}]});
    assert!(run(&p, json!([{"op":"morph_tracks","track":"a","to":"b"}])).is_err());
}

#[test]
fn morph_auto_returns_to_held_shape() {
    let p = morph_project();
    let op = json!({"op":"morph_tracks","track":"a","to":"b","at":0.35,"end":0.52});
    let newp = apply(&p, json!([op]));
    assert_eq!(frame(&newp, 0.2), frame(&p, 0.2));
    assert_eq!(frame(&newp, 0.8), frame(&p, 0.8));
    assert_bounds(&newp, "a", 0.52, [6.0, 6.0, 18.0, 18.0]);
    assert_bounds(&newp, "a", 0.7, [2.0, 4.0, 20.0, 8.0]);
    assert!(
        newp["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["id"].as_str() != Some("b"))
    );
}

#[test]
fn morph_return_at_is_honored() {
    let p = morph_project();
    let op =
        json!({"op":"morph_tracks","track":"a","to":"b","at":0.35,"end":0.52,"return_at":0.61});
    let newp = apply(&p, json!([op]));
    assert_bounds(&newp, "a", 0.52, [6.0, 6.0, 18.0, 18.0]);
    assert_bounds(&newp, "a", 0.61, [2.0, 4.0, 20.0, 8.0]);
    assert!(
        newp["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["id"].as_str() != Some("b"))
    );
}

#[test]
fn morph_rejects_invalid_times() {
    let p = morph_project();
    let bad = json!([
        {"op":"morph_tracks","track":"a","to":"b","at":0.2,"end":0.52},
        {"op":"morph_tracks","track":"a","to":"b","at":0.35,"end":0.8},
        {"op":"morph_tracks","track":"a","to":"b","at":0.35,"end":0.52,"return_at":0.8},
        {"op":"morph_tracks","track":"a","to":"b","at":"x","end":0.52},
        {"op":"morph_tracks","track":"a","to":"b","at":0.35,"end":"0.52"},
        {"op":"morph_tracks","track":"a","to":"b","at":0.35,"end":0.52,"return_at":"0.61"},
        {"op":"morph_tracks","track":"a","to":"b","at":0.52,"end":0.35},
        {"op":"morph_tracks","track":"a","to":"b","at":0.35,"end":0.52,"return_at":0.5}
    ]);
    for op in bad.as_array().unwrap() {
        let e = run(&p, json!([op])).unwrap_err();
        assert_eq!(e.command, Some(1));
    }
}
#[test]
fn boolean_union_keeps_source_style_and_channels() {
    let p = bool_project(json!([
        {"at":0,"svg":A_SQ,"pose":{"fill":"#ff0000","opacity":0.5}},
        {"at":1,"svg":A_SQ,"pose":{"fill":"#00ff00","opacity":1.0}}
    ]));
    let newp = apply(
        &p,
        json!([{"op":"boolean_tracks","tracks":["a","b"],"operation":"union"}]),
    );
    let a = newp["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"].as_str() == Some("a"))
        .unwrap();
    let ch = a["channels"]["fill_opacity"].as_array().unwrap();
    assert_eq!(ch.len(), 2);
    near(&ch[0]["at"], 0.0);
    near(&ch[0]["value"], 0.5);
    near(&ch[1]["at"], 1.0);
    near(&ch[1]["value"], 1.0);
    let kf = a["keyframes"].as_array().unwrap();
    assert_eq!(kf[0]["pose"]["fill"], json!("#ff0000"));
    near(&kf[0]["pose"]["opacity"], 0.5);
    assert_eq!(kf[1]["pose"]["fill"], json!("#00ff00"));
    near(&kf[1]["pose"]["opacity"], 1.0);
    assert_bounds(&newp, "a", 0.5, [2.0, 2.0, 20.0, 20.0]);
}
#[test]
fn boolean_keeps_independent_source_opacity_timing() {
    let mut p = bool_project(json!([{"at":0,"svg":A_SQ},{"at":1,"svg":A_SQ}]));
    let clock = json!([{"at":0,"value":1},{"at":0.4,"value":0.25},{"at":1,"value":1}]);
    p["tracks"][0]["channels"]["opacity"] = clock.clone();
    let q = apply(
        &p,
        json!([{"op":"boolean_tracks","tracks":["a","b"],"operation":"subtract"}]),
    );
    assert_eq!(q["tracks"][0]["channels"]["opacity"], clock);
    assert!(frame(&q, 0.4).contains(r#"<g opacity="0.25">"#));
}

#[test]
fn boolean_rejects_animated_geometry() {
    let p =
        bool_project(json!([{"at":0,"svg":A_SQ},{"at":1,"svg":B_SQ.replace("#0000ff","#ff0000")}]));
    let e = run(
        &p,
        json!([{"op":"boolean_tracks","tracks":["a","b"],"operation":"union"}]),
    )
    .unwrap_err();
    assert_eq!(e.command, Some(1));
}
