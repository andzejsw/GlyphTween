use std::{fs, process::Command};

use resvg::{tiny_skia, usvg};
use roxmltree::Document;
use serde_json::{Value, json};
use tempfile::TempDir;

const PROJECT: &str = "animation.glyphtween.json";
const SPINNER: &str = include_str!("../docs/spinner.json");
const CHECK: &str = include_str!("../docs/checkmark.json");
const LAYERS: &str = include_str!("../docs/layers.json");

fn run(dir: &TempDir, args: &[&str], exit: i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(exit), "{args:?} produced {out:?}");
}

fn export(project: &str, transform: &str, attributes: &[&str]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(PROJECT), project).unwrap();
    run(&dir, &["export", "icon.svg"], 0);
    let xml = fs::read_to_string(dir.path().join("icon.svg")).unwrap();
    let doc = Document::parse(&xml).unwrap();
    assert!(
        doc.descendants()
            .any(|n| n.has_tag_name("animateTransform") && n.attribute("type") == Some(transform))
    );
    for &name in attributes {
        assert!(
            doc.descendants()
                .any(|n| n.has_tag_name("animate") && n.attribute("attributeName") == Some(name)),
            "missing {name} animation"
        );
    }
    dir
}

// Sample near the center of each design pixel on the 24 x 24 canvas.
fn frame(dir: &TempDir, at: &str) -> impl Fn(u32, u32) -> [u8; 4] {
    run(dir, &["frame", "--at", at, "-o", "frame.svg", "--force"], 0);
    let xml = fs::read_to_string(dir.path().join("frame.svg")).unwrap();
    assert!(!xml.contains("<animate"));
    let tree = usvg::Tree::from_str(&xml, &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(8., 8.),
        &mut image.as_mut(),
    );
    move |x, y| {
        let p = image.pixel(8 * x + 4, 8 * y + 4).unwrap();
        [p.red(), p.green(), p.blue(), p.alpha()]
    }
}

#[test]
fn spinner_rotates_about_the_center_and_changes_stroke() {
    let dir = export(SPINNER, "rotate", &["stroke", "stroke-width"]);
    let start = frame(&dir, "0");
    assert_eq!(start(20, 12), [79, 70, 229, 255]);
    let half = frame(&dir, "0.5");
    assert_eq!(half(3, 12), [8, 145, 178, 255]);
    assert_eq!(half(20, 12), start(3, 12));
    assert_eq!(frame(&dir, "1")(20, 12), start(20, 12));
}

#[test]
fn checkmark_draws_from_its_short_leg_as_the_badge_appears() {
    let dir = export(CHECK, "scale", &["opacity", "stroke-dasharray"]);
    let start = frame(&dir, "0");
    assert_eq!(start(2, 12)[3], 0);
    assert!((110..=120).contains(&start(12, 12)[3]));
    let middle = frame(&dir, "0.5");
    assert_eq!(middle(8, 13), [255; 4]);
    assert_eq!(middle(17, 8), [5, 150, 105, 255]);
    assert_eq!(frame(&dir, "1")(17, 8), [255; 4]);
}

#[test]
fn sunrise_moves_child_layers_and_clips_the_ridge() {
    let dir = export(LAYERS, "translate", &["d", "fill"]);
    let xml = fs::read_to_string(dir.path().join("icon.svg")).unwrap();
    assert!(xml.contains("<clipPath") && xml.contains("clip-path="));
    let night = frame(&dir, "0");
    assert_eq!(night(16, 5), [49, 46, 129, 255]);
    let day = frame(&dir, "0.5");
    assert_eq!(day(16, 5), [254, 243, 199, 255]);
    assert_eq!(day(10, 19), [15, 118, 110, 255]);
    // The ridge extends to both sides of the canvas and below the frame.
    assert_eq!(day(1, 18)[3], 0);
    assert_eq!(day(10, 20)[3], 0);
}

#[test]
fn trim_offset_slides_a_fixed_length_segment_on_static_and_changing_geometry() {
    let d = "<svg viewBox='0 0 24 24'><path d='M2 12 L22 12' stroke='red' stroke-width='2'/></svg>";
    let mut project = json!({
        "version": 2, "duration_ms": 400, "tracks": [{"id":"line", "keyframes":[
            {"at": 0, "svg":d, "pose":{"trim_start":0.1, "trim_end":0.35, "trim_offset":0}},
            {"at": 1, "svg":d, "pose":{"trim_start":0.1, "trim_end":0.35, "trim_offset":0.5}}
        ]}]
    });
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(PROJECT), project.to_string()).unwrap();
    run(&dir, &["export", "dash.svg"], 0);
    let svg = fs::read_to_string(dir.path().join("dash.svg")).unwrap();
    assert!(svg.contains(r#"attributeName="stroke-dashoffset""#));
    for (at, x) in [("0", 5), ("0.5", 10), ("1", 15)] {
        let pixel = frame(&dir, at);
        assert_eq!(pixel(x, 12)[3], 255);
        assert_eq!(pixel(x - 2, 12)[3], 0);
        assert_eq!(pixel(x + 4, 12)[3], 0);
    }

    project["tracks"][0]["keyframes"][1]["svg"] = json!(d.replace("L22", "L21"));
    fs::write(dir.path().join(PROJECT), project.to_string()).unwrap();
    run(&dir, &["export", "moving.svg"], 0);
    assert!(
        fs::read_to_string(dir.path().join("moving.svg"))
            .unwrap()
            .contains(r#"pathLength="1""#)
    );
}

#[test]
fn invalid_parent_clip_and_pose_fields_fail_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    for (field, value) in [
        ("parent", json!("sun")),
        ("parent", json!("absent")),
        (
            "clip_svg",
            json!("<svg viewBox='0 0 48 48'><path d='M1 1 L2 2 Z'/></svg>"),
        ),
        ("fill", json!("#ffffffff")),
        ("fill", Value::Null),
        ("opacity", json!(1.1)),
        ("stroke_width", json!(-1)),
        ("trim_end", json!(-0.2)),
    ] {
        let mut project: Value = serde_json::from_str(LAYERS).unwrap();
        let sky = &mut project["tracks"][0];
        if matches!(field, "parent" | "clip_svg") {
            sky[field] = value;
        } else {
            sky["keyframes"][0]["pose"][field] = value;
        }
        fs::write(dir.path().join(PROJECT), project.to_string()).unwrap();
        run(&dir, &["export", "bad.svg"], 2);
        assert!(!dir.path().join("bad.svg").exists());
    }
}
