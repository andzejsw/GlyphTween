use glyphtween::{command_schema, execute};
use serde_json::{Value, json};

const SVG: &str = "<svg viewBox='0 0 24 24'><path d='M1 1L4 6'/></svg>";

fn track(id: &str) -> Value {
    json!({"id":id,"keyframes":[
        {"at":0,"svg":SVG},
        {"at":1,"svg":SVG,"pose":{"translate":[8,4]}}
    ]})
}

fn project() -> Value {
    json!({"version":2,"duration_ms":1000,"delay_ms":100,"loop":true,"tracks":[track("a")]})
}

fn request(project: &Value, ops: Value) -> Value {
    json!({"command":"timeline","project":project,"ops":ops})
}

fn edit(ops: Value) -> Value {
    let count = ops.as_array().unwrap().len();
    let mut out = execute(request(&project(), ops)).unwrap();
    assert_eq!(out["edits"], count);
    assert_eq!(
        out["tracks"],
        out["project"]["tracks"].as_array().unwrap().len()
    );
    out["project"].take()
}

#[test]
fn track_edits_resolve_current_ids_and_preserve_hierarchy() {
    let out = edit(json!([
        {"op":"add_track","track":track("b")},
        {"op":"group_track","track":"a","parent":"b"},
        {"op":"duplicate_track","track":"a","new_id":"c"},
        {"op":"reorder_track","track":"c","index":1},
        {"op":"group_track","track":"a","parent":null},
        {"op":"remove_track","track":"a"}
    ]));
    let t = &out["tracks"];
    assert_eq!(t[0]["id"], "c");
    assert_eq!(t[0]["parent"], "b");
    assert_eq!(t[1]["id"], "b");
    // The parent renders first even if the child has a lower list index.
    let frame = execute(json!({"command":"frame","project":out,"at":0.5})).unwrap();
    let xml = roxmltree::Document::parse(frame["svg"].as_str().unwrap()).unwrap();
    let layers: Vec<_> = xml
        .descendants()
        .filter(|n| n.has_tag_name("path"))
        .collect();
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[1].parent().unwrap().parent(), layers[0].parent());
}

#[test]
fn scaling_rounds_shared_boundaries_and_retains_implicit_ends() {
    let out = edit(json!([
        {"op":"set_timing","track":"a","start_ms":1,"duration_ms":3,"reverse":true},
        {"op":"duplicate_track","track":"a","new_id":"b"},
        {"op":"set_timing","track":"b","start_ms":4,"duration_ms":null},
        {"op":"scale_time","factor":1.5}
    ]));
    assert_eq!(out["duration_ms"], 1500);
    assert_eq!(out["delay_ms"], 100);
    assert_eq!(out["loop"], true);
    let t = &out["tracks"];
    assert_eq!(t[0]["start_ms"], 2);
    assert_eq!(t[0]["duration_ms"], 4);
    assert_eq!(t[1]["start_ms"], 6);
    assert!(t[1]["duration_ms"].is_null());
    assert_eq!(t[1]["reverse"], true);
}

#[test]
fn edits_resort_keys_and_copy_complete_blocks_between_and_within_tracks() {
    let out = edit(json!([
        {"op":"add_track","track":track("b")},
        {"op":"add_key","track":"a","key":{"at":0.25,"svg":SVG,"easing":"ease-in"}},
        {"op":"add_key","track":"a","key":{"at":0.125,"svg":SVG}},
        {"op":"set_key","track":"a","index":2,"at":0.375,"pose":{"opacity":0.5}},
        {"op":"copy_keys","track":"a","first":2,"last":3,"to":"b","at":0.5},
        {"op":"copy_keys","track":"b","first":2,"last":3,"to":"b","at":0.125},
        {"op":"remove_key","track":"a","index":2}
    ]));
    let source = &out["tracks"][0]["keyframes"];
    assert_eq!(source[1]["at"], 0.375);
    let keys = &out["tracks"][1]["keyframes"];
    assert_eq!(keys[1]["at"], 0.125);
    assert_eq!(keys[2]["at"], 0.25);
    assert_eq!(keys[3]["at"], 0.5);
    assert_eq!(keys[4]["at"], 0.625);
    assert_eq!(keys[1]["easing"], "ease-in");
    assert_eq!(keys[4]["pose"]["opacity"], 0.5);
}

fn fade() -> Value {
    json!({"op":"property","track":"a","property":"opacity","keys":[
        {"at":0,"value":0},{"at":0.25,"value":1},{"at":1,"value":0.25}
    ]})
}

#[test]
fn independent_linear_channels_share_keys_without_changing_original_motion() {
    let out = edit(json!([
        fade(),
        {"op":"property","track":"a","property":"scale","keys":[
            {"at":0,"value":[1,1]},{"at":0.75,"value":[4,7]},{"at":1,"value":[1,1]}
        ]}
    ]));
    let keys = &out["tracks"][0]["keyframes"];
    assert_eq!(keys.as_array().unwrap().len(), 4);
    assert_eq!(keys[1]["pose"]["translate"], json!([2., 1.]));
    assert_eq!(keys[1]["pose"]["scale"], json!([2., 3.]));
    assert_eq!(keys[2]["pose"]["opacity"], 0.5);
    let frame = execute(json!({"command":"frame","project":out,"at":0.5})).unwrap();
    let svg = frame["svg"].as_str().unwrap();
    for expected in [r#"opacity="0.75""#, "translate(4 2)", "scale(3 5)"] {
        assert!(svg.contains(expected), "{svg}");
    }
}

