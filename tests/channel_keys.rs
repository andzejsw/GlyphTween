use glyphtween::execute;
use serde_json::{Value, json};

fn project() -> Value {
    serde_json::from_str(include_str!("../docs/trace.json")).unwrap()
}

fn apply(p: &Value, ops: Value) -> Result<Value, glyphtween::Error> {
    execute(json!({"command":"timeline","project":p,"ops":ops})).map(|mut v| v["project"].take())
}

#[test]
fn inserting_patching_and_removing_a_key_preserves_all_other_data() {
    let p = project();
    let changes = json!([
        {"op":"insert_channel_key","track":"mark","property":"trim_end","value":0.55,"at":0.5,"easing":"ease"},
        {"op":"set_channel_key","track":"mark","property":"trim_end","index":2,"at":0.6,"easing":null},
        {"op":"set_channel_key","track":"mark","property":"trim_end","index":2,"value":0.85}
    ]);
    let q = apply(&p, changes).unwrap();
    assert_eq!(
        q["tracks"][0]["channels"]["trim_end"][1],
        json!({"at":0.6,"value":0.85})
    );
    let restored = apply(
        &q,
        json!([{"op":"remove_channel_key","track":"mark","property":"trim_end","index":2}]),
    )
    .unwrap();
    assert_eq!(p, restored);
}

#[test]
fn color_and_vector_channels_keep_native_types_and_easing() {
    let p = project();
    let q=apply(&p,json!([
        {"op":"set_channel_key","track":"mark","property":"stroke","index":1,"value":"#ffffff"},
        {"op":"set_channel","track":"mark","property":"pivot","keys":[{"at":0,"value":[0,0]},{"at":1,"value":[1,1]}]},
        {"op":"insert_channel_key","track":"mark","property":"pivot","at":0.2,"value":[2,3],"easing":"ease"}
    ])).unwrap();
    let ch = &q["tracks"][0]["channels"];
    assert_eq!(
        ch["stroke"][0],
        json!({"at":0,"value":"#ffffff","easing":"linear"})
    );
    assert_eq!(
        ch["pivot"][1],
        json!({"at":0.2,"value":[2,3],"easing":"ease"})
    );
}

#[test]
fn insertions_stop_at_the_limit_and_keep_authored_key_order() {
    let mut p = project();
    p["tracks"][0]["channels"]["trim_end"] = (0..255)
        .map(|i| json!({"at": f64::from(i)/254., "value":0.8}))
        .collect();
    let insert = json!({"op":"insert_channel_key","track":"mark","property":"trim_end","value":0.9,"at":0.999});
    let full = apply(&p, json!([insert])).unwrap();
    assert_eq!(
        full["tracks"][0]["channels"]["trim_end"][254]["at"],
        json!(0.999)
    );
    let mut last = insert;
    last["at"] = 0.9999.into();
    let e = apply(&full, json!([last])).unwrap_err();
    assert!(e.hint.contains("256"));
}

#[test]
fn invalid_channel_edits_report_the_exact_operation() {
    let p = project();
    for bad in [
        json!({"op":"insert_channel_key","at":0.5,"value":0.75}),
        json!({"op":"insert_channel_key","at":null,"value":0.75}),
        json!({"op":"set_channel_key","index":1}),
        json!({"op":"set_channel_key","index":2,"value":null}),
        json!({"op":"set_channel_key","index":2,"value":"#000000"}),
        json!({"op":"set_channel_key","index":2,"at":1}),
        json!({"op":"set_channel_key","index":2,"easing":"bad"}),
        json!({"op":"set_channel_key","index":4,"value":0.8}),
        json!({"op":"remove_channel_key","index":0}),
        json!({"op":"remove_channel_key","index":1}),
    ] {
        let mut op = bad;
        op["track"] = "mark".into();
        op["property"] = "trim_end".into();
        let ops = json!([{"op":"insert_channel_key","track":"mark","property":"trim_end","value":0.6,"at":0.5},op]);
        let err = apply(&p, ops).unwrap_err();
        assert_eq!(err.command, Some(2), "{op}");
    }
}

#[test]
fn timeline_edit_transaction_with_force_preserves_file_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let input_path = dir.path().join("project.json");
    let original = project();
    let original_bytes = serde_json::to_vec(&original).unwrap();
    std::fs::write(&input_path, original_bytes.as_slice()).unwrap();

    let insert_op = json!({
        "op": "insert_channel_key",
        "track": "mark",
        "property": "trim_end",
        "value": 0.65,
        "at": 0.5
    });
    let invalid_op = json!({
        "op": "set_channel_key",
        "track": "mark",
        "property": "trim_end",
        "index": 2,
        "at": 1
    });
    let run = |ops: Value| {
        std::process::Command::new(env!("CARGO_BIN_EXE_glyphtween"))
            .arg("timeline")
            .arg(&input_path)
            .arg("--ops")
            .arg(ops.to_string())
            .arg("-o")
            .arg(&input_path)
            .args(["--force", "--json"])
            .output()
            .unwrap()
    };
    let failed = run(json!([insert_op, invalid_op]));
    assert_eq!(failed.status.code(), Some(2));
    let failure: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(failure["ok"], json!(false));
    assert_eq!(failure["command"], json!(2));
    assert_eq!(std::fs::read(&input_path).unwrap(), original_bytes);

    let succeeded = run(json!([insert_op]));
    assert!(succeeded.status.success());
    let mut updated: Value = serde_json::from_slice(&std::fs::read(&input_path).unwrap()).unwrap();
    let inserted = updated["tracks"][0]["channels"]["trim_end"]
        .as_array_mut()
        .unwrap()
        .remove(1);
    assert_eq!(inserted, json!({"at":0.5,"value":0.65}));
    assert_eq!(updated, original);
}
