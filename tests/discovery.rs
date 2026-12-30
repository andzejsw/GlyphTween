use glyphtween::{execute, project_schema};
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

fn trace() -> Value {
    serde_json::from_str(include_str!("../docs/trace.json")).unwrap()
}
fn cli(args: &[&str], input: &str, success: bool) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    let value: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(result.status.success(), success, "{value}");
    value
}

#[test]
fn discovery_and_project_schema_agree_with_the_installed_interfaces() {
    let info = execute(json!({"command":"capabilities"})).unwrap();
    assert_eq!(info, cli(&["capabilities"], "", true));
    assert_eq!(info["package_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(info["mcp"], cfg!(feature = "mcp"));
    let ops = info["timeline_ops"].as_array().unwrap();
    let focused = glyphtween::command_schema("timeline").unwrap();
    let variants = focused["oneOf"][0]["properties"]["ops"]["items"]["oneOf"]
        .as_array()
        .unwrap();
    assert_eq!(ops.len(), variants.len());
    assert!(
        variants
            .iter()
            .all(|v| ops.contains(&v["properties"]["op"]["const"]))
    );
    for cmd in info["commands"].as_array().unwrap() {
        assert!(glyphtween::command_schema(cmd.as_str().unwrap()).is_ok());
    }
    let schema = project_schema();
    assert_eq!(schema, cli(&["schema", "--project", "--json"], "", true));
    assert_eq!(
        schema,
        execute(json!({"command":"project-schema"})).unwrap()["schema"]
    );
    for version in [1, 2] {
        assert_eq!(
            schema["oneOf"][version - 1]["properties"]["version"]["const"],
            version
        );
    }
    let props = schema["$defs"]["channels"]["properties"]
        .as_object()
        .unwrap();
    assert_eq!(props.len(), info["properties"].as_array().unwrap().len());
    for name in info["properties"].as_array().unwrap() {
        let path = props[name.as_str().unwrap()]["$ref"].as_str().unwrap();
        assert_eq!(schema.pointer(&path[1..]).unwrap()["maxItems"], 256);
    }
    assert_eq!(
        cli(&["schema", "--project", "--command", "score"], "", false)["ok"],
        false
    );
}

#[test]
fn describe_validates_without_returning_artwork() {
    let p = trace();
    let summary = execute(json!({"command":"describe","project":p})).unwrap();
    assert_eq!(summary, cli(&["describe", "-"], &p.to_string(), true));
    assert_eq!(summary["project_version"], 2);
    assert_eq!(summary["tracks"][0]["channels"]["trim_end"], 2);
    assert!(!summary.to_string().contains("svg"));
    let icon = p["tracks"][0]["keyframes"][0]["svg"].clone();
    let v1 = json!({"version":1,"duration_ms":60,"from":icon,"to":icon});
    assert_eq!(
        execute(
            json!({"command":"describe","project":v1,"fields":["project_version","duration_ms"]})
        )
        .unwrap(),
        json!({"ok":true,"version":1,"duration_ms":60,"project_version":1})
    );
    let mut bad = p;
    bad["tracks"][0]["keyframes"][0]["svg"] = json!("not SVG");
    assert!(execute(json!({"command":"describe","project":bad,"fields":["duration_ms"]})).is_err());
}

#[test]
fn describe_selects_authored_keys_without_unrelated_artwork() {
    let mut p = trace();
    let mut other = p["tracks"][0].clone();
    other["id"] = "other".into();
    p["tracks"].as_array_mut().unwrap().push(other);
    let res = cli(
        &["describe", "-", "--track", "mark", "--channel", "trim_end"],
        &p.to_string(),
        true,
    );
    assert_eq!(
        res,
        execute(json!({"command":"describe","project":p,"track":"mark","channel":"trim_end"}))
            .unwrap()
    );
    assert_eq!(res["tracks"].as_array().unwrap().len(), 1);
    let t = &res["tracks"][0];
    assert_eq!(t["channels"], json!({"trim_end":2}));
    assert_eq!(t["channel_keys"], p["tracks"][0]["channels"]["trim_end"]);
    assert!(!res.to_string().contains("svg"));
    let summary = cli(&["describe", "-", "--track", "other"], &p.to_string(), true);
    assert_eq!(
        summary["tracks"][0]["keyframes"][0]["easing"],
        "ease-in-out"
    );
    assert!(!summary.to_string().contains("svg"));
    for opts in [
        json!({"track":"absent"}),
        json!({"track":"mark","channel":"opacity"}),
        json!({"channel":"trim_end"}),
        json!({"track":0}),
    ] {
        let mut r = opts;
        r["command"] = "describe".into();
        r["project"] = p.clone();
        assert!(execute(r).is_err());
    }
}

#[test]
fn timing_notices_follow_the_compiler_and_target() {
    let mut p = trace();
    let report = cli(
        &["preflight", "-", "--format", "svg", "--fidelity"],
        &p.to_string(),
        true,
    );
    assert_eq!(
        report["fidelity"],
        json!([{"track":"mark","properties":{"trim":["SVG_TRIM_GRID"]}}])
    );
    for format in [
        "avd",
        "vector",
        "svg-frames",
        "png-frames",
        "sheet",
        "web",
        "zip",
    ] {
        let response =
            execute(json!({"command":"preflight","project":p,"format":format,"fidelity":true}))
                .unwrap();
        assert_eq!(response["fidelity"], json!([]), "{format}");
    }
    let t = &mut p["tracks"][0];
    t["channels"]["translate_x"][0]["easing"] = "reversed(bounce)".into();
    t["keyframes"][0]["easing"] = "accelerate-decelerate".into();
    let mut hidden = t.clone();
    hidden["id"] = "hidden".into();
    hidden["hidden"] = true.into();
    p["tracks"].as_array_mut().unwrap().push(hidden);
    let res = execute(json!({"command":"preflight","project":p,"fidelity":true})).unwrap();
    assert_eq!(res["fidelity"].as_array().unwrap().len(), 1);
    let props = &res["fidelity"][0]["properties"];
    assert_eq!(props["keyframes"], json!(["COSINE_SPLINES"]));
    assert!(
        props["translate_x"]
            .as_array()
            .unwrap()
            .contains(&json!("BOUNCE_SMOOTHING"))
    );
    assert!(execute(json!({"command":"preflight","project":p,"fidelity":"true"})).is_err());
}

#[test]
fn preflight_uses_the_exporter_and_malformed_requests_still_fail() {
    let mut p = trace();
    for fmt in [
        "svg",
        "avd",
        "vector",
        "web",
        "zip",
        "sheet",
        "png-frames",
        "svg-frames",
    ] {
        let v = execute(json!({"command":"preflight","project":p,"format":fmt})).unwrap();
        assert_eq!(
            v,
            json!({"ok":true,"version":1,"compatible":true,"format":fmt})
        );
    }
    assert!(execute(json!({"command":"preflight","project":p,"format":"avd","frames":5})).is_err());
    p["tracks"][0]["channels"]["scale_x"] = json!([{"at":0,"value":1},{"at":1,"value":1.1}]);
    let e = execute(json!({"command":"export","project":p,"format":"avd"})).unwrap_err();
    let v = cli(&["preflight", "-", "--format", "avd"], &p.to_string(), true);
    assert_eq!(v["compatible"], false);
    assert_eq!(v["diagnostic"]["code"], e.code);
    assert_eq!(v["diagnostic"]["hint"], e.hint);
    let req = json!([{"command":"capabilities","fields":["package_version"]},{"command":"preflight","project":p,"format":"bogus"},{"command":"describe","project":p}]);
    let result = cli(&["batch", "--jobs", "3"], &req.to_string(), false);
    assert_eq!(
        result["results"][0]["package_version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(result["results"][1]["ok"], false);
    assert_eq!(result["results"][2]["ok"], true);
}
