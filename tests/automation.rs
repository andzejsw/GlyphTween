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
const LENSES: &str = include_str!("../docs/lenses.svg");
const ROUTE: &str = include_str!("../docs/route.svg");

fn channels_request() -> Value {
    let project: Value = serde_json::from_str(include_str!("../docs/motion.json")).unwrap();
    let ops: Value = serde_json::from_str(include_str!("../docs/channels.json")).unwrap();
    json!({"command":"timeline","project":project,"ops":ops})
}

fn guided_states_request() -> Value {
    json!({"command":"animate","keyframes":[PLAY,PAUSE,PAUSE,PLAY],"auto":true,"fields":["project"],
        "states":[{"input":2,"map":[1],"align":[{"path":1,"subpaths":[1,2],"pins":[[1,1,1],[2,1,1]]}]}]})
}

#[test]
fn preview_examples_run_in_mixed_batches_and_report_the_package_version() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        cli(&dir, &["--version"], "", 0).trim(),
        concat!("glyphtween ", env!("CARGO_PKG_VERSION"))
    );
    let mut invalid = channels_request();
    invalid["ops"][0]["keys"][1]["at"] = json!(0);
    let items = json!([channels_request(), invalid, guided_states_request()]);
    let output = cli(&dir, &["batch", "-", "--jobs", "3"], &items.to_string(), 3);
    let batch: Value = serde_json::from_str(&output).unwrap();
    let results = &batch["results"];
    assert_eq!(results[0], run(&dir, channels_request(), 0));
    assert_eq!(results[1]["ok"], false);
    assert_eq!(results[2], run(&dir, guided_states_request(), 0));
}

fn web_request() -> Value {
    json!({"command":"export","format":"web","fps":30,"project":score_request()["project"]})
}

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
fn selected_results_match_the_default_and_still_validate() {
    let dir = tempfile::tempdir().unwrap();
    let mut request = json!({"command":"animate","from":TRIANGLE,"to":PAUSE,"auto":true});
    let full = run(&dir, request.clone(), 0);
    request["fields"] = json!(["svg", "warnings"]);
    let slim = run(&dir, request.clone(), 0);
    assert_eq!(
        slim,
        json!({"ok":true,"version":1,"svg":full["svg"],"warnings":full["warnings"]})
    );
    request["fields"] = json!(["warnings"]);
    let minimal = glyphtween::execute(request.clone()).unwrap();
    assert!(minimal.to_string().len() * 5 < full.to_string().len());
    request["auto"] = json!(false);
    assert_eq!(run(&dir, request, 3)["code"], "SUBPATH_COUNT_MISMATCH");
    let invalid = json!({"command":"validate","svg":"<svg viewBox='0 0 24 24'><path d='M1 1L4 4'/></svg>",
        "fields":["frames"],"frames":2});
    assert_eq!(
        run(&dir, invalid, 0),
        json!({"version":1,"ok":true,"valid":false,"frames":2})
    );
}

#[test]
fn compact_example_and_warnings_only_requests_work_end_to_end() {
    let request = serde_json::from_str::<Value>(include_str!("../docs/compact.json")).unwrap();
    let output = glyphtween::execute(request.clone()).unwrap();
    assert!(output.get("project").is_none());
    let report = glyphtween::execute(json!({
        "command":"validate","svg":output["svg"],"frames":13,"fields":["valid"]
    }))
    .unwrap();
    assert_eq!(report, json!({"ok":true,"version":1,"valid":true}));
    let fixed = glyphtween::execute(json!({
        "command":"fix","from":request["from"],"to":request["to"],"fields":["warnings"]
    }))
    .unwrap();
    assert_eq!(
        fixed,
        json!({"ok":true,"version":1,"warnings":output["warnings"]})
    );
    let source = include_str!("../examples/horizon.svg");
    let imported = glyphtween::execute(json!({
        "command":"import","source":source,"fields":["warnings"]
    }))
    .unwrap();
    assert_eq!(imported, json!({"ok":true,"version":1,"warnings":[]}));
}

