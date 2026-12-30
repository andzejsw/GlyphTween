//! For the additional SDK check set AAPT2 and ANDROID_JAR and run
//! cargo test --test android -- --ignored
use glyphtween::execute;
use roxmltree::Document;
use serde_json::{Value, json};
use std::{env, fs, process::Command};

const ANDROID: &str = "http://schemas.android.com/apk/res/android";

fn effects() -> Value {
    let shape = "<svg viewBox='0 0 24 24'><path d='M1 1L20 1L20 20Z' stroke='blue' stroke-miterlimit='6' fill='red'/></svg>";
    let clip = |x| format!("<svg viewBox='0 0 24 24'><path d='M0 0H{x}V24H0Z'/></svg>");
    json!({"version":2, "duration_ms":500, "tracks":[
        {"id":"mask", "mask":true, "keyframes":[
            {"at":0, "svg":clip(4), "pose":{"opacity":0.5}},
            {"at":1, "svg":clip(20)}
        ]},
        {"id":"art", "parent":"mask", "clip_svg":clip(18), "keyframes":[
            {"at":0, "svg":shape, "pose":{"trim_start":0.25,"trim_end":0.25}},
            {"at":1, "svg":shape, "pose":{"trim_end":0.75,"trim_offset":1,
                "fill_opacity":0.5, "stroke_opacity":0.25}}
        ]}
    ]})
}

fn edited_trace() -> Value {
    let project: Value = serde_json::from_str(include_str!("../docs/trace.json")).unwrap();
    let ops: Value = serde_json::from_str(include_str!("../docs/proposal.json")).unwrap();
    let proposed =
        execute(json!({"command":"timeline","project":project,"ops":ops,"suggest":true})).unwrap();
    assert_eq!(proposed["adjusted"], json!([1]));
    let edited = execute(json!({"command":"timeline","project":project,"ops":proposed["ops"],"fields":["project","changes"]})).unwrap();
    assert_eq!(edited["changes"], proposed["changes"]);
    edited["project"].clone()
}

