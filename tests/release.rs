//! End-to-end release checks on original icons with ordinary authoring differences.
use std::{fs, process::Command};

use resvg::tiny_skia::{IntRect, Pixmap};
use serde_json::Value;
use tempfile::TempDir;

const RECORD: &str = r##"<svg viewBox="0 0 24 24">
  <circle cx="12" cy="12" r="9" fill="#e11d48"/>
</svg>"##;
const STOP: &str = r##"<svg viewBox="0 0 48 48">
  <g fill="#e11d48"><rect x="10" y="10" width="28" height="28" rx="4"/></g>
</svg>"##;
const LOCKED: &str = r##"<svg viewBox="0 0 24 24">
  <g fill="none" stroke="#0f766e" stroke-width="2" stroke-linecap="round">
    <path d="M7 10 V7 A5 5 0 0 1 17 7 V10"/>
    <rect x="4" y="10" width="16" height="11" rx="2"/>
  </g>
  <circle cx="12" cy="15.5" r="1.5" fill="#0f766e"/>
</svg>"##;
const UNLOCKED: &str = r##"<svg viewBox="0 0 24 24">
  <g transform="translate(4 2)" style="fill:none;stroke:#0f766e;stroke-width:2;stroke-linecap:round">
    <path d="M3 8 V5 A5 5 0 0 1 13 5"/>
    <rect y="8" width="16" height="11" rx="2"/>
  </g>
  <circle cx="12" cy="15.5" r="1.5" fill="#0f766e"/>
</svg>"##;

fn run(dir: &TempDir, args: &[&str], exit: i32) -> Vec<u8> {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(exit), "{args:?} produced {out:?}");
    out.stdout
}

fn workflow(a: &str, b: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.svg"), a).unwrap();
    fs::write(dir.path().join("b.svg"), b).unwrap();
    run(&dir, &["fix", "a.svg", "b.svg", "--output-dir", "fixed"], 0);
    run(
        &dir,
        &[
            "animate",
            "fixed/from.svg",
            "fixed/to.svg",
            "--project",
            "icon.json",
        ],
        0,
    );
    run(&dir, &["export", "icon.svg", "--project", "icon.json"], 0);
    for file in ["icon.json", "icon.svg"] {
        let report = run(
            &dir,
            &["validate", file, "--strict", "--json", "--frames", "13"],
            0,
        );
        let data: Value = serde_json::from_slice(&report).unwrap();
        assert_eq!(data["frames"], 13);
        assert_eq!(data["valid"], true);
        assert!(data["warnings"].as_array().unwrap().is_empty());
    }
    run(
        &dir,
        &[
            "preview",
            "icon.svg",
            "--frames",
            "13",
            "--size",
            "64",
            "--columns",
            "5",
            "-o",
            "sheet.png",
        ],
        0,
    );
    dir
}

#[test]
fn repaired_icons_ship_identically_across_clean_working_directories() {
    for (name, a, b) in [
        ("record-stop", RECORD, STOP),
        ("lock-unlock", LOCKED, UNLOCKED),
    ] {
        let first = workflow(a, b);
        let second = workflow(a, b);
        let sheet = Pixmap::decode_png(&fs::read(first.path().join("sheet.png")).unwrap()).unwrap();
        assert_eq!((sheet.width(), sheet.height()), (320, 192));
        // The start, midpoint and end land on the diagonal of the 5-column grid.
        let tile = |x| {
            sheet
                .clone_rect(IntRect::from_xywh(x, x, 64, 64).unwrap())
                .unwrap()
        };
        let [start, middle, end] = [0, 64, 128].map(tile);
        assert!(
            start != middle && middle != end && start != end,
            "no visible change in {name}"
        );
        for file in [
            "fixed/from.svg",
            "fixed/to.svg",
            "icon.json",
            "icon.svg",
            "sheet.png",
        ] {
            let bytes = fs::read(first.path().join(file)).unwrap();
            assert!(!bytes.is_empty());
            assert!(
                bytes == fs::read(second.path().join(file)).unwrap(),
                "{name}: {file} changed"
            );
            eprintln!("{name} {file}: {} bytes", bytes.len());
        }
    }
}

#[test]
fn paint_interpolation_is_opt_in_for_animate() {
    let dir = tempfile::tempdir().unwrap();
    let path = r##"<svg viewBox="0 0 24 24"><path fill="#e11d48" d="M3 3H21V21H3Z"/></svg>"##;
    fs::write(dir.path().join("a.svg"), path).unwrap();
    fs::write(dir.path().join("b.svg"), path.replace("#e11d48", "#0f766e")).unwrap();
    run(&dir, &["animate", "a.svg", "b.svg", "-o", "icon.svg"], 3);
    assert!(!dir.path().join("icon.svg").exists());
    run(
        &dir,
        &["animate", "a.svg", "b.svg", "--auto", "-o", "icon.svg"],
        0,
    );
    let svg = fs::read_to_string(dir.path().join("icon.svg")).unwrap();
    assert!(svg.contains(r#"attributeName="fill""#));
}
