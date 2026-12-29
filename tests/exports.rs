use std::{fs, process::Command};

use resvg::{tiny_skia, usvg};
use roxmltree::Document;
use serde_json::json;
use tempfile::TempDir;

const ANDROID: &str = "http://schemas.android.com/apk/res/android";
const PLAY: &str = include_str!("../examples/play.svg");
const PAUSE: &str = include_str!("../examples/pause.svg");

fn project(from: &str, to: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let spec = json!({"version":1,"duration_ms":300,"from":from,"to":to});
    fs::write(dir.path().join("input.json"), spec.to_string()).unwrap();
    dir
}

fn export(dir: &TempDir, path: &str, flags: &[&str], exit: i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(["export", path, "--project", "input.json"])
        .args(flags)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(exit),
        "{path} {flags:?} produced {out:?}"
    );
}

fn read(dir: &TempDir, file: &str) -> String {
    fs::read_to_string(dir.path().join(file)).unwrap()
}

fn path_data(svg: &str) -> String {
    let doc = Document::parse(svg).unwrap();
    let path = doc.descendants().find(|n| n.has_tag_name("path")).unwrap();
    path.attribute("d")
        .or_else(|| path.attribute((ANDROID, "pathData")))
        .unwrap()
        .to_owned()
}

#[test]
fn svg_is_the_default_and_static_frames_include_both_endpoints() {
    let dir = project(PLAY, PAUSE);
    export(&dir, "default.svg", &[], 0);
    export(&dir, "explicit.svg", &["--format", "svg"], 0);
    assert_eq!(read(&dir, "default.svg"), read(&dir, "explicit.svg"));
    export(&dir, "frames", &["--format", "svg-frames"], 0);
    assert_eq!(fs::read_dir(dir.path().join("frames")).unwrap().count(), 12);
    for (index, input) in [(0, PLAY), (11, PAUSE)] {
        let frame = read(&dir, &format!("frames/frame-{index:03}.svg"));
        assert!(!frame.contains("<animate"));
        assert_eq!(path_data(&frame), path_data(input));
    }
}

#[test]
fn sprite_sheet_matches_individual_transparent_pngs_in_row_order() {
    let dir = project(PLAY, PAUSE);
    export(
        &dir,
        "sheet.svg",
        &["--format", "sheet", "--frames", "3", "--columns", "2"],
        0,
    );
    export(
        &dir,
        "png",
        &["--format", "png-frames", "--frames", "3", "--size", "96"],
        0,
    );
    let svg = read(&dir, "sheet.svg");
    assert!(!svg.contains("<animate"));
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
    let mut sheet = tiny_skia::Pixmap::new(192, 192).unwrap();
    let scale = 192.0 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut sheet.as_mut(),
    );
    assert_eq!(fs::read_dir(dir.path().join("png")).unwrap().count(), 3);
    for (i, x, y) in [(0, 0, 0), (1, 96, 0), (2, 0, 96)] {
        let file = dir.path().join(format!("png/frame-{i:03}.png"));
        let tile = tiny_skia::Pixmap::decode_png(&fs::read(file).unwrap()).unwrap();
        assert_eq!((tile.width(), tile.height()), (96, 96));
        assert_eq!(tile.pixel(0, 0).unwrap().alpha(), 0);
        assert_eq!(tile.pixel(32, 48).unwrap().alpha(), 255);
        let rect = tiny_skia::IntRect::from_xywh(x, y, 96, 96).unwrap();
        assert!(
            tile.data() == sheet.clone_rect(rect).unwrap().data(),
            "mismatched frame {i}"
        );
    }
    assert_eq!(sheet.pixel(144, 144).unwrap().alpha(), 0);
}

#[test]
fn non_square_viewport_is_centered_in_default_size_png() {
    let wide = r#"<svg viewBox="-4 3 32 16"><path d="M-4 3 H28 V19 H-4 Z"/></svg>"#;
    let dir = project(wide, wide);
    export(&dir, "png", &["--format", "png-frames", "--frames", "2"], 0);
    let bytes = fs::read(dir.path().join("png/frame-000.png")).unwrap();
    let image = tiny_skia::Pixmap::decode_png(&bytes).unwrap();
    assert_eq!((image.width(), image.height()), (128, 128));
    for y in 0..128 {
        assert_eq!(
            image.pixel(64, y).unwrap().alpha() > 0,
            (32..96).contains(&y)
        );
    }
}

#[test]
fn android_exports_bind_the_animator_to_the_inline_vector_path() {
    let dir = project(PLAY, PAUSE);
    export(&dir, "start.xml", &["--format", "vector"], 0);
    export(&dir, "mid.xml", &["--format", "vector", "--at", "0.5"], 0);
    assert_eq!(path_data(&read(&dir, "start.xml")), path_data(PLAY));
    assert_eq!(
        path_data(&read(&dir, "mid.xml")),
        "M6 4 L11 6 L11 18 L6 20 Z M13 6 L18 8 L18 16 L13 18 Z"
    );
    export(&dir, "animated.xml", &["--format", "avd"], 0);
    let xml = read(&dir, "animated.xml");
    let doc = Document::parse(&xml).unwrap();
    let root = doc.root_element();
    assert!(root.has_tag_name("animated-vector"));
    let vector = root
        .descendants()
        .find(|n| n.has_tag_name("vector"))
        .unwrap();
    let path = vector
        .descendants()
        .find(|n| n.has_tag_name("path"))
        .unwrap();
    assert_eq!(
        path.attribute((ANDROID, "pathData")).unwrap(),
        path_data(PLAY)
    );
    let target = root.children().find(|n| n.has_tag_name("target")).unwrap();
    assert_eq!(
        target.attribute((ANDROID, "name")).unwrap(),
        path.attribute((ANDROID, "name")).unwrap()
    );
    let anim = target
        .descendants()
        .find(|n| n.has_tag_name("objectAnimator"))
        .unwrap();
    for (key, value) in [
        ("propertyName", "pathData"),
        ("duration", "300"),
        ("valueType", "pathType"),
    ] {
        assert_eq!(anim.attribute((ANDROID, key)), Some(value), "{key}");
    }
    assert_eq!(
        anim.attribute((ANDROID, "valueFrom")).unwrap(),
        path_data(PLAY)
    );
    assert_eq!(
        anim.attribute((ANDROID, "valueTo")).unwrap(),
        path_data(PAUSE)
    );
}

#[test]
fn bounds_and_destination_collisions_leave_no_partial_exports() {
    let dir = project(PLAY, PAUSE);
    for (flag, value) in [
        ("--frames", "1"),
        ("--frames", "121"),
        ("--size", "15"),
        ("--size", "1025"),
    ] {
        export(&dir, "invalid", &["--format", "png-frames", flag, value], 2);
        assert!(!dir.path().join("invalid").exists());
    }
    fs::write(dir.path().join("keep.svg"), "original").unwrap();
    export(&dir, "keep.svg", &["--format", "sheet"], 4);
    assert_eq!(read(&dir, "keep.svg"), "original");
    export(&dir, "keep.svg", &["--format", "sheet", "--force"], 0);
    assert!(Document::parse(&read(&dir, "keep.svg")).is_ok());

    let frames = dir.path().join("frames");
    fs::create_dir(&frames).unwrap();
    fs::write(frames.join("frame-001.svg"), "original").unwrap();
    export(
        &dir,
        "frames",
        &["--format", "svg-frames", "--frames", "3"],
        4,
    );
    assert_eq!(fs::read_dir(frames).unwrap().count(), 1);
    assert_eq!(read(&dir, "frames/frame-001.svg"), "original");
}