#[test]
fn field_errors_are_isolated_and_focused_schema_matches_full_schema() {
    let dir = tempfile::tempdir().unwrap();
    let mut tasks: Vec<_> = [
        json!(null),
        json!("paths"),
        json!([]),
        json!(["paths", "paths"]),
        json!(["unknown"]),
        json!([42]),
        json!(["paths"]),
    ]
    .into_iter()
    .map(|keys| json!({"command":"inspect","svg":PLAY,"fields":keys}))
    .collect();
    tasks.insert(
        0,
        json!({"command":"check","from":PLAY,"to":PAUSE,"fields":["paths"]}),
    );
    let out = cli(
        &dir,
        &["batch", "--jobs", "2"],
        &json!(tasks).to_string(),
        3,
    );
    let batch: Value = serde_json::from_str(&out).unwrap();
    let results = batch["results"].as_array().unwrap();
    assert!(results[..7].iter().all(|r| r["code"] == "INVALID_REQUEST"));
    assert_eq!(results[7], json!({"version":1,"ok":true,"paths":1}));

    let text = cli(&dir, &["schema", "--command", "animate", "--json"], "", 0);
    let focused = glyphtween::command_schema("animate").unwrap();
    let full = glyphtween::schema();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), focused);
    assert_eq!(focused["oneOf"].as_array().unwrap().len(), 1);
    assert!(
        full["oneOf"]
            .as_array()
            .unwrap()
            .contains(&focused["oneOf"][0])
    );
    assert!(text.len() * 2 < full.to_string().len());
    let err = cli(&dir, &["schema", "--command", "unknown"], "", 2);
    assert_eq!(
        serde_json::from_str::<Value>(&err).unwrap()["code"],
        "INVALID_REQUEST"
    );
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
    let import = json!({"command":"import","source":include_str!("../examples/needle.xml"),"fields":["project"]});
    let edit = json!({"command":"edit","svg":TRIANGLE,"ops":serde_json::from_str::<Value>(include_str!("../docs/edit.json")).unwrap(),"fields":["edits","paths"]});
    let request = json!({"command":"animate","from":PLAY,"to":PAUSE,"fields":["svg"]});
    let guided = guided_request();
    let sequence = sequence_request();
    let timeline = timeline_request();
    let score = score_request();
    let boolean = json!({"command":"boolean","svg":LENSES,"operation":"subtract"});
    let outline = json!({"command":"outline","svg":ROUTE});
    let web = web_request();
    let channels = channels_request();
    let states = guided_states_request();
    let capabilities = json!({"command":"capabilities"});
    let describe = json!({"command":"describe","project":channels["project"]});
    let preflight = json!({"command":"preflight","format":"avd","project":channels["project"]});
    let messages = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}
        }}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
            "name":"glyphtween","arguments":request
        }}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{
            "name":"glyphtween","arguments":edit
        }}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{
            "name":"glyphtween","arguments":import
        }}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{
            "name":"glyphtween","arguments":guided
        }}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{
            "name":"glyphtween","arguments":sequence
        }}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{
            "name":"glyphtween","arguments":timeline
        }}),
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{
            "name":"glyphtween","arguments":score
        }}),
        json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{
            "name":"glyphtween","arguments":boolean
        }}),
        json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{
            "name":"glyphtween","arguments":outline
        }}),
        json!({"jsonrpc":"2.0","id":12,"method":"tools/call","params":{
            "name":"glyphtween","arguments":web
        }}),
        json!({"jsonrpc":"2.0","id":13,"method":"tools/call","params":{
            "name":"glyphtween","arguments":channels
        }}),
        json!({"jsonrpc":"2.0","id":14,"method":"tools/call","params":{
            "name":"glyphtween","arguments":states
        }}),
        json!({"jsonrpc":"2.0","id":15,"method":"tools/call","params":{
            "name":"glyphtween","arguments":capabilities
        }}),
        json!({"jsonrpc":"2.0","id":16,"method":"tools/call","params":{
            "name":"glyphtween","arguments":describe
        }}),
        json!({"jsonrpc":"2.0","id":17,"method":"tools/call","params":{
            "name":"glyphtween","arguments":preflight
        }}),
    ];
    let input = messages.map(|m| m.to_string()).join("\n") + "\n";
    let output = cli(&dir, &["mcp"], &input, 0);
    let replies: Vec<Value> = output
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), 17);
    for (i, response) in replies.iter().enumerate() {
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], i + 1);
        assert!(response["result"].is_object(), "{response}");
    }
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(
        replies[0]["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "glyphtween");
    assert_eq!(tools[0]["inputSchema"]["type"], "object");
    let text = replies[2]["result"]["content"][0]["text"].as_str().unwrap();
    let result: Value = serde_json::from_str(text).unwrap();
    assert!(result["svg"].is_string() && result.get("project").is_none());
    assert_eq!(result, run(&dir, request, 0));
    let text = replies[3]["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(text).unwrap(),
        run(&dir, edit, 0)
    );
    let text = replies[4]["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(text).unwrap(),
        run(&dir, import, 0)
    );
    for (reply, request) in replies[5..].iter().zip([
        guided,
        sequence,
        timeline,
        score,
        boolean,
        outline,
        web,
        channels,
        states,
        capabilities,
        describe,
        preflight,
    ]) {
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            run(&dir, request, 0)
        );
    }
}

