use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
use tempfile::{TempDir, tempdir};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .args(args)
        .output()
        .unwrap()
}

fn json_out(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap()
}

fn project() -> (TempDir, PathBuf) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("input.json");
    fs::write(&path, include_str!("../docs/trace.json")).unwrap();
    (dir, path)
}

const SET: &str =
    r#"[{"op":"set_channel_key","track":"mark","property":"trim_end","index":2,"value":0.85}]"#;

#[test]
fn inspect_keys_and_preview_a_replayable_repair() {
    let (_dir, input) = project();
    let p = input.to_str().unwrap();
    let before = fs::read(&input).unwrap();
    let anchors = run(&["points", p, "--track", "mark", "--index", "2"]);
    assert!(anchors.status.success());
    assert_eq!(json_out(&anchors)["anchors"][1]["xy"], json!([9., 18.]));
    let ops = r#"[{"op":"edit_paths","track":"mark","index":2,"ops":[{"op":"insert","segment":1,"at":0.5}]}]"#;
    let preview = run(&["timeline", p, "--ops", ops, "--suggest", "-o", p, "--force"]);
    assert!(preview.status.success());
    assert_eq!(fs::read(&input).unwrap(), before);
    let recipe = json_out(&preview);
    assert_eq!(recipe["ops"][0]["repair"], true);
    let replay = run(&[
        "timeline",
        p,
        "--ops",
        &recipe["ops"].to_string(),
        "--dry-run",
    ]);
    assert!(replay.status.success());
    assert_eq!(json_out(&replay)["changes"], recipe["changes"]);
}

#[test]
fn timeline_preview_then_write() {
    let (_dir, input) = project();
    let p = input.to_str().unwrap();
    let before = fs::read(&input).unwrap();

    let out = run(&[
        "timeline",
        p,
        "--ops",
        SET,
        "--dry-run",
        "-o",
        p,
        "--force",
        "--json",
    ]);
    assert!(out.status.success());
    let dry = json_out(&out);
    assert_eq!(dry["dry_run"], json!(true));
    assert_eq!(
        dry["changes"]["updated"][0]["channels"]["trim_end"],
        json!([2])
    );
    assert!(dry.get("project").is_none());
    assert!(dry.get("output").is_none());
    assert_eq!(fs::read(&input).unwrap(), before);

    let new = input.with_file_name("new.json");
    let n = new.to_str().unwrap();
    let out = run(&["timeline", p, "--ops", SET, "-o", n, "--changes"]);
    assert!(out.status.success());
    assert_eq!(json_out(&out)["changes"], dry["changes"]);
    assert!(new.exists());
    assert_ne!(fs::read(&new).unwrap(), before);
}

#[test]
fn timeline_invalid_op_is_atomic() {
    let (dir, input) = project();
    let p = input.to_str().unwrap();
    let before = fs::read(&input).unwrap();
    let ops = r#"[{"op":"set_channel_key","track":"mark","property":"trim_end","index":2,"value":0.85},{"op":"set_channel_key","track":"mark","property":"trim_end","index":8,"value":0.85}]"#;

    let out = run(&["timeline", p, "--ops", ops, "--dry-run", "--json"]);
    assert_eq!(out.status.code(), Some(2));
    let err = json_out(&out);
    assert_eq!(err["ok"], false);
    assert_eq!(fs::read(&input).unwrap(), before);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn edit_dry_run_keeps_svg_and_omits_output() {
    let dir = tempdir().unwrap();
    let fixture: Value = serde_json::from_str(include_str!("../docs/trace.json")).unwrap();
    let svg = fixture["tracks"][0]["keyframes"][0]["svg"]
        .as_str()
        .unwrap();
    let file = dir.path().join("input.svg");
    fs::write(&file, svg).unwrap();
    let svg_path = file.to_str().unwrap();
    let ops = r#"[{"op":"move","point":2,"to":[13,14]}]"#;

    let out = run(&["edit", svg_path, "--ops", ops, "--dry-run"]);
    assert!(out.status.success());
    let v = json_out(&out);
    assert!(v.get("svg").is_none());
    assert!(v.get("output").is_none());
    assert_eq!(fs::read(&file).unwrap(), svg.as_bytes());
}

#[test]
fn measure_matches_execute() {
    let (_dir, input) = project();
    let p = input.to_str().unwrap();
    let out = run(&[
        "measure",
        p,
        "--track",
        "mark",
        "--at",
        "0.5",
        "--nearest",
        "10,10",
    ]);
    assert!(out.status.success());
    let project: Value = serde_json::from_str(include_str!("../docs/trace.json")).unwrap();
    let expected = glyphtween::execute(json!({
        "command": "measure",
        "project": project,
        "track": "mark",
        "at": 0.5,
        "nearest": [10, 10]
    }))
    .unwrap();
    assert_eq!(json_out(&out), expected);
}