#[test]
fn repaired_trace_exports_project_alpha_and_exact_android_trim() {
    let project = edited_trace();
    let out = execute(
        json!({"command":"export","format":"avd","project":project,"strict_fidelity":true}),
    )
    .unwrap();
    let xml = out["xml"].as_str().unwrap();
    assert!(xml.contains(r#"android:alpha="0.4""#));
    for property in ["alpha", "trimPathStart", "trimPathEnd"] {
        assert!(xml.contains(&format!(r#"android:propertyName="{property}""#)));
    }
}

#[test]
fn checkmark_keeps_the_badge_alpha_and_independent_tick_fade() {
    let project: Value = serde_json::from_str(include_str!("../docs/checkmark.json")).unwrap();
    let avd = execute(json!({"command":"export", "format":"avd", "project":project})).unwrap();
    let xml = avd["xml"].as_str().unwrap();
    let doc = Document::parse(xml).unwrap();
    let tick = doc
        .descendants()
        .find(|n| n.has_attribute((ANDROID, "trimPathEnd")))
        .unwrap();
    assert_eq!(tick.attribute((ANDROID, "strokeAlpha")), Some("0"));
    let target = doc
        .descendants()
        .find(|n| {
            n.has_tag_name("target")
                && n.attribute((ANDROID, "name")) == tick.attribute((ANDROID, "name"))
        })
        .unwrap();
    for key in ["trimPathEnd", "strokeAlpha"] {
        assert!(
            target
                .descendants()
                .any(|n| n.attribute((ANDROID, "propertyName")) == Some(key))
        );
    }
    assert!(xml.contains(r#"android:alpha="0.45""#));
    let frame =
        execute(json!({"command":"export", "format":"vector", "at":0, "project":project})).unwrap();
    assert!(
        frame["xml"]
            .as_str()
            .unwrap()
            .contains(r#"android:strokeAlpha="0""#)
    );
}

#[test]
fn nested_clips_animate_the_mask_and_keep_the_fill_outside_the_trim() {
    let avd = execute(json!({"command":"export", "format":"avd", "project":effects()})).unwrap();
    let xml = avd["xml"].as_str().unwrap();
    let doc = Document::parse(xml).unwrap();
    let clips: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name("clip-path"))
        .collect();
    assert_eq!(clips.len(), 2);
    for clip in &clips {
        assert!(clip.prev_sibling_element().is_none());
        assert!(clip.parent_element().unwrap().has_tag_name("group"));
    }
    let paths: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name("path"))
        .collect();
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0].attribute((ANDROID, "fillColor")), Some("#ff0000"));
    assert!(!paths[0].has_attribute((ANDROID, "trimPathStart")));
    assert!(!paths[0].has_attribute((ANDROID, "strokeColor")));
    assert_eq!(paths[1].attribute((ANDROID, "strokeMiterLimit")), Some("6"));
    assert_eq!(
        paths[1].attribute((ANDROID, "fillColor")),
        Some("#00000000")
    );
    let vector = doc
        .descendants()
        .find(|n| n.has_tag_name("vector"))
        .unwrap();
    for (node, key, initial, end) in [
        (vector, "alpha", "0.5", "1"),
        (
            clips[0],
            "pathData",
            "M0 0 L4 0 L4 24 L0 24 Z",
            "M0 0 L20 0 L20 24 L0 24 Z",
        ),
        (paths[0], "fillAlpha", "1", "0.5"),
        (paths[1], "strokeAlpha", "1", "0.25"),
        (paths[1], "trimPathStart", "0.25", "0"),
        (paths[1], "trimPathEnd", "0.25", "0.75"),
        (paths[1], "trimPathOffset", "0", "1"),
    ] {
        assert_eq!(
            node.attribute((ANDROID, key)).unwrap_or("1"),
            initial,
            "{key}"
        );
        let target = doc
            .descendants()
            .find(|n| {
                n.has_tag_name("target")
                    && n.attribute((ANDROID, "name")) == node.attribute((ANDROID, "name"))
            })
            .unwrap();
        let anim = target
            .descendants()
            .find(|n| n.attribute((ANDROID, "propertyName")) == Some(key))
            .unwrap();
        assert_eq!(anim.attribute((ANDROID, "valueFrom")), Some(initial));
        assert_eq!(anim.attribute((ANDROID, "valueTo")), Some(end));
    }
    assert_eq!(
        doc.descendants()
            .filter(|n| n.has_tag_name("objectAnimator"))
            .count(),
        7
    );
    let frame =
        execute(json!({"command":"export", "format":"vector", "at":0.5, "project":effects()}))
            .unwrap();
    let xml = frame["xml"].as_str().unwrap();
    for attr in [
        r#"alpha="0.75""#,
        r#"trimPathStart="0.125""#,
        r#"trimPathEnd="0.5""#,
        r#"trimPathOffset="0.5""#,
        r#"pathData="M0 0 L12 0 L12 24 L0 24 Z""#,
    ] {
        assert!(xml.contains(attr), "{attr}");
    }
    assert_eq!(xml.matches("<clip-path ").count(), 2);
}

fn success(command: &mut Command) {
    let out = command.output().unwrap();
    assert!(
        out.status.success(),
        "{command:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
#[ignore = "requires an Android SDK"]
fn android_resources_compile_and_link() {
    let aapt = env::var_os("AAPT2").expect("Set AAPT2 to the resource compiler path");
    let jar = env::var_os("ANDROID_JAR").expect("Set ANDROID_JAR to the platform android.jar path");
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("res/drawable");
    fs::create_dir_all(&dest).unwrap();
    for (name, xml) in [
        ("needle", include_str!("../examples/needle.xml")),
        ("horizon", include_str!("../examples/horizon.svg")),
    ] {
        let project = execute(json!({"command":"import","source":xml})).unwrap();
        let vector =
            execute(json!({"command":"export","project":project["project"],"format":"vector"}))
                .unwrap();
        fs::write(
            dest.join(format!("{name}.xml")),
            vector["xml"].as_str().unwrap(),
        )
        .unwrap();
    }
    let bounce = execute(
        json!({"command":"animate","from":include_str!("../examples/play.svg"),
        "to":include_str!("../examples/pause.svg"),"easing":"bounce","duration_ms":300}),
    )
    .unwrap();
    let avd =
        execute(json!({"command":"export","project":bounce["project"],"format":"avd"})).unwrap();
    fs::write(dest.join("bounce.xml"), avd["xml"].as_str().unwrap()).unwrap();
    let edited =
        execute(json!({"command":"export","project":edited_trace(),"format":"avd"})).unwrap();
    fs::write(
        dest.join("edited_trace.xml"),
        edited["xml"].as_str().unwrap(),
    )
    .unwrap();
    let project = dir.path().join("effects.json");
    fs::write(&project, effects().to_string()).unwrap();
    for kind in ["vector", "avd"] {
        success(
            Command::new(env!("CARGO_BIN_EXE_glyphtween"))
                .arg("export")
                .arg(dest.join(format!("effects_{kind}.xml")))
                .args(["--format", kind, "--project"])
                .arg(&project),
        );
    }
    for (from, to) in [("play", "pause"), ("menu", "close"), ("plus", "minus")] {
        success(
            Command::new(env!("CARGO_BIN_EXE_glyphtween"))
                .arg("morph")
                .arg(format!("examples/{from}.svg"))
                .arg(format!("examples/{to}.svg"))
                .arg("-o")
                .arg(dest.join(format!("{from}_direct.xml"))),
        );
        let project = dir.path().join("icon.json");
        success(
            Command::new(env!("CARGO_BIN_EXE_glyphtween"))
                .arg("animate")
                .arg(format!("examples/{from}.svg"))
                .arg(format!("examples/{to}.svg"))
                .arg("--project")
                .arg(&project)
                .arg("--force"),
        );
        for kind in ["vector", "avd"] {
            success(
                Command::new(env!("CARGO_BIN_EXE_glyphtween"))
                    .arg("export")
                    .arg(dest.join(format!("{from}_{kind}.xml")))
                    .args(["--format", kind, "--project"])
                    .arg(&project),
            );
        }
    }
    let timeline = dir.path().join("timeline.json");
    success(
        Command::new(env!("CARGO_BIN_EXE_glyphtween"))
            .args([
                "animate",
                "examples/play.svg",
                "examples/pause.svg",
                "examples/play.svg",
                "--duration",
                "600",
                "--easing",
                "ease-in-out",
                "--project",
            ])
            .arg(&timeline),
    );
    success(
        Command::new(env!("CARGO_BIN_EXE_glyphtween"))
            .arg("export")
            .arg(dest.join("timeline.xml"))
            .args(["--format", "avd", "--project"])
            .arg(&timeline),
    );
    fs::write(dir.path().join("AndroidManifest.xml"),
        r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="dev.glyphtween.smoke"><uses-sdk android:minSdkVersion="24"/><application/></manifest>"#).unwrap();
    success(Command::new(&aapt).current_dir(dir.path()).args([
        "compile",
        "--dir",
        "res",
        "-o",
        "resources.zip",
    ]));
    success(
        Command::new(&aapt)
            .current_dir(dir.path())
            .args(["link", "-I"])
            .arg(jar)
            .args([
                "--manifest",
                "AndroidManifest.xml",
                "-o",
                "check.apk",
                "resources.zip",
            ]),
    );
    assert!(dir.path().join("check.apk").is_file());
}