#[test]
fn import_batch_accepts_both_xml_formats_but_never_opens_paths() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("needle.xml"),
        include_str!("../examples/needle.xml"),
    )
    .unwrap();
    let requests = json!([
        {"command":"import","source":include_str!("../examples/horizon.svg"),"fields":["warnings"]},
        {"command":"import","source":"needle.xml"},
        {"command":"import","source":include_str!("../examples/needle.xml"),"fields":["project"]}
    ]);
    let out = cli(
        &dir,
        &["batch", "-", "--jobs", "3"],
        &requests.to_string(),
        3,
    );
    let response: Value = serde_json::from_str(&out).unwrap();
    let results = &response["results"];
    assert_eq!(results[0], json!({"ok":true,"version":1,"warnings":[]}));
    assert_eq!(results[1]["code"], "INVALID_XML");
    assert_eq!(results[2]["project"]["tracks"][1]["id"], "compass");
    assert!(results[2].get("warnings").is_none());
}

#[test]
fn edit_recipe_runs_in_parallel_batches_with_independent_failures() {
    let ops: Value = serde_json::from_str(include_str!("../docs/edit.json")).unwrap();
    let request = json!({"command":"edit","svg":TRIANGLE,"ops":ops,"fields":["edits","paths"]});
    let bad = json!({"command":"edit","svg":PLAY,"ops":[{"op":"merge"}]});
    let inspect = json!({"command":"points","svg":PLAY,"subpath":2,"fields":["segments"]});
    let items = json!([request, bad, inspect]);
    let dir = tempfile::tempdir().unwrap();
    let output = cli(&dir, &["batch", "-", "--jobs", "3"], &items.to_string(), 3);
    let response: Value = serde_json::from_str(&output).unwrap();
    let results = &response["results"];
    assert_eq!(
        results[0],
        json!({"version":1,"ok":true,"edits":5,"paths":2})
    );
    assert_eq!(results[1]["command"], 1);
    assert_eq!(results[2], json!({"version":1,"ok":true,"segments":4}));
}

const ALIGN: &str = include_str!("../docs/align.json");

fn guided_request() -> Value {
    let rules: Value = serde_json::from_str(ALIGN).unwrap();
    json!({"command":"fix","from":PLAY,"to":PAUSE,"align":rules})
}

