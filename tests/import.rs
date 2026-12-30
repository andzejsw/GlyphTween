use resvg::{tiny_skia, usvg};
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn import_accepts_only_xml_and_rejects_foreign_projects_before_writing() {
    let schema = glyphtween::command_schema("import").unwrap();
    assert_eq!(schema["oneOf"][0]["properties"]["source"]["type"], "string");
    let foreign = json!({"version":3,"layers":{"vectorLayer":{"type":"vector","id":"root","width":24,"height":24,"children":[{"type":"path","id":"line","pathData":"M1 1L4 4","strokeColor":"#abc"}]}},"timeline":{"animation":{"duration":500,"blocks":[]}}});
    for source in [foreign.clone(), Value::String(foreign.to_string())] {
        let error = glyphtween::execute(json!({"command":"import","source":source})).unwrap_err();
        assert!(matches!(error.code, "INVALID_REQUEST" | "INVALID_IMPORT"));
    }
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("input.shapeshifter"), foreign.to_string()).unwrap();
    fs::write(dir.path().join("out.json"), "keep").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args([
            "import",
            "input.shapeshifter",
            "-o",
            "out.json",
            "--force",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["code"], "INVALID_IMPORT");
    assert_eq!(
        fs::read_to_string(dir.path().join("out.json")).unwrap(),
        "keep"
    );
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
fn rotating_group_moves_the_star_while_its_path_color_and_alpha_change() {
    let project: Value = serde_json::from_str(include_str!("../docs/orbit.json")).unwrap();
    // At 8x, sample just outside the ring to isolate the moving shape.
    // The last sample lies beyond the initial dot's radius, testing pathData too.
    for (at, x, y, expected) in [
        (0.0, 96, 21, [47, 42, 137, 153]),
        (0.5, 172, 96, [34, 101, 176, 204]),
        (1.0, 96, 179, [6, 182, 212, 255]),
    ] {
        let image = frame(&project, at);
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
