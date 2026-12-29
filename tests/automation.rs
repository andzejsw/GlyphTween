use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

use serde_json::{Value, json};
use tempfile::TempDir;

const PLAY: &str = include_str!("../examples/play.svg");
const PAUSE: &str = include_str!("../examples/pause.svg");
const TRIANGLE: &str = include_str!("../examples/play-unsplit.svg");

fn cli(dir: &TempDir, args: &[&str], input: &str, exit: i32) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(exit), "{args:?} produced {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn run(dir: &TempDir, request: Value, exit: i32) -> Value {
    let output = cli(dir, &["run"], &request.to_string(), exit);
    let response: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(response["version"], 1);
    assert_eq!(response["ok"], exit == 0);
    response
}

#[test]
fn repair_animate_and_sample_with_no_files() {
    let dir = tempfile::tempdir().unwrap();
    let check = json!({"command":"check", "from":TRIANGLE, "to":PAUSE});
    let error = run(&dir, check.clone(), 3);
    assert_eq!(error["code"], "SUBPATH_COUNT_MISMATCH");
    assert!(error["hint"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(
        glyphtween::execute(check).unwrap_err().code,
        "SUBPATH_COUNT_MISMATCH"
    );

    let fixed = run(
        &dir,
        json!({"command":"fix", "from":TRIANGLE, "to":PAUSE}),
        0,
    );
    assert!(fixed["warnings"].is_array());
    let repaired = json!({"command":"check", "from":fixed["from"], "to":fixed["to"]});
    assert_eq!(glyphtween::execute(repaired).unwrap()["paths"], 1);

    let animation = run(
        &dir,
        json!({
            "command":"animate", "from":TRIANGLE, "to":PAUSE, "auto":true, "duration_ms":300
        }),
        0,
    );
    assert!(animation["svg"].as_str().unwrap().contains("<animate"));
    assert_eq!(animation["project"]["duration_ms"], 300);
    let sample = run(
        &dir,
        json!({"command":"frame", "project":animation["project"], "at":0.5}),
        0,
    );
    let svg = sample["svg"].as_str().unwrap();
    assert!(svg.contains("<path") && !svg.contains("<animate"));
    let report = run(
        &dir,
        json!({"command":"validate", "svg":animation["svg"], "frames":3}),
        0,
    );
    assert_eq!(report["frames"], 3);
    assert!(report["valid"].is_boolean());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn mixed_batches_keep_order_and_continue_after_errors() {
    let dir = tempfile::tempdir().unwrap();
    let requests = json!([
        {"command":"check", "from":PLAY, "to":PAUSE},
        {"command":"check", "from":TRIANGLE, "to":PAUSE},
        {"command":"animate", "from":PLAY, "to":PAUSE, "duration_ms":750}
    ]);
    fs::write(dir.path().join("jobs.json"), requests.to_string()).unwrap();
    let batch = |jobs| {
        let output = cli(&dir, &["batch", "jobs.json", "--jobs", jobs], "", 3);
        serde_json::from_str::<Value>(&output).unwrap()
    };
    let report = batch("2");
    assert_eq!(report, batch("1"));
    assert_eq!(report["version"], 1);
    assert_eq!(report["ok"], false);
    let results = report["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["paths"], 1);
    assert_eq!(results[1]["code"], "SUBPATH_COUNT_MISMATCH");
    assert_eq!(results[2]["project"]["duration_ms"], 750);
}

#[test]
fn schema_and_file_requests_agree_with_standard_input() {
    let dir = tempfile::tempdir().unwrap();
    let schema = cli(&dir, &["schema", "--json"], "", 0);
    let description: Value = serde_json::from_str(&schema).unwrap();
    assert_eq!(description["type"], "object");
    for name in ["check", "fix", "animate", "frame", "validate"] {
        assert!(schema.contains(&format!(r#""{name}""#)), "missing {name}");
    }

    let request = json!({"command":"check","from":PLAY,"to":PAUSE}).to_string();
    fs::write(dir.path().join("task.json"), &request).unwrap();
    let via_file = cli(&dir, &["run", "task.json"], "", 0);
    assert_eq!(via_file, cli(&dir, &["run", "-"], &request, 0));
}

#[test]
fn malformed_requests_return_json_and_never_resolve_svg_filenames() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("existing.svg"), PLAY).unwrap();
    let file = json!({"command":"check", "from":"existing.svg", "to":PAUSE});
    for input in ["{", "[]", r#"{"command":"unknown"}"#, &file.to_string()] {
        let output = cli(&dir, &["run"], input, 2);
        let response: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(response["version"], 1);
        assert_eq!(response["ok"], false);
        assert!(response["code"].is_string());
        assert!(response["hint"].as_str().is_some_and(|s| !s.is_empty()));
    }
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_initialization_discovery_and_tool_call_share_the_json_contract() {
    let dir = tempfile::tempdir().unwrap();
    let request = json!({"command":"check","from":PLAY,"to":PAUSE});
    let messages = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}
        }}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
            "name":"glyphtween","arguments":request
        }}),
    ];
    let input = messages.map(|m| m.to_string()).join("\n") + "\n";
    let output = cli(&dir, &["mcp"], &input, 0);
    let replies: Vec<Value> = output
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), 3);
    for (i, response) in replies.iter().enumerate() {
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], i + 1);
        assert!(response["result"].is_object(), "{response}");
    }
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "glyphtween");
    assert_eq!(tools[0]["inputSchema"]["type"], "object");
    let text = replies[2]["result"]["content"][0]["text"].as_str().unwrap();
    let result: Value = serde_json::from_str(text).unwrap();
    assert_eq!(result, run(&dir, request, 0));
}