fn sequence_request() -> Value {
    json!({"command":"animate","keyframes":[TRIANGLE,PAUSE,TRIANGLE],"auto":true,"fields":["project"]})
}

#[test]
fn alignment_rules_work_from_files_inline_stdin_and_batch() {
    let dir = tempfile::tempdir().unwrap();
    let read = |path: &str| fs::read_to_string(dir.path().join(path)).unwrap();
    for (name, data) in [
        ("a.svg", PLAY),
        ("b.svg", PAUSE),
        ("c.svg", TRIANGLE),
        ("rules.json", ALIGN),
    ] {
        fs::write(dir.path().join(name), data).unwrap();
    }
    cli(
        &dir,
        &[
            "fix",
            "a.svg",
            "b.svg",
            "--align",
            "rules.json",
            "--output-dir",
            "out",
        ],
        "",
        0,
    );
    let guided = run(&dir, guided_request(), 0);
    assert_eq!(guided["to"], read("out/to.svg"));
    cli(
        &dir,
        &["morph", "a.svg", "b.svg", "--align", ALIGN, "-o", "m.svg"],
        "",
        0,
    );
    cli(
        &dir,
        &[
            "animate",
            "a.svg",
            "b.svg",
            "--auto",
            "--align",
            "-",
            "-o",
            "a-out.svg",
        ],
        ALIGN,
        0,
    );
    for file in ["a-out.svg", "m.svg"] {
        let svg = read(file);
        let doc = roxmltree::Document::parse(&svg).unwrap();
        let data = doc
            .descendants()
            .find_map(|n| n.attribute("values").or_else(|| n.attribute("to")))
            .unwrap();
        let endpoint = read("out/to.svg");
        let target = roxmltree::Document::parse(&endpoint).unwrap();
        assert_eq!(
            data.split(';').next_back(),
            target.descendants().find_map(|n| n.attribute("d"))
        );
    }
    cli(
        &dir,
        &[
            "animate",
            "c.svg",
            "b.svg",
            "c.svg",
            "--auto",
            "--project",
            "motion.json",
        ],
        "",
        0,
    );
    let sequence = run(&dir, sequence_request(), 0);
    assert_eq!(
        sequence["project"],
        serde_json::from_str::<Value>(&read("motion.json")).unwrap()
    );
    let mut invalid = sequence_request();
    invalid["align"] = guided_request()["align"].clone();
    let items = json!([guided_request(), invalid, sequence_request()]);
    let batch = cli(&dir, &["batch", "-", "--jobs", "3"], &items.to_string(), 3);
    let response: Value = serde_json::from_str(&batch).unwrap();
    assert_eq!(response["results"][0], guided);
    assert_eq!(response["results"][1]["code"], "INVALID_REQUEST");
    assert_eq!(response["results"][2], sequence);
}

#[test]
fn invalid_rules_are_never_ignored_and_preserve_destinations() {
    let dir = tempfile::tempdir().unwrap();
    for (name, data) in [("a.svg", PLAY), ("b.svg", PAUSE), ("output.svg", "keep")] {
        fs::write(dir.path().join(name), data).unwrap();
    }
    cli(
        &dir,
        &[
            "animate",
            "a.svg",
            "b.svg",
            "--align",
            ALIGN,
            "-o",
            "output.svg",
            "--force",
        ],
        "",
        2,
    );
    cli(
        &dir,
        &[
            "morph",
            "a.svg",
            "b.svg",
            "--align",
            r#"[{"pins":[[1,1,999]]}]"#,
            "-o",
            "output.svg",
            "--force",
        ],
        "",
        2,
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("output.svg")).unwrap(),
        "keep"
    );
    for bad in [
        json!([]),
        json!([{}]),
        json!([{"pins":[[1,1]]}]),
        json!([{"path":2,"subpaths":[1]}]),
        json!([{"subpaths":[1,2],"typo":1}]),
        json!([{"pins":[[1,1,1]]},{"path":1,"subpaths":[1,2]}]),
    ] {
        let mut req = guided_request();
        req["align"] = bad;
        assert_eq!(
            glyphtween::execute(req).unwrap_err().code,
            "INVALID_ALIGNMENT"
        );
    }
}

