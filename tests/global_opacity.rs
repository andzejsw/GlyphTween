use glyphtween::execute;
use resvg::{tiny_skia, usvg};
use serde_json::{Value, json};

const A: &str = "<svg viewBox='0 0 24 24'><path d='M2 2H14V22H2Z'/></svg>";
const B: &str = "<svg viewBox='0 0 24 24'><path d='M10 2H22V22H10Z'/></svg>";

fn project() -> Value {
    json!({
        "version": 2,
        "duration_ms": 900,
        "tracks": [
            {"id": "a", "keyframes": [{"at": 0, "svg": A}, {"at": 1, "svg": A}]},
            {"id": "b", "keyframes": [{"at": 0, "svg": B}, {"at": 1, "svg": B}]}
        ]
    })
}

fn exec(req: Value) -> Value {
    execute(req).unwrap()
}

fn frame_project(p: &Value, at: f64) -> String {
    exec(json!({"command": "frame", "project": p, "at": at}))["svg"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn alpha(svg: &str, x: u32, y: u32) -> u8 {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut pixmap = tiny_skia::Pixmap::new(24, 24).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    pixmap.pixel(x, y).unwrap().alpha()
}

#[test]
fn global_opacity_obeys_the_project_schema_and_strict_fidelity() {
    let mut p = project();
    p["opacity"] = Value::Null;
    assert!(execute(json!({"command":"describe","project":p})).is_err());
    p["opacity"] = json!([{"at":0,"value":0,"easing":"accelerate-decelerate"},{"at":1,"value":1}]);
    let req = json!({"command":"preflight","project":p,"format":"svg","strict_fidelity":true});
    let report = exec(req);
    assert_eq!(report["compatible"], false);
    assert_eq!(report["diagnostic"]["code"], "FIDELITY_LOSS");
    let normal = exec(json!({"command":"preflight","project":p,"fidelity":true}));
    assert_eq!(normal["fidelity"][0]["project"], true);
    assert_eq!(
        normal["fidelity"][0]["properties"]["opacity"][0],
        "COSINE_SPLINES"
    );
}

#[test]
fn validation_probes_project_keys_between_uniform_frames() {
    let mut p = project();
    p["opacity"] =
        json!([{"at":0,"value":1},{"at":0.37,"value":0},{"at":0.39,"value":0},{"at":1,"value":1}]);
    let mut req = json!({"command":"validate","project":p,"frames":3});
    assert_eq!(exec(req.clone())["valid"], true);
    req["key_aware"] = true.into();
    let result = exec(req);
    assert_eq!(result["valid"], false);
    let hint = &result["findings"][0]["context"];
    assert_eq!(hint["property"], "project.opacity");
    assert_eq!(hint["key"], 2);
    assert!(hint.get("track_index").is_none());
}

#[test]
fn global_opacity_timeline_frames_exports_and_validation() {
    let out = exec(json!({
        "command": "timeline",
        "project": project(),
        "ops": [{"op": "set_opacity", "keys": [{"at": 0, "value": 0.2}, {"at": 1, "value": 0.8}]}],
        "fields": ["changes", "project"]
    }));
    assert_eq!(out["changes"]["opacity"], json!([1, 2]));
    assert_eq!(
        out["project"]["opacity"],
        json!([{"at": 0, "value": 0.2}, {"at": 1, "value": 0.8}])
    );

    let p = out["project"].clone();
    let mid = frame_project(&p, 0.5);
    for (at, want) in [(0.0, 51), (0.5, 128), (1.0, 204)] {
        let got = alpha(&frame_project(&p, at), 12, 12) as i16;
        assert!((got - want).abs() <= 1, "at {at}: alpha {got}, want {want}");
    }
    let overlap = alpha(&mid, 12, 12) as i16;
    let single = alpha(&mid, 5, 12) as i16;
    assert!((overlap - single).abs() <= 1);
    assert!((overlap - 128).abs() <= 1);
    assert!((single - 128).abs() <= 1);

    let cleared = exec(json!({
        "command": "timeline",
        "project": &p,
        "ops": [{"op": "clear_opacity"}],
        "fields": ["project"]
    }));
    assert!(cleared["project"].get("opacity").is_none());

    let svg = exec(json!({"command": "export", "project": &p, "format": "svg"}))["svg"]
        .as_str()
        .unwrap()
        .to_owned();
    let from_svg = exec(json!({"command": "frame", "svg": &svg, "at": 0.5}))["svg"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(alpha(&from_svg, 12, 12), alpha(&mid, 12, 12));
    assert_eq!(alpha(&from_svg, 5, 12), alpha(&mid, 5, 12));

    let avd = exec(json!({"command": "export", "project": &p, "format": "avd"}));
    let xml = avd["xml"].as_str().unwrap();
    assert!(xml.contains("alpha"));
    assert!(xml.contains("900"));

    for op in [
        json!({"op": "set_opacity", "keys": [{"at": 0, "value": -0.01},{"at":1,"value":0.5}]}),
        json!({"op": "set_opacity", "keys": [{"at": 0, "value": 1.01},{"at":1,"value":0.5}]}),
        json!({"op": "set_opacity", "keys": [{"at": -0.01, "value": 0.5}]}),
        json!({"op": "set_opacity", "keys": [{"at": 1.01, "value": 0.5}]}),
        json!({"op": "set_opacity", "keys": [{"at": 0.8, "value": 0.5}, {"at": 0.2, "value": 0.6}]}),
    ] {
        let req = json!({
            "command": "timeline",
            "project": project(),
            "ops": [op],
            "fields": ["project"]
        });
        assert!(execute(req).is_err());
    }
}
