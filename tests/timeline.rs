use std::{fs, process::Command};

use roxmltree::Document;
use serde_json::{Value, json};
use tempfile::TempDir;

const PROJECT: &str = "animation.glyphtween.json";

fn icon(x: u8) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path stroke="red" d="M{x} 2 L22 2"/></svg>"#
    )
}

fn inputs() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, x) in [("a.svg", 2), ("b.svg", 10), ("c.svg", 18)] {
        fs::write(dir.path().join(name), icon(x)).unwrap();
    }
    dir
}

#[test]
fn migration_preserves_samples_and_original_project() {
    let dir = inputs();
    run(
        &dir,
        &[
            "animate",
            "a.svg",
            "b.svg",
            "--duration",
            "460",
            "--project",
            "old.json",
        ],
        0,
    );
    let old = fs::read(dir.path().join("old.json")).unwrap();
    run(&dir, &["migrate", "old.json", "-o", PROJECT], 0);
    assert_eq!(fs::read(dir.path().join("old.json")).unwrap(), old);
    let new: Value = serde_json::from_slice(&fs::read(dir.path().join(PROJECT)).unwrap()).unwrap();
    assert_eq!(new["version"], 2);
    assert_eq!(new["duration_ms"], 460);
    for (time, x) in [("0", 2.), ("0.25", 4.), ("1", 10.)] {
        assert_frame(&dir, time, &[x]);
    }
}

#[test]
fn published_layer_examples_match_each_project() {
    let dir = inputs();
    for name in ["layers", "checkmark", "spinner"] {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("docs")
            .join(name);
        run(
            &dir,
            &[
                "export",
                "demo.svg",
                "--project",
                base.with_extension("json").to_str().unwrap(),
                "--force",
            ],
            0,
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("demo.svg")).unwrap(),
            fs::read_to_string(base.with_extension("svg")).unwrap()
        );
    }
}

fn run(dir: &TempDir, args: &[&str], exit: i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(exit), "{args:?} produced {out:?}");
}

fn assert_frame(dir: &TempDir, at: &str, expected: &[f64]) {
    run(dir, &["frame", "--at", at, "-o", "frame.svg", "--force"], 0);
    let sample = fs::read_to_string(dir.path().join("frame.svg")).unwrap();
    let doc = Document::parse(&sample).unwrap();
    assert!(!doc.descendants().any(|n| n.has_tag_name("animate")));
    let paths = doc.descendants().filter(|n| n.has_tag_name("path"));
    assert_eq!(paths.clone().count(), expected.len());
    for (path, &x) in paths.zip(expected) {
        let d = path.attribute("d").unwrap();
        let actual: f64 = d
            .strip_prefix('M')
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            (actual - x).abs() < 0.0001,
            "at {at}, expected x={x}, got {d}"
        );
    }
}

#[test]
fn delayed_loop_restarts_easing_each_interval_and_exports_identically() {
    let dir = inputs();
    let args = [
        "animate",
        "a.svg",
        "b.svg",
        "c.svg",
        "--duration",
        "600",
        "--delay",
        "100",
        "--easing",
        "ease-in-out",
        "--loop",
    ];
    run(&dir, &[&args[..], &["-o", "direct.svg"]].concat(), 0);
    run(&dir, &args, 0);
    run(&dir, &["export", "saved.svg"], 0);
    let read = |file| fs::read_to_string(dir.path().join(file)).unwrap();
    let svg = read("saved.svg");
    assert_eq!(svg, read("direct.svg"));
    let project: Value = serde_json::from_str(&read(PROJECT)).unwrap();
    assert_eq!(project["version"], 2);
    assert_eq!(project["duration_ms"], 600);
    assert_eq!(project["delay_ms"], 100);
    assert_eq!(project["loop"], true);
    assert_eq!(project["tracks"][0]["keyframes"][1]["at"], 0.5);

    let doc = Document::parse(&svg).unwrap();
    let anim = doc
        .descendants()
        .find(|n| n.has_tag_name("animate"))
        .unwrap();
    for (name, value) in [
        ("attributeName", "d"),
        ("values", "M2 2 L22 2;M10 2 L22 2;M18 2 L22 2"),
        ("keyTimes", "0;0.5;1"),
        ("calcMode", "spline"),
        ("keySplines", "0.42 0 0.58 1;0.42 0 0.58 1"),
        ("dur", "600ms"),
        ("begin", "100ms"),
        ("repeatCount", "indefinite"),
        ("fill", "freeze"),
    ] {
        assert_eq!(anim.attribute(name), Some(value), "{name}");
    }

    // At 25% of either interval the CSS ease-in-out curve is about 0.129162.
    for (at, x) in [
        ("0", 2.),
        ("0.125", 3.033296),
        ("0.5", 10.),
        ("0.625", 11.033296),
        ("1", 18.),
    ] {
        assert_frame(&dir, at, &[x]);
    }
}

