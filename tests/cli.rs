use std::{fs, path::Path, process::Command};

use resvg::{tiny_skia, usvg};
use roxmltree::Document;
use serde_json::Value;
use tempfile::TempDir;

fn example(from: &str, to: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    for (name, filename) in [(from, "a.svg"), (to, "b.svg")] {
        fs::copy(
            examples.join(format!("{name}.svg")),
            dir.path().join(filename),
        )
        .unwrap();
    }
    dir
}

fn run(dir: &TempDir, args: &[&str], expected: i32) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(expected),
        "{args:?} produced {out:?}"
    );
    String::from_utf8(out.stdout).unwrap()
}

fn check(dir: &TempDir, exit: i32) -> Value {
    let stdout = run(dir, &["check", "a.svg", "b.svg", "--json"], exit);
    let report: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(report["version"], 1);
    assert_eq!(report["ok"], exit == 0);
    if exit != 0 {
        assert!(report["hint"].as_str().is_some_and(|s| !s.is_empty()));
    }
    report
}

#[test]
fn check_reports_the_structural_change_needed_for_play_pause() {
    let dir = example("play-unsplit", "pause");
    let report = check(&dir, 3);
    assert_eq!(report["code"], "SUBPATH_COUNT_MISMATCH");
    assert_eq!(report["path"], 1);
    assert_eq!(report["from"], 1);
    assert_eq!(report["to"], 2);

    fs::write(
        dir.path().join("a.svg"),
        include_str!("../examples/play.svg"),
    )
    .unwrap();
    assert_eq!(check(&dir, 0)["paths"], 1);
}

#[test]
fn check_distinguishes_viewbox_path_count_and_command_mismatches() {
    let dir = example("menu", "close");
    let target = dir.path().join("b.svg");
    let close = include_str!("../examples/close.svg");

    fs::write(&target, close.replace("24 24", "48 48")).unwrap();
    assert_eq!(check(&dir, 3)["code"], "VIEWBOX_MISMATCH");

    fs::write(&target, close.replace(r#"<path d="M12 12 L12 12"/>"#, "")).unwrap();
    assert_eq!(check(&dir, 3)["code"], "PATH_COUNT_MISMATCH");

    fs::write(&target, close.replace("L12 12", "Q12 8 12 12")).unwrap();
    let report = check(&dir, 3);
    assert_eq!(report["code"], "COMMAND_MISMATCH");
    assert_eq!(report["path"], 2);
    assert_eq!(report["command"], 2);
}

#[test]
fn direct_and_saved_workflows_produce_the_same_standalone_svg() {
    let dir = example("menu", "close");
    let path = dir.path();
    let base = ["animate", "a.svg", "b.svg", "--duration", "425"];
    run(&dir, &[&base[..], &["-o", "direct.svg"]].concat(), 0);
    assert_eq!(fs::read_dir(path).unwrap().count(), 3);
    run(&dir, &base, 0);
    fs::remove_file(path.join("a.svg")).unwrap();
    fs::remove_file(path.join("b.svg")).unwrap();
    run(&dir, &["export", "saved.svg"], 0);
    let svg = fs::read_to_string(path.join("saved.svg")).unwrap();
    assert_eq!(svg, fs::read_to_string(path.join("direct.svg")).unwrap());

    let doc = Document::parse(&svg).unwrap();
    let paths = doc.descendants().filter(|n| n.has_tag_name("path"));
    let endpoints = [
        ("M4 5 L20 5", "M5 5 L19 19"),
        ("M4 12 L20 12", "M12 12 L12 12"),
        ("M4 19 L20 19", "M5 19 L19 5"),
    ];
    assert_eq!(paths.clone().count(), endpoints.len());
    for (path, (from, to)) in paths.zip(endpoints) {
        let anim = path.children().find(|n| n.has_tag_name("animate")).unwrap();
        assert_eq!(path.attribute("d"), Some(from));
        assert_eq!(anim.attribute("attributeName"), Some("d"));
        assert_eq!(anim.attribute("from"), Some(from));
        assert_eq!(anim.attribute("to"), Some(to));
        assert_eq!(anim.attribute("dur"), Some("425ms"));
        assert_eq!(anim.attribute("calcMode"), Some("linear"));
        assert_eq!(anim.attribute("fill"), Some("freeze"));
    }
}

fn rasterize(svg: &str) -> Vec<u8> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(96, 96).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(4.0, 4.0),
        &mut image.as_mut(),
    );
    image.take()
}