const TRACKS: &str = include_str!("../docs/two-tracks.json");
const RETIME: &str = include_str!("../docs/retime.json");
fn timeline_request() -> Value {
    let project: Value = serde_json::from_str(TRACKS).unwrap();
    let ops: Value = serde_json::from_str(RETIME).unwrap();
    json!({"command":"timeline","project":project,"ops":ops,"fields":["tracks","edits"]})
}

#[test]
fn timeline_recipes_are_atomic_compact_and_available_in_parallel_batches() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("input.json");
    let output = dir.path().join("out.json");
    fs::write(&source, TRACKS).unwrap();
    let args = [
        "timeline",
        "input.json",
        "--ops",
        "-",
        "-o",
        "out.json",
        "--json",
        "--force",
    ];
    let result: Value = serde_json::from_str(&cli(&dir, &args, RETIME, 0)).unwrap();
    assert_eq!(
        result,
        json!({"version":1,"ok":true,"output":"out.json","tracks":2,"edits":3})
    );
    let data = fs::read_to_string(&output).unwrap();
    assert_eq!(data.lines().count(), 1);
    let parsed: Value = serde_json::from_str(&data).unwrap();
    assert_eq!(parsed["duration_ms"], 1500);
    assert_eq!(parsed["tracks"][1]["start_ms"], 150);
    assert_eq!(parsed["tracks"][0]["keyframes"][1]["at"], 0.4);
    let summary = timeline_request();
    let mut full = summary.clone();
    full.as_object_mut().unwrap().remove("fields");
    let mut invalid = summary.clone();
    invalid["ops"][1]["start_ms"] = json!(2000);
    let batch = json!([summary, invalid, full]);
    let response: Value = serde_json::from_str(&cli(
        &dir,
        &["batch", "-", "--jobs", "3"],
        &batch.to_string(),
        3,
    ))
    .unwrap();
    let items = &response["results"];
    assert_eq!(
        items[0],
        json!({"version":1,"ok":true,"tracks":2,"edits":3})
    );
    assert_eq!(items[1]["command"], 2);
    assert_eq!(items[2]["project"], parsed);
    cli(&dir, &args, &invalid["ops"].to_string(), 2);
    assert_eq!(fs::read_to_string(&output).unwrap(), data);
    assert_eq!(fs::read_to_string(source).unwrap(), TRACKS);
}

fn score_request() -> Value {
    let project: Value = serde_json::from_str(include_str!("../docs/twist.json")).unwrap();
    json!({"command":"score","project":project,"retries":4,"fields":["score","repaired","attempts"]})
}

