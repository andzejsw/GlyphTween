use std::{fs, process::Command};

use resvg::{tiny_skia, usvg};
use serde_json::{Value, json};
use tempfile::TempDir;

const ORBIT: &str = include_str!("../docs/orbit.shapeshifter");

fn import(dir: &TempDir, source: &str, exit: i32) -> Value {
    fs::write(dir.path().join("input.shapeshifter"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args([
            "import",
            "input.shapeshifter",
            "-o",
            "project.json",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(exit), "{out:?}");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["version"], 1);
    assert_eq!(report["ok"], exit == 0);
    if exit != 0 {
        assert!(report["code"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(report["hint"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(!dir.path().join("project.json").exists());
    }
    report
}

fn frame(project: &Value, at: f64) -> tiny_skia::Pixmap {
    let request = json!({"command":"frame", "project":project, "at":at});
    let rendered = glyphtween::execute(request).unwrap();
    let svg = rendered["svg"].as_str().unwrap();
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(8., 8.),
        &mut image.as_mut(),
    );
    image
}

#[test]
fn cli_and_inline_api_import_the_same_version_two_project() {
    let dir = tempfile::tempdir().unwrap();
    let report = import(&dir, ORBIT, 0);
    let bytes = fs::read(dir.path().join("project.json")).unwrap();
    let project: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(project["version"], 2);
    assert_eq!(project["duration_ms"], 900);
    let tracks = project["tracks"].as_array().unwrap();
    assert_eq!(report["tracks"], tracks.len());
    assert!(report["warnings"].is_array());

    let source: Value = serde_json::from_str(ORBIT).unwrap();
    let response = glyphtween::execute(json!({"command":"import", "source":source})).unwrap();
    assert_eq!(response["project"], project);
    assert_eq!(response["warnings"], report["warnings"]);
}

#[test]
fn rotating_group_moves_the_star_while_its_path_color_and_alpha_change() {
    let source: Value = serde_json::from_str(ORBIT).unwrap();
    let response = glyphtween::execute(json!({"command":"import", "source":source})).unwrap();
    // At 8x, sample just outside the ring to isolate the moving shape.
    // The last sample lies beyond the initial dot's radius, testing pathData too.
    for (at, x, y, expected) in [
        (0.0, 96, 21, [47, 42, 137, 153]),
        (0.5, 172, 96, [34, 101, 176, 204]),
        (1.0, 96, 179, [6, 182, 212, 255]),
    ] {
        let image = frame(&response["project"], at);
        let pixel = image.pixel(x, y).unwrap();
        let actual = [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()];
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "at {at}, expected premultiplied RGBA {expected:?}, found {actual:?}"
        );
        let moon = image.pixel(72, 88).unwrap();
        assert_eq!(
            [moon.red(), moon.green(), moon.blue(), moon.alpha()],
            [55, 48, 163, 255]
        );
    }
}

#[test]
fn hidden_group_skips_descendants_and_reports_the_omission() {
    let mut source: Value = serde_json::from_str(ORBIT).unwrap();
    source["layers"]["hiddenLayerIds"] = json!(["4"]);
    let response = glyphtween::execute(json!({"command":"import", "source":source})).unwrap();
    assert!(!response["warnings"].as_array().unwrap().is_empty());
    let image = frame(&response["project"], 0.5);
    assert_eq!(image.pixel(172, 96).unwrap().alpha(), 0);
    assert_eq!(image.pixel(72, 88).unwrap().alpha(), 255);
}

#[test]
fn missing_targets_malformed_json_and_unsupported_properties_are_diagnosed() {
    let dir = tempfile::tempdir().unwrap();
    import(&dir, "{", 2);
    for (field, value, exit) in [("layerId", "missing", 2), ("propertyName", "blurRadius", 3)] {
        let mut source: Value = serde_json::from_str(ORBIT).unwrap();
        source["timeline"]["animation"]["blocks"][0][field] = json!(value);
        let report = import(&dir, &source.to_string(), exit);
        let error = glyphtween::execute(json!({"command":"import", "source":source})).unwrap_err();
        assert_eq!(report["code"], error.code);
    }
}

#[test]
fn animated_mask_clips_only_following_siblings() {
    let start = "M0 0 H6 V24 H0Z";
    let end = "M0 0 H18 V24 H0Z";
    let source = json!({"version":1,"layers":{"vectorLayer":{
    "id":"root","type":"vector","width":24,"height":24,"children":[
       {"id":"back","type":"path","pathData":"M0 0 H24 V24 H0Z","fillColor":"#0000ff"},
       {"id":"cut","type":"mask","pathData":start},
       {"id":"front","type":"path","pathData":"M0 0 H24 V24 H0Z","fillColor":"#ff0000"}
    ]}},"timeline":{"animation":{"duration":300,"blocks":[{
        "type":"path","layerId":"cut","propertyName":"pathData","fromValue":start,"toValue":end,
        "interpolator":"LINEAR","startTime":0,"endTime":300
    }]}}});
    let report = glyphtween::execute(json!({"command":"import","source":source})).unwrap();
    let project = &report["project"];
    for (t, x) in [(0., 48), (0.5, 96), (1., 144)] {
        let image = frame(project, t);
        assert_eq!(image.pixel(x - 4, 50).unwrap().red(), 255);
        assert_eq!(image.pixel(x + 4, 50).unwrap().blue(), 255);
    }
    let result = glyphtween::execute(json!({"command":"export","project":project})).unwrap();
    let sampled =
        glyphtween::execute(json!({"command":"frame","svg":result["svg"],"at":0.5})).unwrap();
    assert!(sampled["svg"].as_str().unwrap().contains("M0 0 L12 0"));
}

fn sliding_tile(version: u32, interpolator: &str) -> Value {
    json!({
        "version": version,
        "layers": {"vectorLayer": {
            "id": "root", "type": "vector", "width": 24, "height": 24,
            "children": [{"id":"slide","type":"group","children":[
                {"id":"tile","type":"path","pathData":"M4 10 H6 V12 H4Z","fillColor":"#146aba"}
            ]}]
        }},
        "timeline": {"animation":{"id":"move","duration":1001,"blocks":[{
            "id":"a","layerId":"slide","type":"number","propertyName":"translateX",
            "fromValue":0,"toValue":12,"startTime":0,"endTime":1001,
            "interpolator":interpolator
        }]}}
    })
}

fn check_tile(project: &Value, at: f64, progress: f64) {
    let image = frame(project, at);
    // Measure both edges of the opaque square rather than just checking
    // that one pixel falls inside it. One pixel is 1/96 of the full move.
    let mut row = (0..192).filter(|&x| image.pixel(x, 88).unwrap().alpha() > 127);
    let left = row.next().expect("tile is visible");
    let right = row.next_back().unwrap();
    let center = f64::from(left + right + 1) / 2.;
    let expected = 8. * (5. + 12. * progress);
    assert!(
        (center - expected).abs() <= 0.75,
        "at {at}, expected x={expected}, found {center}"
    );
}

#[test]
fn legacy_projects_and_rejected_versions() {
    let mut source = sliding_tile(1, "LINEAR");
    source.as_object_mut().unwrap().remove("version");
    let imported = glyphtween::execute(json!({"command":"import","source":source})).unwrap();
    check_tile(&imported["project"], 0.5, 0.5);
    for (version, code) in [
        (json!("3"), "INVALID_SHAPESHIFTER"),
        (Value::Null, "INVALID_SHAPESHIFTER"),
        (json!(4), "UNSUPPORTED_SHAPESHIFTER"),
    ] {
        source["version"] = version;
        let err = glyphtween::execute(json!({"command":"import","source":source})).unwrap_err();
        assert_eq!(err.code, code);
    }
}

#[test]
fn version_two_keeps_custom_cubic_segments_and_submillisecond_joints() {
    let source = sliding_tile(2, "M 0 0 C 0.1 0 0.4 0.75 0.5 0.75 C 0.6 0.75 0.9 1 1 1");
    let imported = glyphtween::execute(json!({"command":"import","source":source})).unwrap();
    assert_eq!(imported["warnings"], json!([]));
    let project = &imported["project"];
    let keys = project["tracks"][1]["keyframes"].as_array().unwrap();
    assert_eq!(keys.len(), 3);
    assert_eq!(keys[1]["at"], 0.5); // 500.5 ms
    assert_eq!(keys[1]["pose"]["translate"][0], 9.);
    for key in &keys[..2] {
        assert!(key["easing"].as_str().unwrap().starts_with("cubic-bezier("));
    }
    for (at, progress) in [(0.25, 0.375), (0.5, 0.75), (0.75, 0.875)] {
        check_tile(project, at, progress);
    }
    let export = glyphtween::execute(json!({"command":"export","project":project})).unwrap();
    assert!(export["svg"].as_str().unwrap().contains("keySplines="));
}

#[test]
fn version_three_keeps_path_transform_order_and_animated_translation() {
    let mut source = sliding_tile(3, "M0 0 L0.5 0.75 L1 1");
    let group = &mut source["layers"]["vectorLayer"]["children"][0];
    group["translateX"] = json!(1);
    let tile = &mut group["children"][0];
    tile["scaleX"] = json!(2);
    tile["rotation"] = json!(90);
    tile["pivotX"] = json!(4);
    tile["pivotY"] = json!(10);
    tile["translateY"] = json!(3);
    source["timeline"]["animation"]["blocks"][0]["layerId"] = json!("tile");
    let dir = tempfile::tempdir().unwrap();
    import(&dir, &source.to_string(), 0);
    let project: Value =
        serde_json::from_slice(&fs::read(dir.path().join("project.json")).unwrap()).unwrap();
    assert_eq!(project["tracks"][2]["parent"], "slide");
    for (at, x) in [(0., 32), (0.5, 104), (1., 128)] {
        let image = frame(&project, at);
        // Scale about (4,10), rotate, then translate in parent coordinates.
        assert_eq!(image.pixel(x, 106).unwrap().alpha(), 255);
        assert_eq!(image.pixel(x, 134).unwrap().alpha(), 255);
        assert_eq!(image.pixel(x + 10, 120).unwrap().alpha(), 0);
    }
}

#[test]
fn presets_and_custom_curves_preserve_excursions_and_endpoints() {
    let custom = "M0 0 C.1 -.6 .4 -.2 .5 .5 C.6 1.2 .9 1.6 1 1";
    for (curve, at, progress) in [
        ("ANTICIPATE", 0.5, -0.125),
        ("OVERSHOOT", 0.5, 1.125),
        ("ANTICIPATE_OVERSHOOT", 0.25, -0.125),
        ("ANTICIPATE_OVERSHOOT", 0.75, 1.125),
        ("BOUNCE", 0.5, 0.70159),
        ("BOUNCE", 0.3535 / 1.1226, 1.),
        (custom, 0.25, -0.2375),
        (custom, 0.75, 1.2375),
    ] {
        let source = sliding_tile(if curve == custom { 2 } else { 1 }, curve);
        let report = glyphtween::execute(json!({"command":"import","source":source})).unwrap();
        if curve == "BOUNCE" {
            assert!(report["warnings"].to_string().contains("BOUNCE"));
        } else {
            assert_eq!(report["warnings"], json!([]), "{curve}");
        }
        let project = &report["project"];
        assert!(project["tracks"][1]["keyframes"].as_array().unwrap().len() <= 256);
        check_tile(project, 0., 0.);
        check_tile(project, at, progress);
        check_tile(project, 1., 1.);
    }
}

#[test]
fn invalid_custom_easing_is_diagnosed_instead_of_falling_back() {
    for curve in [
        "M0 0",
        "M0 0 L1 1Z",
        "M0 0 L.2 .4 M.3 .5 L1 1",
        "M0 0 L.7 .1 L.6 .8 L1 1",
        "M0 0 L1 0",
        "M0 0 LNaN 1",
    ] {
        let source = sliding_tile(2, curve);
        let err = glyphtween::execute(json!({"command":"import","source":source})).unwrap_err();
        assert_eq!(err.code, "INVALID_INTERPOLATOR", "{curve}");
        assert!(err.hint.contains("translateX"));
    }
    let source = sliding_tile(2, "ELASTIC");
    let err = glyphtween::execute(json!({"command":"import","source":source})).unwrap_err();
    assert_eq!(err.code, "UNSUPPORTED_INTERPOLATOR");
}
