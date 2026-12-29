use std::{fs, process::Command};

use resvg::{tiny_skia, usvg};
use tempfile::TempDir;

fn icon(body: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{body}</svg>"#)
}

fn pair(a: &str, b: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.svg"), a).unwrap();
    fs::write(dir.path().join("b.svg"), b).unwrap();
    dir
}

fn run(dir: &TempDir, args: &[&str], exit: i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(exit), "{args:?} produced {out:?}");
    if exit != 0 {
        assert!(!out.stderr.is_empty(), "expected a diagnostic for {args:?}");
    }
}

fn read(dir: &TempDir, file: &str) -> String {
    fs::read_to_string(dir.path().join(file)).unwrap()
}

fn assert_same_icon(dir: &TempDir, source: &str, result: &str) {
    let render = |file| {
        let tree = usvg::Tree::from_str(&read(dir, file), &usvg::Options::default()).unwrap();
        let mut image = tiny_skia::Pixmap::new(192, 192).unwrap();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(8., 8.),
            &mut image.as_mut(),
        );
        image.take()
    };
    // Same foreground-relative 1.5% premultiplied RGBA tolerance as normalize.
    let original = render(source);
    let alpha: u64 = original
        .iter()
        .skip(3)
        .step_by(4)
        .map(|&a| u64::from(a))
        .sum();
    let delta: u64 = original
        .iter()
        .zip(render(result))
        .map(|(&a, b)| u64::from(a.abs_diff(b)))
        .sum();
    let error = delta as f64 / (4 * alpha) as f64;
    assert!(error <= 0.015, "{source} vs {result}: error {error:.5}");
}

fn check_auto(dir: &TempDir) {
    run(
        dir,
        &["animate", "a.svg", "b.svg", "--auto", "-o", "auto.svg"],
        0,
    );
    run(dir, &["animate", "a.svg", "b.svg", "--auto"], 0);
    run(dir, &["export", "saved.svg"], 0);
    assert_eq!(read(dir, "auto.svg"), read(dir, "saved.svg"));
    for (time, source) in [("0", "a.svg"), ("1", "b.svg")] {
        run(
            dir,
            &["frame", "--at", time, "-o", "frame.svg", "--force"],
            0,
        );
        assert_same_icon(dir, source, "frame.svg");
    }
}

#[test]
fn play_to_pause_repair_is_opt_in_and_produces_reusable_icons() {
    let dir = pair(
        include_str!("../examples/play-unsplit.svg"),
        include_str!("../examples/pause.svg"),
    );
    run(&dir, &["animate", "a.svg", "b.svg", "-o", "strict.svg"], 3);
    assert!(!dir.path().join("strict.svg").exists());
    check_auto(&dir);
    run(&dir, &["frame", "--at", "0.5", "-o", "middle.svg"], 0);
    fs::write(
        dir.path().join("expected.svg"),
        icon(
            r##"<path fill="#4f46e5" d="M6 4 L11 6 L11 18 L6 20 Z M13 6 L18 8 L18 16 L13 18 Z"/>"##,
        ),
    )
    .unwrap();
    assert_same_icon(&dir, "expected.svg", "middle.svg");

    let fix = ["fix", "a.svg", "b.svg", "--output-dir", "fixed"];
    run(&dir, &fix, 0);
    run(&dir, &["check", "fixed/from.svg", "fixed/to.svg"], 0);
    assert_same_icon(&dir, "a.svg", "fixed/from.svg");
    assert_same_icon(&dir, "b.svg", "fixed/to.svg");
    fs::write(dir.path().join("fixed/to.svg"), "keep").unwrap();
    run(&dir, &fix, 4);
    assert_eq!(read(&dir, "fixed/to.svg"), "keep");
    run(&dir, &[&fix[..], &["--force"]].concat(), 0);
    assert_same_icon(&dir, "b.svg", "fixed/to.svg");
}

#[test]
fn unequal_segment_counts_and_curves_keep_both_endpoints() {
    let dir = pair(
        &icon(r#"<polygon points="12,2 22,10 18,21 6,21 2,10"/>"#),
        &icon(r#"<circle cx="12" cy="12" r="9"/>"#),
    );
    check_auto(&dir);
}

#[test]
fn opposite_winding_and_rotated_starts_do_not_twist_or_fill_a_hole() {
    // Both outlines describe the same ring with nonzero fill. Interpolating
    // vertices in input order collapses the ring halfway through the animation.
    let dir = pair(
        &icon(r#"<path d="M2 2 H22 V22 H2 Z M8 8 V16 H16 V8 Z"/>"#),
        &icon(r#"<path d="M22 22 V2 H2 V22 Z M16 16 H8 V8 H16 Z"/>"#),
    );
    check_auto(&dir);
    run(&dir, &["frame", "--at", "0.5", "-o", "mid.svg"], 0);
    assert_same_icon(&dir, "a.svg", "mid.svg");
}

#[test]
fn explicit_edits_change_the_selected_start_point_but_preserve_appearance() {
    let dir = pair(
        &icon(r#"<path stroke="red" fill="none" d="M2 12 C4 2 14 4 22 12"/>"#),
        &icon(r#"<path d="M2 2 H22 V22 H2 Z M8 8 V16 H16 V8 Z"/>"#),
    );
    run(
        &dir,
        &["reverse", "a.svg", "--path", "1", "-o", "reverse.svg"],
        0,
    );
    assert_same_icon(&dir, "a.svg", "reverse.svg");
    assert!(read(&dir, "reverse.svg").contains("M22 12"));
    let shift = [
        "shift",
        "b.svg",
        "--path",
        "1",
        "--subpath",
        "2",
        "--points",
        "2",
        "-o",
        "shift.svg",
    ];
    run(&dir, &shift, 0);
    assert_same_icon(&dir, "b.svg", "shift.svg");
    let shifted = read(&dir, "shift.svg");
    assert!(shifted.contains("M2 2") && shifted.contains("M16 16"));
    run(&dir, &shift, 4);
}

#[test]
fn incompatible_open_and_closed_strokes_do_not_match_silently() {
    let dir = pair(
        &icon(r#"<path stroke="navy" fill="none" d="M4 4 H20 V20 H4"/>"#),
        &icon(r#"<path stroke="navy" fill="none" d="M4 4 H20 V20 H4 Z"/>"#),
    );
    run(
        &dir,
        &["animate", "a.svg", "b.svg", "--auto", "-o", "bad.svg"],
        3,
    );
    assert!(!dir.path().join("bad.svg").exists());
}

#[test]
fn disjoint_paints_can_be_paired_explicitly_or_automatically() {
    let a = r#"<rect x="1" y="1" width="6" height="6" fill="red"/>"#;
    let b = r#"<rect x="15" y="15" width="6" height="6" fill="blue"/>"#;
    let dir = pair(&icon(&format!("{a}{b}")), &icon(&format!("{b}{a}")));
    check_auto(&dir);
    let base = [
        "animate",
        "a.svg",
        "b.svg",
        "--auto",
        "-o",
        "mapped.svg",
        "--map",
    ];
    run(&dir, &[&base[..], &["2,2"]].concat(), 2);
    run(&dir, &[&base[..], &["2,1"]].concat(), 0);
    assert_eq!(read(&dir, "auto.svg"), read(&dir, "mapped.svg"));
}