#[test]
fn styled_geometry_and_archives_are_consistent_across_interfaces() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir().unwrap();
    let web = web_request();
    let zip = json!({"format":"zip","command":"export","project":web["project"]});
    let jobs = json!([{"command":"boolean","svg":LENSES,"operation":"subtract"},
        {"command":"outline","svg":ROUTE},web,zip]);
    fs::write(dir.path().join("input.json"), web["project"].to_string()).unwrap();
    fs::write(dir.path().join("lenses.svg"), LENSES).unwrap();
    fs::write(dir.path().join("route.svg"), ROUTE).unwrap();
    let batch: Value = serde_json::from_str(&cli(
        &dir,
        &["batch", "-", "--jobs", "3"],
        &jobs.to_string(),
        0,
    ))
    .unwrap();
    for (i, (mut args, filename)) in [
        (
            vec![
                "boolean",
                "lenses.svg",
                "--operation",
                "subtract",
                "-o",
                "lens.svg",
            ],
            "lens.svg",
        ),
        (
            vec!["outline", "route.svg", "-o", "filled.svg"],
            "filled.svg",
        ),
        (
            vec![
                "export",
                "web.zip",
                "--project",
                "input.json",
                "--format",
                "web",
                "--fps",
                "30",
            ],
            "web.zip",
        ),
        (
            vec![
                "export",
                "frames.zip",
                "--project",
                "input.json",
                "--format",
                "zip",
            ],
            "frames.zip",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        args.push("--json");
        let report: Value = serde_json::from_str(&cli(&dir, &args, "", 0)).unwrap();
        assert_eq!(report["output"], filename);
        let expected = glyphtween::execute(jobs[i].clone()).unwrap();
        assert_eq!(batch["results"][i], expected);
        let bytes = if filename.ends_with(".zip") {
            STANDARD
                .decode(expected["zip_base64"].as_str().unwrap())
                .unwrap()
        } else {
            expected["svg"].as_str().unwrap().as_bytes().to_owned()
        };
        assert_eq!(fs::read(dir.path().join(filename)).unwrap(), bytes);
        assert!(cli(&dir, &args, "", 4).contains("OUTPUT_EXISTS"));
    }
    let out = dir.path().join("lens.svg");
    let original = fs::read(&out).unwrap();
    for args in [
        vec![
            "boolean",
            "lenses.svg",
            "--operation",
            "bad",
            "-o",
            "lens.svg",
            "--json",
            "--force",
        ],
        vec![
            "export",
            "lens.svg",
            "--project",
            "input.json",
            "--format",
            "web",
            "--fps",
            "0",
            "--json",
            "--force",
        ],
        vec![
            "export",
            "lens.svg",
            "--project",
            "input.json",
            "--format",
            "sheet",
            "--frames",
            "3",
            "--fps",
            "60",
            "--json",
            "--force",
        ],
    ] {
        let error: Value = serde_json::from_str(&cli(&dir, &args, "", 2)).unwrap();
        assert_eq!(error["ok"], false);
        assert_eq!(fs::read(&out).unwrap(), original);
    }
}

#[test]
fn fps_uses_real_ticks_with_a_short_final_interval() {
    let mut project = score_request()["project"].take();
    project["duration_ms"] = 350.into();
    project["delay_ms"] = 250.into();
    let mut job = json!({"command":"export","project":project,"format":"svg-frames","fps":10});
    let result = glyphtween::execute(job.clone()).unwrap();
    let frames = result["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 5);
    for (i, t) in [0., 100. / 350., 200. / 350., 300. / 350., 1.]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            frames[i],
            glyphtween::execute(json!({"command":"frame","project":project,"at":t})).unwrap()["svg"]
        );
    }
    job["frames"] = 3.into();
    assert!(glyphtween::execute(job).is_err());
    for (duration, ok) in [(10000, true), (10001, false)] {
        project["duration_ms"] = duration.into();
        let output = glyphtween::execute(
            json!({"command":"export","project":project,"format":"sheet","fps":120}),
        );
        assert_eq!(output.is_ok(), ok);
    }
}

fn sample(project: &Value) -> Value {
    glyphtween::execute(
        json!({"command":"export","format":"png-frames","frames":3,"size":64,"project":project}),
    )
    .unwrap()["frames"]
        .take()
}

