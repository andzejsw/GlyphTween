use std::{fs, process::Command};

use resvg::{tiny_skia, usvg};
use roxmltree::Document;
use serde_json::Value;
use tempfile::TempDir;

fn input(view_box: &str, body: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="{view_box}">{body}</svg>"#
    );
    fs::write(dir.path().join("in.svg"), svg).unwrap();
    dir
}

fn run(dir: &TempDir, args: &[&str], exit: i32) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(exit),
        "{args:?} produced {result:?}"
    );
    String::from_utf8(result.stdout).unwrap()
}

fn pixels(svg: &str) -> Vec<u8> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(8.0, 8.0),
        &mut image.as_mut(),
    );
    image.take()
}

fn normalize(dir: &TempDir, flags: &[&str]) -> String {
    let args = ["normalize", "in.svg", "-o", "out.svg"];
    run(dir, &[&args[..], flags].concat(), 0);
    // The result should itself be usable as an input to the strict v0.1 commands.
    run(dir, &["check", "out.svg", "out.svg"], 0);
    let source = fs::read_to_string(dir.path().join("in.svg")).unwrap();
    let normalized = fs::read_to_string(dir.path().join("out.svg")).unwrap();
    let reference = pixels(&source);
    let rendered = pixels(&normalized);
    // Permit small antialiasing and cubic approximation differences at 8x.
    // Measure against foreground coverage so empty margins cannot dilute errors.
    let coverage: u64 = reference
        .iter()
        .skip(3)
        .step_by(4)
        .map(|&a| u64::from(a))
        .sum();
    assert!(coverage > 0, "empty test fixture");
    let delta: u64 = reference
        .iter()
        .zip(rendered)
        .map(|(&a, b)| u64::from(a.abs_diff(b)))
        .sum();
    let error = delta as f64 / (4 * coverage) as f64;
    assert!(
        error <= 0.015,
        "RGBA error {error:.5} exceeds 1.5%\n{source}\n{normalized}"
    );
    normalized
}

#[test]
fn all_basic_shapes_and_elliptical_arcs_keep_their_appearance() {
    for shape in [
        r#"<rect x="3" y="2" width="14" height="13"/>"#,
        r#"<rect x="3" y="5" width="16" height="11" rx="4" ry="2"/>"#,
        r#"<rect x="1" y="4" width="22" height="9" ry="9"/>"#,
        r#"<circle cx="11" cy="12" r="9"/>"#,
        r#"<ellipse cx="11" cy="12" rx="6" ry="10"/>"#,
        r#"<line x1="4" y1="3" x2="17" y2="21" stroke="teal" stroke-width="2"/>"#,
        r#"<polyline points="2,6 7,16 22,5" fill="none" stroke="blue" stroke-width="2"/>"#,
        r#"<polygon points="2,8 18,3 22,15 11,20"/>"#,
        r#"<path d="M4 10 A8 6 35 1 1 16 15 a3 2 0 0 1 -6 0 Z"/>"#,
    ] {
        let dir = input("0 0 24 24", shape);
        run(&dir, &["check", "in.svg", "in.svg"], 3);
        let output = normalize(&dir, &[]);
        let doc = Document::parse(&output).unwrap();
        let path = doc.root_element().first_element_child().unwrap();
        assert!(path.has_tag_name("path"));
        assert!(!path.attribute("d").unwrap().contains(['A', 'a']));
    }
}

#[test]
fn affine_transforms_preserve_order_inheritance_and_inline_style_precedence() {
    let dir = input(
        "0 0 24 24",
        r#"
        <g transform="translate(2 1) scale(1.25)" stroke="navy" stroke-linecap="round">
          <g transform="rotate(-20 8 8)" style="fill:none;stroke-width:2">
            <path d="M3 4 L12 4" />
            <line stroke="red" style="stroke: teal;" x1="3" y1="8" x2="12" y2="8"/>
          </g>
        </g>
        <g transform="matrix(1 0.1 0 1 2 1)" fill="orange">
          <rect transform="skewX(8) scale(1.2 0.9)" x="3" y="16" width="8" height="5"/>
        </g>"#,
    );
    let output = normalize(&dir, &[]);
    assert!(!output.contains("transform="));
    assert!(!output.contains("style="));
}

#[test]
fn output_view_box_centers_and_scales_strokes_without_stretching() {
    // resvg maps this wide source to a square viewport via xMidYMid meet.
    let dir = input(
        "-2 4 20 10",
        r#"<path stroke="purple" stroke-width="2" d="M0 6 H16 V12" fill="none"/>"#,
    );
    let output = normalize(&dir, &["--view-box", "10 20 24 24"]);
    let doc = Document::parse(&output).unwrap();
    assert_eq!(doc.root_element().attribute("viewBox"), Some("10 20 24 24"));
}

#[test]
fn inspect_counts_paths_and_subpaths_and_cubic_mode_is_opt_in() {
    let dir = input(
        "0 0 24 24",
        r#"
        <path stroke="black" fill="none" d="M2 5 h8 v5 M11 12 Q14 3 20 12"/>
        <line x1="3" y1="16" x2="17" y2="16" stroke="blue"/>"#,
    );
    let json = run(&dir, &["inspect", "in.svg", "--json"], 0);
    let report: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["version"], 1);
    assert_eq!(report["ok"], true);
    let viewport: [f64; 4] = serde_json::from_value(report["viewBox"].clone()).unwrap();
    assert_eq!(viewport, [0.0, 0.0, 24.0, 24.0]);
    assert_eq!(report["paths"], 2);
    assert_eq!(report["commands"], 7);
    assert_eq!(report["subpaths"], 3);
    assert!(!dir.path().join("out.svg").exists());
    let regular = normalize(&dir, &[]);
    assert!(regular.contains("M2 5 L10 5 L10 10 M11 12 Q14 3 20 12"));
    run(&dir, &["normalize", "in.svg", "-o", "out.svg"], 4);
    let cubic = normalize(&dir, &["--force", "--cubic"]);
    let doc = Document::parse(&cubic).unwrap();
    for path in doc.descendants().filter(|n| n.has_tag_name("path")) {
        let data = path.attribute("d").unwrap();
        assert!(data.contains('C') && !data.contains(['L', 'Q']));
    }
}

#[test]
fn unsupported_styles_and_distorted_strokes_fail_without_emitting_artwork() {
    for body in [
        r#"<style>path:hover { fill: red }</style><path d="M1 1 L2 2"/>"#,
        r#"<path style="filter:blur(1px)" d="M1 1 L2 2"/>"#,
        r#"<g stroke="red" transform="scale(2 1)"><path d="M1 1 L8 9"/></g>"#,
    ] {
        let dir = input("0 0 24 24", body);
        run(&dir, &["normalize", "in.svg", "-o", "out.svg"], 3);
        assert!(!dir.path().join("out.svg").exists());
        let json = run(&dir, &["inspect", "in.svg", "--json"], 3);
        let report: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(report["ok"], false);
        assert!(report["hint"].as_str().is_some_and(|s| !s.is_empty()));
    }
}
