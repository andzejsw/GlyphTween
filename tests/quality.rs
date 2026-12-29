use std::{fs, process::Command};

use resvg::tiny_skia::Pixmap;
use serde_json::Value;
use tempfile::TempDir;

const PROJECT: &str = "animation.glyphtween.json";

fn run(dir: &TempDir, args: &[&str], exit: i32) -> Vec<u8> {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(exit), "{args:?} produced {out:?}");
    out.stdout
}

fn validate(dir: &TempDir, input: &str, frames: &str) -> Value {
    let stdout = run(dir, &["validate", input, "--frames", frames, "--json"], 0);
    let report: Value = serde_json::from_slice(&stdout).unwrap();
    assert_eq!(report["version"], 1);
    assert_eq!(report["ok"], true);
    report
}

fn source(dir: &TempDir, name: &str, body: &str) {
    let xml =
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{body}</svg>"#);
    fs::write(dir.path().join(name), xml).unwrap();
}

#[test]
fn letterboxing_excludes_geometry_outside_the_viewport() {
    let dir = tempfile::tempdir().unwrap();
    let input = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 12"><path d="M2 14 H20 V17 H2Z"/></svg>"#;
    fs::write(dir.path().join("wide.svg"), input).unwrap();
    let report = validate(&dir, "wide.svg", "3");
    assert_eq!(report["unexpected_empty_frames"], 3);
    assert_eq!(report["clipped_frames"], 3);
}

fn animation(a: &str, b: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, d) in [("a.svg", a), ("b.svg", b)] {
        source(&dir, name, &format!(r#"<path d="{d}"/>"#));
    }
    run(&dir, &["animate", "a.svg", "b.svg"], 0);
    run(&dir, &["export", "out.svg"], 0);
    dir
}

#[test]
fn custom_project_extension_and_utf8_bom_work_across_commands() {
    let dir = animation("M2 2H10V10H2Z", "M4 4H12V12H4Z");
    let json = fs::read_to_string(dir.path().join(PROJECT)).unwrap();
    let file = "icon.project";
    fs::write(dir.path().join(file), format!("\u{feff}  \n{json}")).unwrap();
    assert_eq!(validate(&dir, file, "3")["valid"], true);
    run(&dir, &["export", "copy.svg", "--project", file], 0);
    assert_eq!(
        fs::read(dir.path().join("copy.svg")).unwrap(),
        fs::read(dir.path().join("out.svg")).unwrap()
    );
}

fn preview(dir: &TempDir, input: &str) -> Pixmap {
    let args = [
        "preview",
        input,
        "--frames",
        "12",
        "--size",
        "96",
        "--columns",
        "4",
        "-o",
        "sheet.png",
        "--force",
    ];
    run(dir, &args, 0);
    let bytes = fs::read(dir.path().join("sheet.png")).unwrap();
    let image = Pixmap::decode_png(&bytes).unwrap();
    assert_eq!((image.width(), image.height()), (384, 288));
    assert!(image.pixels().iter().all(|p| p.alpha() == 255));
    image
}

#[test]
fn contact_sheet_and_validation_match_the_exported_animation() {
    let dir = animation("M2 6 H8 V18 H2 Z", "M16 6 H22 V18 H16 Z");
    for input in [PROJECT, "out.svg"] {
        let report = validate(&dir, input, "12");
        assert_eq!(report["frames"], 12);
        assert_eq!(report["valid"], true);
        assert_eq!(report["self_intersections"], 0);
        assert_eq!(report["clipped_frames"], 0);
        assert_eq!(report["unexpected_empty_frames"], 0);
        assert!(report["warnings"].as_array().unwrap().is_empty());
    }
    let project = preview(&dir, PROJECT);
    let from_svg = preview(&dir, "out.svg");
    assert!(project.data() == from_svg.data());
    // The rectangle moves left to right between the first and last tiles.
    for (x, y, left, right) in [(0, 0, true, false), (288, 192, false, true)] {
        assert_eq!(project.pixel(x + 24, y + 48).unwrap().red() < 64, left);
        assert_eq!(project.pixel(x + 72, y + 48).unwrap().red() < 64, right);
    }
    let previous = fs::read(dir.path().join("sheet.png")).unwrap();
    run(&dir, &["preview", PROJECT, "-o", "sheet.png"], 4);
    assert!(previous == fs::read(dir.path().join("sheet.png")).unwrap());
}

#[test]
fn nested_spinner_preview_survives_smil_export() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(PROJECT),
        include_str!("../docs/spinner.json"),
    )
    .unwrap();
    run(&dir, &["export", "spinner.svg"], 0);
    let reference = preview(&dir, PROJECT);
    let svg = preview(&dir, "spinner.svg");
    // At frame 5 the spinner's accent has moved to the opposite side.
    assert_ne!(svg.pixel(80, 48), svg.pixel(96 + 80, 96 + 48));
    let delta: u64 = reference
        .data()
        .iter()
        .zip(svg.data())
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    // Allow subpixel rounding but less than one channel level per byte on average.
    assert!(
        delta < reference.data().len() as u64,
        "channel error {delta}"
    );
}