#[test]
fn reverse_visits_all_keyframes_in_reverse_order() {
    let dir = inputs();
    run(
        &dir,
        &[
            "animate",
            "a.svg",
            "b.svg",
            "c.svg",
            "--reverse",
            "--easing",
            "cubic-bezier(0.42,0,1,1)",
        ],
        0,
    );
    // Reversing time also mirrors this asymmetric ease-in curve.
    for (at, x) in [("0", 18.), ("0.25", 12.522855), ("0.5", 10.), ("1", 2.)] {
        assert_frame(&dir, at, &[x]);
    }
}

fn parallel_tracks() -> Value {
    json!({
        "version": 2, "duration_ms": 1000, "delay_ms": 100, "loop": false,
        "tracks": [
            {"id": "base", "keyframes": [
                {"at": 0.0, "svg": icon(2), "easing": "ease-in"},
                {"at": 1.0, "svg": icon(10)}
            ]},
            {"id": "accent", "start_ms": 250, "duration_ms": 500, "keyframes": [
                {"at": 0.0, "svg": icon(10)},
                {"at": 1.0, "svg": icon(18)}
            ]}
        ]
    })
}

#[test]
fn parallel_tracks_apply_independent_easing_and_hold_outside_local_time() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(PROJECT), parallel_tracks().to_string()).unwrap();
    assert_frame(&dir, "0", &[2., 10.]);
    assert_frame(&dir, "0.125", &[2.207877, 10.]);
    assert_frame(&dir, "0.375", &[3.536176, 12.]);
    // CSS ease-in at halfway is about 0.315357. The shorter track is linear.
    assert_frame(&dir, "0.5", &[4.522855, 14.]);
    assert_frame(&dir, "0.75", &[6.974895, 18.]);
    assert_frame(&dir, "1", &[10., 18.]);
    run(&dir, &["export", "both.svg"], 0);
    let svg = fs::read_to_string(dir.path().join("both.svg")).unwrap();
    let doc = Document::parse(&svg).unwrap();
    assert_eq!(
        doc.descendants()
            .filter(|n| n.has_tag_name("animate"))
            .count(),
        2
    );
}

#[test]
fn bundled_loop_keeps_both_tracks_in_sync_across_repetitions() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(PROJECT),
        include_str!("../docs/two-tracks.json"),
    )
    .unwrap();
    run(&dir, &["export", "loop.svg"], 0);
    let svg = fs::read_to_string(dir.path().join("loop.svg")).unwrap();
    let doc = Document::parse(&svg).unwrap();
    let animations = doc.descendants().filter(|n| n.has_tag_name("animate"));
    assert_eq!(animations.clone().count(), 2);
    // Both 800ms tracks should hold for 200ms per loop, on opposite sides.
    for (anim, expected) in animations.zip([[0., 0.4, 0.8, 1.], [0., 0.2, 0.6, 1.]]) {
        assert_eq!(anim.attribute("repeatCount"), Some("indefinite"));
        assert_eq!(anim.attribute("dur"), Some("1000ms"));
        assert_eq!(anim.attribute("begin"), Some("100ms"));
        let times = anim.attribute("keyTimes").unwrap().split(';');
        assert_eq!(times.clone().count(), expected.len());
        for (time, target) in times.zip(expected) {
            assert!((time.parse::<f64>().unwrap() - target).abs() < 1e-10);
        }
    }
}

#[test]
fn invalid_project_timing_cannot_emit_a_partial_animation() {
    let dir = tempfile::tempdir().unwrap();
    for (field, value) in [
        ("/tracks/0/keyframes/1/at", json!(0.0)),
        ("/tracks/0/keyframes/0/easing", json!("unknown")),
        ("/tracks/1/duration_ms", json!(0)),
    ] {
        let mut project = parallel_tracks();
        *project.pointer_mut(field).unwrap() = value;
        fs::write(dir.path().join(PROJECT), project.to_string()).unwrap();
        run(&dir, &["export", "bad.svg"], 2);
        assert!(!dir.path().join("bad.svg").exists());
    }
}
