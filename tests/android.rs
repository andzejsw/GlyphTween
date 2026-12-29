//! Optional SDK check. Set AAPT2 and ANDROID_JAR and run
//! cargo test --test android -- --ignored
use std::{env, fs, process::Command};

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
    for (from, to) in [("play", "pause"), ("menu", "close"), ("plus", "minus")] {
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