#[test]
fn findings_warn_by_default_and_fail_in_strict_mode() {
    let dir = tempfile::tempdir().unwrap();
    for (name, body) in [
        (
            "self_intersections",
            r#"<path d="M3 3 L21 21 L3 21 L21 3 Z"/>"#,
        ),
        ("clipped_frames", r#"<path d="M-5 5 H10 V18 H-5 Z"/>"#),
        (
            "unexpected_empty_frames",
            r#"<path fill="none" d="M3 3 H20 V20 H3 Z"/>"#,
        ),
    ] {
        source(&dir, "icon.svg", body);
        let report = validate(&dir, "icon.svg", "3");
        assert_eq!(report["valid"], false, "{report}");
        assert!(report[name].as_u64().unwrap() > 0, "{name}: {report}");
        assert!(!report["warnings"].as_array().unwrap().is_empty());
        let strict = run(&dir, &["validate", "icon.svg", "--strict", "--json"], 3);
        let failure: Value = serde_json::from_slice(&strict).unwrap();
        assert_eq!(failure["ok"], false);
        assert_eq!(failure["valid"], false);
        assert!(failure[name].as_u64().unwrap() > 0);
    }
}

#[test]
fn detects_a_disappearing_midpoint_even_when_endpoints_match_visually() {
    // Opposite starting corners cause every vertex to meet at the center.
    let dir = animation("M4 4 H20 V20 H4 Z", "M20 20 H4 V4 H20 Z");
    for input in [PROJECT, "out.svg"] {
        let report = validate(&dir, input, "3");
        assert_eq!(report["frames"], 3);
        assert_eq!(report["unexpected_empty_frames"], 1, "{report}");
        assert_eq!(report["valid"], false);
    }
}

#[test]
fn transparent_endpoints_can_be_intentional_but_not_empty_interiors() {
    let dir = animation("M4 4 H4 V4 H4 Z", "M4 4 H20 V20 H4 Z");
    let args = ["validate", PROJECT, "--strict", "--json", "--frames", "3"];
    let failure: Value = serde_json::from_slice(&run(&dir, &args, 3)).unwrap();
    assert_eq!(failure["unexpected_empty_frames"], 1);
    let allowed = [&args[..], &["--allow-empty-ends"]].concat();
    let report: Value = serde_json::from_slice(&run(&dir, &allowed, 0)).unwrap();
    assert_eq!(report["valid"], true);
    let dir = animation("M4 4 H20 V20 H4 Z", "M20 20 H4 V4 H20 Z");
    run(&dir, &allowed, 3);
}

#[test]
fn rejects_unsupported_xml_and_excessive_or_empty_dimensions() {
    let dir = tempfile::tempdir().unwrap();
    for body in [r#"<script/>"#, r#"<image href="other.svg"/>"#] {
        source(&dir, "icon.svg", body);
        let failure = run(&dir, &["validate", "icon.svg", "--json"], 3);
        assert_eq!(
            serde_json::from_slice::<Value>(&failure).unwrap()["ok"],
            false
        );
        run(&dir, &["preview", "icon.svg", "-o", "bad.png"], 3);
    }
    source(&dir, "icon.svg", r#"<path d="M2 2 H20 V21 Z"/>"#);
    for (flag, values) in [
        ("--frames", ["1", "121"]),
        ("--columns", ["0", "121"]),
        ("--size", ["15", "1025"]),
    ] {
        for value in values {
            run(
                &dir,
                &["preview", "icon.svg", flag, value, "-o", "bad.png"],
                2,
            );
        }
    }
    // Valid individual options still need to fit the 16,777,216-pixel budget.
    run(
        &dir,
        &[
            "preview",
            "icon.svg",
            "--frames",
            "20",
            "--columns",
            "4",
            "--size",
            "1024",
            "-o",
            "bad.png",
        ],
        2,
    );
    run(&dir, &["validate", "icon.svg", "--frames", "0"], 2);
    assert!(!dir.path().join("bad.png").exists());
}
