use std::{
    fs,
    process::{Command, Output},
};
use tempfile::TempDir;

const PLAY: &str = include_str!("../examples/play.svg");
const PAUSE: &str = include_str!("../examples/pause.svg");

fn setup() -> TempDir {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("play.svg"), PLAY).unwrap();
    fs::write(d.path().join("pause.svg"), PAUSE).unwrap();
    d
}

fn cli(d: &TempDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(d.path())
        .args(args)
        .output()
        .unwrap()
}

fn ok(d: &TempDir, args: &[&str]) -> Output {
    let out = cli(d, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn fail(d: &TempDir, args: &[&str]) {
    let out = cli(d, args);
    assert!(!out.status.success(), "{args:?} unexpectedly succeeded");
}

fn text(d: &TempDir, name: &str) -> String {
    fs::read_to_string(d.path().join(name)).unwrap()
}

fn morph(d: &TempDir, dest: &str, extra: &[&str]) -> Output {
    let mut args = vec!["morph", "play.svg", "pause.svg", "-o", dest];
    args.extend_from_slice(extra);
    ok(d, &args)
}

#[test]
fn infer_from_extension_and_honor_explicit_overrides() {
    let d = setup();
    for (name, format, marker) in [
        ("upper.XML", None, "<animated-vector"),
        ("out.svg", None, "<svg"),
        ("out.unknown", None, "<svg"),
        ("animated.data", Some("avd"), "<animated-vector"),
        ("explicit.xml", Some("svg"), "<svg"),
        ("vector.xml", Some("vector"), "<vector"),
    ] {
        if let Some(fmt) = format {
            morph(&d, name, &["--format", fmt]);
        } else {
            morph(&d, name, &[]);
        }
        assert!(text(&d, name).contains(marker));
    }
    morph(&d, "out.zip", &[]);
    assert!(
        fs::read(d.path().join("out.zip"))
            .unwrap()
            .starts_with(b"PK")
    );
    morph(&d, "frames", &["--format", "svg-frames"]);
    assert_eq!(fs::read_dir(d.path().join("frames")).unwrap().count(), 12);
}

#[test]
fn direct_matches_saved_project_for_all_encoders() {
    let d = setup();
    for tail in [&[][..], &["--duration", "312", "--easing", "linear"][..]] {
        let run = |options: &[&str]| {
            let mut args = vec!["animate", "play.svg", "pause.svg", "--force"];
            args.extend_from_slice(tail);
            args.extend_from_slice(options);
            ok(&d, &args);
        };
        run(&["--project", "saved.json"]);
        for fmt in [
            "svg",
            "avd",
            "vector",
            "sheet",
            "svg-frames",
            "png-frames",
            "web",
            "zip",
        ] {
            let direct = format!("new-{fmt}");
            let saved = format!("old-{fmt}");
            run(&["--format", fmt, "-o", &direct]);
            ok(
                &d,
                &[
                    "export",
                    &saved,
                    "--project",
                    "saved.json",
                    "--format",
                    fmt,
                    "--force",
                ],
            );
            let a = d.path().join(direct);
            let b = d.path().join(saved);
            if fmt.ends_with("-frames") {
                assert_eq!(fs::read_dir(&a).unwrap().count(), 12);
                for e in fs::read_dir(&b).unwrap() {
                    let e = e.unwrap();
                    assert_eq!(
                        fs::read(a.join(e.file_name())).unwrap(),
                        fs::read(e.path()).unwrap()
                    );
                }
            } else {
                assert_eq!(fs::read(a).unwrap(), fs::read(b).unwrap(), "{fmt}");
            }
        }
    }
    fail(
        &d,
        &[
            "animate",
            "play.svg",
            "pause.svg",
            "--project",
            "a.json",
            "-o",
            "a.xml",
        ],
    );
    fail(&d, &["animate", "play.svg", "pause.svg", "--format", "avd"]);
    assert!(!d.path().join("animation.glyphtween.json").exists());
}

#[test]
fn native_easing_and_validation_are_target_aware() {
    let d = setup();
    for cmd in ["morph", "animate"] {
        let name = format!("{cmd}.xml");
        let base = [
            cmd,
            "play.svg",
            "pause.svg",
            "--strict-fidelity",
            "--easing",
            "bounce",
            "-o",
        ];
        let mut args = base.to_vec();
        args.push(&name);
        ok(&d, &args);
        assert!(text(&d, &name).contains("bounce_interpolator"));
        *args.last_mut().unwrap() = "bad.svg";
        fail(&d, &args);
        assert!(!d.path().join("bad.svg").exists());
    }
    let out = morph(&d, "icon.xml", &["--strict", "--json"]);
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["valid"], true);
    assert_eq!(result["output"], "icon.xml");
    assert!(text(&d, "icon.xml").contains("<animated-vector"));
    assert!(!d.path().join("animation.glyphtween.json").exists());
}

#[test]
fn direct_export_rejects_bad_formats_and_protects_files() {
    let d = setup();
    let mut args = vec!["morph", "play.svg", "pause.svg", "-o", "keep.xml"];
    fs::write(d.path().join("keep.xml"), "sentinel").unwrap();
    fail(&d, &args);
    args.extend(["--force", "--format", "unknown"]);
    fail(&d, &args);
    assert_eq!(text(&d, "keep.xml"), "sentinel");
    morph(&d, "keep.xml", &["--force"]);
    assert!(text(&d, "keep.xml").contains("<animated-vector"));
}
