use std::process::Command;

use glyphtween::execute;
use serde_json::{Value, json};

const SOLID: &str = r#"<svg viewBox='0 0 24 24'><path d='M1 1L12 12L4 13Z'/></svg>"#;
const EXTRA: &str =
    r#"<svg viewBox='0 0 24 24'><path d='M1 1L12 12L4 13Z'/><path d='M2 2H4V4Z'/></svg>"#;

macro_rules! assert_fidelity_loss {
    ($err:expr) => {{
        let err = $err;
        assert_eq!(err.code, "FIDELITY_LOSS");
        assert_eq!(err.exit, 3);
    }};
}

fn project_request(format: &str, preflight: bool) -> Value {
    let project: Value = serde_json::from_str(include_str!("../docs/trace.json")).unwrap();
    json!({
        "command": if preflight {"preflight"} else {"export"},
        "project": project,
        "format": format,
        "strict_fidelity": true
    })
}

#[test]
fn animate_strict_rejects_accelerate_decelerate_but_normal_and_ease_in_out_work() {
    let strict = json!({
        "command": "animate",
        "from": SOLID,
        "to": SOLID,
        "easing": "accelerate-decelerate",
        "strict_fidelity": true
    });
    assert_fidelity_loss!(execute(strict).unwrap_err());

    for (easing, strict_fidelity) in [("accelerate-decelerate", false), ("ease-in-out", true)] {
        let req = json!({
            "command": "animate",
            "from": SOLID,
            "to": SOLID,
            "easing": easing,
            "strict_fidelity": strict_fidelity
        });
        assert!(execute(req).is_ok(), "{easing}");
    }
}

#[test]
fn generated_fade_provenance_survives_reload_and_edits() {
    for request in [
        json!({"command":"morph","from":SOLID,"to":EXTRA,"fields":["project"]}),
        json!({"command":"animate","keyframes":[SOLID,EXTRA,SOLID],"auto":true}),
    ] {
        let p = execute(request).unwrap()["project"].clone();
        assert_eq!(p["generated_fades"], true);
        let reload: Value = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        let q = execute(
            json!({"command":"timeline","project":reload,"ops":[{"op":"scale_time","factor":2}]}),
        )
        .unwrap();
        let r =
            execute(json!({"command":"preflight","project":q["project"],"fidelity":true})).unwrap();
        assert_eq!(
            r["fidelity"][0]["properties"]["opacity"][0],
            "GENERATED_FADE"
        );
        assert_fidelity_loss!(
            execute(json!({"command":"export","project":q["project"],"strict_fidelity":true}))
                .unwrap_err()
        );
    }
}

#[test]
fn morph_strict_rejects_generated_fades_otherwise_succeeds() {
    let req = |strict| {
        json!({
            "command": "morph",
            "from": SOLID,
            "to": EXTRA,
            "strict_fidelity": strict
        })
    };
    assert_fidelity_loss!(execute(req(true)).unwrap_err());
    assert!(execute(req(false)).is_ok());
}

#[test]
fn project_strict_svg_is_incompatible_and_rejected_while_avd_preflight_passes() {
    let preflight = execute(project_request("svg", true)).unwrap();
    assert_eq!(preflight["compatible"], json!(false));
    assert_eq!(preflight["diagnostic"]["code"], json!("FIDELITY_LOSS"));
    assert_fidelity_loss!(execute(project_request("svg", false)).unwrap_err());

    let avd = execute(project_request("avd", true)).unwrap();
    assert_eq!(avd["compatible"], json!(true));
}

#[test]
fn strict_sequence_rejects_fades_but_accepts_explicit_opacity_and_exact_trim() {
    let result = execute(
        json!({"command":"animate","keyframes":[SOLID,EXTRA,SOLID],"auto":true,"strict_fidelity":true}),
    );
    assert_fidelity_loss!(result.unwrap_err());
    let mut req = project_request("svg", true);
    req["project"]["tracks"][0]["channels"]["trim_end"][0]["easing"] = "accelerate".into();
    req["project"]["opacity"] = json!([{"at":0,"value":0},{"at":1,"value":1}]);
    let out = execute(req).unwrap();
    assert_eq!(out["compatible"], true, "{out}");
}

#[test]
fn strict_creation_preserves_existing_destination_even_with_force() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("from.svg");
    let to = dir.path().join("to.svg");
    let out = dir.path().join("kept.svg");
    std::fs::write(&from, SOLID).unwrap();
    std::fs::write(&to, EXTRA).unwrap();
    std::fs::write(&out, "unchanged").unwrap();
    for cmd in ["animate", "morph"] {
        let mut process = Command::new(env!("CARGO_BIN_EXE_glyphtween"));
        process.arg(cmd).arg(&from).arg(&to);
        if cmd == "animate" {
            process.arg("--auto");
        }
        let result = process
            .args(["--strict-fidelity", "--force", "-o"])
            .arg(&out)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(3), "{cmd}: {result:?}");
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "unchanged");
    }
}

#[test]
fn cli_strict_export_exits_3_without_writing_file() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.svg");
    let output = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .arg("export")
        .arg(&out)
        .args([
            "--project",
            "docs/trace.json",
            "--strict-fidelity",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(!out.exists());
}
