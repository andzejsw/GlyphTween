use glyphtween::{command_schema, execute};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

fn svg(paths: &[&str]) -> String {
    let body: String = paths
        .iter()
        .map(|d| format!(r#"<path fill="none" stroke="red" d="{d}"/>"#))
        .collect();
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{body}</svg>"#)
}

fn anchors(image: &Value, subpath: usize) -> Vec<[f64; 2]> {
    let out = execute(json!({"command":"points","svg":image,"subpath":subpath})).unwrap();
    out["anchors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| serde_json::from_value(p["xy"].clone()).unwrap())
        .collect()
}

fn request(frames: &[&str], states: Value) -> Value {
    json!({"command":"animate","keyframes":frames,"auto":true,"states":states})
}

#[test]
fn closed_pins_share_one_grid_across_shifts_holds_and_a_loop() {
    let a = svg(&["M1 1 H20 V20 H1 Z"]);
    let b = svg(&["M2 2 H18 V18 H2 Z"]);
    let c = svg(&["M12 3 H20 V10 V17 H4 V3 Z"]);
    let mut r = request(
        &[&a, &b, &b, &c, &a],
        json!([
            {"input":4,"align":[{"pins":[[1,2,2],[1,3,4],[1,4,5],[1,1,6]]}]},
            {"input":3,"align":[{"pins":[[1,4,2],[1,2,3],[1,3,1]]}]}
        ]),
    );
    r["loop"] = json!(true);
    let out = execute(r.clone()).unwrap();
    assert_eq!(out, execute(r).unwrap());
    let keys = &out["project"]["tracks"][0]["keyframes"];
    assert_eq!(keys.as_array().unwrap().len(), 5);
    for (a, b) in [(0, 4), (1, 2)] {
        assert_eq!(keys[a]["svg"], keys[b]["svg"]);
        assert_eq!(keys[a]["pose"], keys[b]["pose"]);
    }
    let p = anchors(&keys[0]["svg"], 1);
    let q = anchors(&keys[1]["svg"], 1);
    let v = anchors(&keys[3]["svg"], 1);
    assert_eq!(p[0], [1., 1.]);
    assert!(p.len() > 4);
    for (x, y, z) in [
        ([20., 1.], [18., 18.], [20., 3.]),
        ([20., 20.], [2., 2.], [20., 17.]),
        ([1., 20.], [18., 2.], [4., 17.]),
    ] {
        let i = p.iter().position(|&point| point == x).unwrap();
        assert_eq!((q[i], v[i]), (y, z));
    }
    for field in ["project", "svg"] {
        let sample = |at: f64| {
            let frame = execute(json!({"command":"frame",field:out[field],"at":at})).unwrap();
            anchors(&frame["svg"], 1)
        };
        assert_eq!(sample(0.), p);
        assert_eq!(sample(0.375), q);
        assert_eq!(sample(0.75), v);
        assert_eq!(sample(1.), p);
        let i = p.iter().position(|&point| point == [20., 1.]).unwrap();
        assert_eq!(sample(0.125)[i], [19., 9.5]);
        assert_eq!(sample(0.625)[i], [19., 10.5]);
    }
}

#[test]
fn path_numbers_survive_an_inserted_track_and_compound_reversal() {
    let a = svg(&["M1 6 H8 M1 9 H8", "M1 18 H8"]);
    let b = svg(&["M1 2 H8", "M1 6 H8 M1 9 H8", "M1 18 H8"]);
    let c = svg(&["M4 20 H9", "M3 9 H8 M4 8 H5 V9 H12"]);
    let rules = json!([{"input":3,"map":[2,1],"align":[
        {"path":1,"subpaths":[2,1],"pins":[[1,1,4],[2,1,1]]},
        {"path":2,"pins":[[1,1,2]]}
    ]}]);
    let out = execute(request(&[&a, &b, &c, &a], rules)).unwrap();
    let tracks = &out["project"]["tracks"];
    assert_eq!(tracks.as_array().unwrap().len(), 3);
    assert_eq!(tracks[0]["keyframes"][2]["pose"]["opacity"], 0.);
    let compound = &tracks[1]["keyframes"][2]["svg"];
    assert_eq!(anchors(compound, 1)[0], [12., 9.]);
    assert_eq!(anchors(compound, 2)[0], [3., 9.]);
    assert_eq!(anchors(&tracks[2]["keyframes"][2]["svg"], 1)[0], [9., 20.]);
    for track in tracks.as_array().unwrap() {
        let keys = &track["keyframes"];
        assert_eq!(keys[0]["svg"], keys[3]["svg"]);
        assert_eq!(keys[0]["pose"], keys[3]["pose"]);
    }
}

#[test]
fn repeats_merge_compatible_rules_and_preserve_diagnostic_locations() {
    let a = svg(&["M1 1 H12", "M1 6 H8 H10 H12"]);
    let b = svg(&["M1 2 H12", "M2 8 H4 H10 H12"]);
    let mut r = request(
        &[&a, &b, &b],
        json!([
            {"input":2,"align":[{"path":1,"pins":[[1,1,2]]}]},
            {"input":3,"align":[{"path":1,"pins":[[1,1,2],[1,2,1]]},{"path":2,"pins":[[1,1,4]]}]}
        ]),
    );
    let out = execute(r.clone()).unwrap();
    let tracks = &out["project"]["tracks"];
    for (i, p) in [[12., 2.], [12., 8.]].into_iter().enumerate() {
        let keys = &tracks[i]["keyframes"];
        assert_eq!(keys[1]["svg"], keys[2]["svg"]);
        assert_eq!(anchors(&keys[1]["svg"], 1)[0], p);
    }
    r["states"][1]["align"][0]["pins"] = json!([[1, 1, 1]]);
    let e = execute(r.clone()).unwrap_err();
    assert_eq!(e.path, Some(1));
    assert!(
        e.hint.contains("Input 3") && e.hint.contains("target point 1"),
        "{e:?}"
    );
    r["states"][1]["align"][0]["pins"] = json!([[1, 1, 2], [1, 1, 2]]);
    assert_eq!(execute(r.clone()).unwrap_err().code, "INVALID_PIN");
    r["states"][1]["align"] = json!([{"path":2,"pins":[[1,1,4]]}]);
    r["states"][0]["align"][0]["pins"] = json!([[1, 1, 99]]);
    let e = execute(r).unwrap_err();
    assert_eq!(e.path, Some(1));
    assert!(
        e.hint.contains("Input 2") && e.hint.contains("target point 99"),
        "{e:?}"
    );
}

#[test]
fn diagnostics_identify_input_path_and_conflicting_points() {
    let a = svg(&["M1 1 H12", "M1 6 H8 H10 H12"]);
    let b = svg(&["M1 2 H12", "M2 8 H4 H10 H12"]);
    let c = svg(&["M1 3 H12", "M3 9 H6 H10 H12"]);
    for (pins, x, y) in [
        (json!([[1, 2, 2], [1, 2, 3]]), 2, 3),
        (json!([[1, 2, 2], [1, 3, 2]]), 3, 2),
        (json!([[1, 1, 3]]), 1, 3),
        (json!([[1, 4, 99]]), 4, 99),
        (json!([[1, 1, 1], [1, 2, 3], [1, 3, 2]]), 3, 2),
    ] {
        let e = execute(request(
            &[&a, &b, &c],
            json!([{"input":3,"align":[{"path":2,"pins":pins}]}]),
        ))
        .unwrap_err();
        assert_eq!(e.code, "INVALID_PIN");
        assert_eq!(e.path, Some(2));
        assert!(
            e.hint.contains("Input 3")
                && e.hint
                    .contains(&format!("source point {x} to target point {y}")),
            "{e:?}"
        );
    }
    for last in [&a, &b] {
        let e = execute(request(
            &[&a, &b, last],
            json!([
                {"input":2,"align":[{"pins":[[1,1,1]]}]},
                {"input":3,"align":[{"pins":[[1,1,2]]}]}
            ]),
        ))
        .unwrap_err();
        assert_eq!((e.code, e.path), ("INVALID_PIN", Some(1)));
        assert!(
            e.hint.contains("Input 3") && e.hint.contains("point 2"),
            "{e:?}"
        );
    }
}

#[test]
fn invalid_rules_are_never_ignored() {
    let a = svg(&["M1 1 H12"]);
    let b = svg(&["M2 2 H15"]);
    for states in [
        Value::Null,
        json!([]),
        json!([{}]),
        json!([{"input":2}]),
        json!([{"input":2,"map":[1],"extra":1}]),
        json!([{"input":1,"map":[1]}]),
        json!([{"input":4,"map":[1]}]),
        json!([{"input":2,"map":[1]},{"input":2,"map":[1]}]),
        json!([{"input":2,"align":null}]),
        json!([{"input":2,"align":[{"input":3,"pins":[[1,1,1]]}]}]),
        json!([{"input":2,"align":[{"path":2,"pins":[[1,1,1]]}]}]),
        json!([{"input":2,"map":[1,1]}]),
        json!([{"input":2,"map":[1,2]}]),
        json!([{"input":2,"align":[{"subpaths":[2]}]}]),
        json!([{"input":3,"align":[{"pins":[[1,4,4]]}]}]),
    ] {
        let mut r = request(&[&a, &b, &a], states);
        r["fields"] = json!(["warnings"]);
        assert_eq!(execute(r.clone()).unwrap_err().exit, 2, "{r}");
    }
    let states = json!([{"input":2,"map":[1]}]);
    let mut r = request(&[&a, &b, &a], states.clone());
    r["auto"] = json!(false);
    assert_eq!(execute(r).unwrap_err().code, "INVALID_REQUEST");
    assert_eq!(
        execute(request(&[&a, &b], states)).unwrap_err().code,
        "INVALID_REQUEST"
    );
    let schema = command_schema("animate").unwrap();
    let shape = &schema["oneOf"][0]["properties"]["states"];
    assert_eq!(shape["maxItems"], 255);
    assert_eq!(
        shape["items"]["properties"]["align"]["$ref"],
        "#/$defs/align"
    );
}

#[test]
fn individually_valid_pin_sets_cannot_overflow_the_combined_grid() {
    let a = svg(&["M1 1 H10 H20"]);
    let b = svg(&[&format!("M1 1{} H20", "h0.015 ".repeat(600))]);
    let c = svg(&[&format!("M1 1 H10 {}", "h0.015 ".repeat(600))]);
    let r = request(
        &[&a, &b, &c],
        json!([
            {"input":2,"align":[{"pins":[[1,1,1],[1,2,601],[1,3,602]]}]},
            {"input":3,"align":[{"pins":[[1,1,1],[1,2,2],[1,3,602]]}]}
        ]),
    );
    assert_eq!(execute(r).unwrap_err().code, "ALIGNMENT_LIMIT");
}

#[test]
fn maximum_input_index_and_shared_command_budget() {
    let a = svg(&["M1 1 H5"]);
    let b = svg(&["M4 1 H8"]);
    let mut keys = vec![a.as_str(); 256];
    keys[255] = &b;
    let rules = json!([{"input":256,"align":[{"pins":[[1,1,2]]}]}]);
    let out = execute(request(&keys, rules.clone())).unwrap();
    assert_eq!(
        anchors(&out["project"]["tracks"][0]["keyframes"][255]["svg"], 1)[0],
        [8., 1.]
    );
    let large = svg(&[&format!("M0 0{}", "h0.01 ".repeat(520))]);
    keys[0] = &large;
    assert_eq!(
        execute(request(&keys, rules)).unwrap_err().code,
        "ALIGNMENT_LIMIT"
    );
}

#[test]
fn cli_sources_and_batch_match_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let a = svg(&["M1 1 H8"]);
    let b = svg(&["M3 9 H12"]);
    let rules = json!([{"input":2,"align":[{"pins":[[1,1,2]]}]}]);
    let r = request(&[&a, &b, &a], rules.clone());
    let expected = execute(r.clone()).unwrap();
    for (name, data) in [
        ("a.svg", a),
        ("b.svg", b),
        ("states.json", rules.to_string()),
    ] {
        fs::write(dir.path().join(name), data).unwrap();
    }
    let run = |args: &[&str], input: &str| {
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
        assert!(out.status.success(), "{out:?}");
        out.stdout
    };
    let text = rules.to_string();
    for source in ["states.json", &text, "-"] {
        run(
            &[
                "animate",
                "a.svg",
                "b.svg",
                "a.svg",
                "--auto",
                "--states",
                source,
                "--project",
                "motion.json",
                "--force",
            ],
            if source == "-" { &text } else { "" },
        );
        let actual: Value =
            serde_json::from_slice(&fs::read(dir.path().join("motion.json")).unwrap()).unwrap();
        assert_eq!(actual, expected["project"]);
    }
    let batch: Value =
        serde_json::from_slice(&run(&["batch", "-"], &json!([r]).to_string())).unwrap();
    assert_eq!(batch["results"][0], expected);
}