#[test]
fn score_realigns_a_collapsing_morph_and_keeps_both_endpoints() {
    let dir = tempfile::tempdir().unwrap();
    let req = score_request();
    let original = &req["project"];
    let result = run(&dir, json!({"command":"score","project":original}), 0);
    assert_eq!(result["score"], 92);
    assert_eq!(result["findings"][0]["frame"], 7);
    assert_eq!(result["findings"][0]["code"], "UNEXPECTED_EMPTY");
    assert!(result.get("project").is_none());
    let mut expanded = req.clone();
    expanded["fields"] = json!(["score", "original_score", "project", "repaired", "selected"]);
    let fixed = glyphtween::execute(expanded).unwrap();
    assert_eq!(fixed["valid"], true);
    assert_eq!(fixed["selected"], 1);
    assert_eq!(fixed["original_score"], result["score"]);
    assert_eq!(fixed["score"], 100);
    let before = sample(original);
    let after = sample(&fixed["project"]);
    assert_eq!((&after[0], &after[2]), (&before[0], &before[2]));
    assert_ne!(before[1], after[1]);
    let compact = run(&dir, req.clone(), 0);
    assert_eq!(compact, glyphtween::execute(req.clone()).unwrap());
    assert_eq!(compact["repaired"], true);
    assert!(compact.get("project").is_none() && compact.get("findings").is_none());
    let jobs = json!([req,{"command":"score","svg":PLAY,"retries":1},req]);
    fs::write(dir.path().join("batch.json"), jobs.to_string()).unwrap();
    let batch: Value =
        serde_json::from_str(&cli(&dir, &["batch", "batch.json", "--jobs", "2"], "", 3)).unwrap();
    assert_eq!(batch["results"][0], compact);
    assert_eq!(batch["results"][1]["ok"], false);
    assert_eq!(batch["results"][2], compact);
}

#[test]
fn reference_blocks_a_regression_and_output_requires_an_improvement() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir().unwrap();
    let mut req = score_request();
    let input = req["project"].clone();
    let reference = &sample(&input)[1];
    req["reference_png"] = reference.clone();
    req["fields"] = json!([
        "score",
        "reference_error",
        "attempts",
        "repaired",
        "project"
    ]);
    let result = glyphtween::execute(req).unwrap();
    assert_eq!(result["repaired"], false);
    assert_eq!(result["project"], input);
    assert_eq!(result["reference_error"], 0.0);
    assert!(!result["attempts"].as_array().unwrap().is_empty());
    let path = dir.path().join("fixed.json");
    fs::write(dir.path().join("input.json"), input.to_string()).unwrap();
    fs::write(
        dir.path().join("mid.png"),
        STANDARD.decode(reference.as_str().unwrap()).unwrap(),
    )
    .unwrap();
    fs::write(&path, "keep").unwrap();
    let mut args = vec![
        "score",
        "input.json",
        "--retries",
        "4",
        "-o",
        "fixed.json",
        "--summary",
        "--json",
    ];
    assert!(cli(&dir, &args, "", 4).contains("OUTPUT_EXISTS"));
    args.push("--force");
    args.extend(["--reference", "mid.png", "--at", "0.5"]);
    let text = cli(&dir, &args, "", 0);
    assert!(
        !text.contains("findings\":[") && !text.contains("project") && !text.contains("output")
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "keep");
    args.truncate(args.len() - 4);
    let response: Value = serde_json::from_str(&cli(&dir, &args, "", 0)).unwrap();
    assert_eq!(response["output"], "fixed.json");
    let fixed: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        glyphtween::execute(json!({"command":"score","project":fixed})).unwrap()["score"],
        100
    );
}

#[test]
fn scoring_rejects_bad_options_and_oversized_references_even_with_fields() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let input = &score_request()["project"];
    let reference = &sample(input)[1];
    let mut bytes = STANDARD.decode(reference.as_str().unwrap()).unwrap();
    bytes[16..24].fill(255);
    for options in [
        json!({"reference_png":"bad"}),
        json!({"reference_png":STANDARD.encode(bytes)}),
        json!({"reference_png":reference,"size":16}),
        json!({"reference_png":reference,"at":2}),
        json!({"at":0.1}),
        json!({"retries":5}),
        json!({"size":1024,"frames":120,"retries":1}),
        json!({"svg":PLAY}),
        json!({"frames":1}),
    ] {
        let mut req = json!({"command":"score","project":input,"fields":["score"]});
        req.as_object_mut()
            .unwrap()
            .extend(options.as_object().unwrap().clone());
        assert!(glyphtween::execute(req).is_err(), "{options}");
    }
}