#[test]
fn samples_match_input_pixels_and_show_motion_at_every_quarter() {
    for (from, to) in [("play", "pause"), ("menu", "close"), ("plus", "minus")] {
        let dir = example(from, to);
        run(&dir, &["animate", "a.svg", "b.svg", "-o", "demo.svg"], 0);
        let published = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("docs")
            .join(format!("{from}-{to}.svg"));
        assert_eq!(
            fs::read_to_string(dir.path().join("demo.svg")).unwrap(),
            fs::read_to_string(published).unwrap(),
            "The README example for {from} must match CLI output"
        );
        run(
            &dir,
            &["animate", "a.svg", "b.svg", "--project", "test.json"],
            0,
        );
        let mut previous = Vec::new();
        for at in ["0", "0.25", "0.5", "0.75", "1"] {
            let args = [
                "frame",
                "--at",
                at,
                "-o",
                "sample.svg",
                "--force",
                "--project",
                "test.json",
            ];
            run(&dir, &args, 0);
            let sample = fs::read_to_string(dir.path().join("sample.svg")).unwrap();
            let doc = Document::parse(&sample).unwrap();
            assert!(!doc.descendants().any(|n| n.has_tag_name("animate")));
            let pixels = rasterize(&sample);
            assert!(pixels.iter().any(|&v| v != 0), "empty {from} frame at {at}");
            assert!(pixels != previous, "unchanged {from} frame at {at}");
            if at == "0" || at == "1" {
                let file = if at == "0" { "a.svg" } else { "b.svg" };
                let source = fs::read_to_string(dir.path().join(file)).unwrap();
                assert!(pixels == rasterize(&source), "wrong {from} frame at {at}");
            } else if from == "play" && at == "0.5" {
                let path = doc.descendants().find(|n| n.has_tag_name("path")).unwrap();
                assert_eq!(
                    path.attribute("d"),
                    Some("M6 4 L11 6 L11 18 L6 20 Z M13 6 L18 8 L18 16 L13 18 Z")
                );
            }
            previous = pixels;
        }
    }
}

#[test]
fn invalid_input_cannot_replace_existing_output_or_create_partial_files() {
    let dir = example("play", "pause");
    let output = dir.path().join("out.svg");
    let args = ["animate", "a.svg", "b.svg", "-o", "out.svg"];
    for duration in ["0", "-1", "3.5", "4294967296"] {
        run(&dir, &[&args[..], &["--duration", duration]].concat(), 2);
        assert!(!output.exists());
    }
    run(&dir, &["animate", "a.svg", "b.svg"], 0);
    for at in ["NaN", "inf", "-0.1", "1.1"] {
        run(&dir, &["frame", "--at", at, "-o", "out.svg"], 2);
        assert!(!output.exists());
    }

    fs::write(&output, "original").unwrap();
    run(&dir, &args, 4);
    let source = dir.path().join("a.svg");
    fs::write(&source, "<svg>").unwrap();
    check(&dir, 2);
    run(&dir, &[&args[..], &["--force"]].concat(), 2);
    assert_eq!(fs::read_to_string(output).unwrap(), "original");
    fs::remove_file(source).unwrap();
    check(&dir, 4);
}

#[test]
fn malformed_or_edited_projects_are_validated_before_export() {
    let dir = example("play", "pause");
    let project = dir.path().join("animation.glyphtween.json");
    let export = ["export", "out.svg"];
    run(&dir, &export, 4);
    run(&dir, &["animate", "a.svg", "b.svg"], 0);
    let mut snapshot: Value = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    assert_eq!(snapshot["duration_ms"], 300);
    for (field, value, status) in [
        ("duration_ms", Value::from(0), 2),
        ("version", Value::from(2), 2),
        (
            "to",
            Value::from("<svg viewBox='0 0 24 24'><script/></svg>"),
            3,
        ),
    ] {
        let original = snapshot[field].take();
        snapshot[field] = value;
        fs::write(&project, snapshot.to_string()).unwrap();
        run(&dir, &export, status);
        assert!(!dir.path().join("out.svg").exists());
        snapshot[field] = original;
    }
}

#[test]
fn checks_are_bounded_and_machine_readable_even_on_usage_errors() {
    let dir = example("play", "pause");
    let report = run(&dir, &["check", "--json", "a.svg"], 2);
    assert_eq!(
        serde_json::from_str::<Value>(&report).unwrap()["code"],
        "USAGE"
    );
    fs::write(dir.path().join("a.svg"), [0xff]).unwrap();
    assert_eq!(check(&dir, 2)["code"], "INVALID_UTF8");
    fs::write(dir.path().join("a.svg"), vec![b' '; 1024 * 1024 + 1]).unwrap();
    assert_eq!(check(&dir, 2)["code"], "FILE_TOO_LARGE");
}