#[test]
fn property_edits_avoid_lossy_subdivision_using_a_separate_channel() {
    for patch in [
        json!({"easing":"ease-in"}),
        json!({"svg":SVG.replace("L4", "L9")}),
        json!({"pose":{"fill":"#000"}}),
    ] {
        let mut input = project();
        let keys = &mut input["tracks"][0]["keyframes"];
        if patch.get("pose").is_some() {
            keys[1]["pose"]["fill"] = json!("#fff");
        }
        keys[0]
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        let result = execute(request(&input, json!([fade()]))).unwrap();
        let track = &result["project"]["tracks"][0];
        assert_eq!(track["keyframes"], input["tracks"][0]["keyframes"]);
        assert_eq!(track["channels"]["opacity"], fade()["keys"]);
    }
}

#[test]
fn invalid_edits_report_one_based_operation_numbers() {
    for bad in [
        json!({"op":"remove_track","track":"a","unused":true}),
        json!({"op":"add_track","track":track("a")}),
        json!({"op":"group_track","track":"a","parent":"a"}),
        json!({"op":"group_track","track":"a","parent":"missing"}),
        json!({"op":"reorder_track","track":"a","index":0}),
        json!({"op":"remove_key","track":"a","index":1}),
        json!({"op":"set_key","track":"a","index":1}),
        json!({"op":"set_timing","track":"a","duration_ms":1001}),
        json!({"op":"scale_time","factor":1e20}),
        json!({"op":"add_key","track":"a","key":{"at":0.5,"svg":SVG,"typo":1}}),
        json!({"op":"copy_keys","track":"a","first":1,"last":2,"to":"a","at":0}),
        json!({"op":"property","track":"a","property":"scale","keys":[
            {"at":0,"value":1},{"at":1,"value":2}
        ]}),
        json!({"op":"property","track":"a","property":"opacity","keys":[
            {"at":0,"value":1,"extra":1},{"at":1,"value":0}
        ]}),
    ] {
        let ops = json!([{"op":"set_timing","track":"a","reverse":true},bad]);
        let err = execute(request(&project(), ops)).unwrap_err();
        assert_eq!(err.command, Some(2), "{bad}");
        assert_eq!(err.code, "INVALID_TIMELINE_EDIT", "{bad}");
    }
    let ops = json!([
        {"op":"add_track","track":track("b")},
        {"op":"group_track","track":"b","parent":"a"},
        {"op":"group_track","track":"a","parent":"b"}
    ]);
    assert_eq!(
        execute(request(&project(), ops)).unwrap_err().command,
        Some(3)
    );
}

#[test]
fn positional_structs_and_collapsed_intervals_fail_cleanly() {
    let mut input = project();
    input["tracks"][0]["keyframes"][0]["pose"] = json!([
        [0, 0],
        [1, 1],
        0,
        [0, 0],
        1,
        1,
        1,
        null,
        null,
        null,
        0,
        1,
        0
    ]);
    assert!(execute(request(&input, json!([fade()]))).is_err());
    let ops = json!([
        {"op":"set_timing","track":"a","start_ms":1,"duration_ms":1},
        {"op":"scale_time","factor":0.5}
    ]);
    let err = execute(request(&project(), ops)).unwrap_err();
    assert_eq!(err.command, Some(2));
    assert_eq!(err.code, "INVALID_TIMELINE_EDIT");
}

#[test]
fn discovery_and_execution_bound_batches_and_cloning() {
    let schema = command_schema("timeline").unwrap();
    let ops = &schema["oneOf"][0]["properties"]["ops"];
    assert_eq!(ops["maxItems"], 256);
    let variants = ops["items"]["oneOf"].as_array().unwrap();
    for action in [
        "set_timing",
        "set_channel_key",
        "insert_channel_key",
        "remove_channel_key",
        "morph_tracks",
        "boolean_tracks",
    ] {
        assert!(
            variants
                .iter()
                .any(|v| v["properties"]["op"]["const"] == action)
        );
    }
    let op = json!({"op":"set_timing","track":"a","reverse":true});
    for invalid in [json!([]), Value::Array(vec![op.clone(); 257])] {
        assert!(execute(request(&project(), invalid)).is_err());
    }
    edit(Value::Array(vec![op; 256]));

    let mut input = project();
    let svg = format!("{SVG}{}", " ".repeat(67_000));
    for key in input["tracks"][0]["keyframes"].as_array_mut().unwrap() {
        key["svg"] = json!(svg);
    }
    let mut op = fade();
    op["keys"] = Value::Array(
        (0..256)
            .map(|i| json!({"at":f64::from(i)/255.,"value":0.5}))
            .collect(),
    );
    let err = execute(request(&input, json!([op]))).unwrap_err();
    assert_eq!(err.command, Some(1));
    assert_eq!(err.code, "INVALID_TIMELINE_EDIT");
    assert!(err.hint.contains("16 MiB"));
}