#[test]
fn score_accepts_legacy_native_projects_and_exported_svg_but_only_repairs_timelines() {
    let old = json!({"version":1,"duration_ms":300,"from":PLAY,"to":PAUSE});
    let svg =
        glyphtween::execute(json!({"command":"export","project":old,"format":"svg"})).unwrap();
    let result = glyphtween::execute(json!({"command":"score","project":old})).unwrap();
    assert_eq!(
        result,
        glyphtween::execute(json!({"command":"score","svg":svg["svg"]})).unwrap()
    );
    assert_eq!(
        glyphtween::execute(json!({"command":"score","project":old,"retries":1}))
            .unwrap_err()
            .code,
        "PROJECT_VERSION"
    );
    assert!(
        glyphtween::execute(json!({"command":"score","svg":PLAY,"fields":["project"]})).is_err()
    );
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_operations_match_library() {
    let project: Value = serde_json::from_str(include_str!("../docs/trace.json")).unwrap();
    let ops = [
        json!({"command":"capabilities","fields":["edit_ops"]}),
        json!({"command":"edit","svg":PLAY,"ops":[{"op":"fit","points":[[2,3],[6,9],[14,12]],"tolerance":0.1}]}),
        json!({"command":"export","project":project,"format":"avd","strict_fidelity":true}),
        json!({"command": "describe", "project": project, "track": "mark", "channel": "trim_end"}),
        json!({"command": "measure", "svg": PLAY, "nearest": [1, 2]}),
        json!({"command":"points","project":project,"track":"mark","index":2,"fields":["anchors"]}),
        json!({"command":"preflight","project":project,"format":"svg","strict_fidelity":true}),
        json!({"command":"timeline","project":project,"suggest":true,"ops":[
            {"op":"edit_paths","track":"mark","index":1,"ops":[{"op":"insert","segment":2,"at":0.4}]}
        ]}),
        json!({"command":"timeline","project":project,"fields":["changes"],"ops":[
            {"op":"set_opacity","keys":[{"at":0,"value":0.5},{"at":1,"value":1}]}
        ]}),
        json!({"command":"measure","project":project,"track":"mark","at":0.65,"nearest":[12,12]}),
        json!({"command":"timeline","project":project,"dry_run":true,
            "ops":serde_json::from_str::<Value>(include_str!("../docs/edit-key.json")).unwrap()}),
        json!({"command":"timeline","project":project,"fields":["changes"],
            "ops":[{"op":"import_tracks","source":TRIANGLE,"prefix":"demo"}]}),
        json!({"command": "preflight", "project": project, "fidelity": true}),
        json!({"command": "validate", "project": project, "key_aware": true, "frames": 3}),
    ];
    let mut input = vec![
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }
        })
        .to_string(),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
    ];
    input.extend(ops.iter().enumerate().map(|(i, arguments)| {
        json!({
            "jsonrpc": "2.0",
            "id": i + 2,
            "method": "tools/call",
            "params": {"name": "glyphtween", "arguments": arguments}
        })
        .to_string()
    }));
    let mut payload = input.join("\n");
    payload.push('\n');
    let dir = tempfile::tempdir().unwrap();
    let responses: Vec<Value> = cli(&dir, &["mcp"], &payload, 0)
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect();
    assert_eq!(responses.len(), ops.len() + 1);
    assert_eq!(responses[0]["id"], json!(1));
    assert!(responses[0].get("error").is_none());
    for (i, op) in ops.into_iter().enumerate() {
        let response = &responses[i + 1];
        assert_eq!(response["id"], json!(i + 2));
        assert_eq!(response["result"]["isError"], false);
        let actual: Value =
            serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(actual, glyphtween::execute(op).unwrap());
    }
}
