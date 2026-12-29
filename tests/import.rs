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
