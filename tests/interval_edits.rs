use glyphtween::{command_schema, execute};
use serde_json::{Value, json};

fn badge() -> Value {
    serde_json::from_str(include_str!("../docs/motion.json")).unwrap()
}

fn edit(project: &Value, ops: Value) -> Value {
    execute(json!({"command":"timeline","project":project,"ops":ops})).unwrap()["project"].take()
}

fn frame(project: &Value, at: f64) -> Value {
    execute(json!({"command":"frame","project":project,"at":at})).unwrap()["svg"].take()
}

fn opacity(project: &Value, at: f64) -> f64 {
    let svg = frame(project, at);
    roxmltree::Document::parse(svg.as_str().unwrap())
        .unwrap()
        .descendants()
        .find_map(|n| n.attribute("opacity"))
        .unwrap_or("1")
        .parse()
        .unwrap()
}

#[test]
fn documented_recipe_copies_the_channel_before_reversing_and_staggering() {
    let ops = include_str!("../docs/intervals.md")
        .split_once("```json")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let result = edit(&badge(), serde_json::from_str(ops).unwrap());
    let (a, b) = (&result["tracks"][0], &result["tracks"][1]);
    assert_eq!(a["start_ms"], 0);
    assert_eq!(b["start_ms"], 100);
    assert!(b.get("duration_ms").is_none());
    assert_eq!(b["keyframes"], badge()["tracks"][0]["keyframes"]);
    assert_eq!(a["keyframes"][1]["easing"], "ease-in-out");
    assert!(a["keyframes"][0].get("easing").is_none());
    assert_eq!(a["channels"]["opacity"][0]["easing"], "ease-in");
    assert_eq!(b["channels"]["opacity"][0]["easing"], "ease-out");
    assert_eq!(b["channels"]["opacity"][0]["value"], 0);
    let request = json!({"command":"export","project":result,"format":"svg"});
    assert!(
        execute(request).unwrap()["svg"]
            .as_str()
            .unwrap()
            .contains("keyTimes=\"0;0.25;1\"")
    );
}

#[test]
fn reversing_a_channel_agrees_with_reverse_playback_including_clamped_easing() {
    for curve in [
        "ease",
        "accelerate",
        "cubic-bezier(.15,.9,.7,.25)",
        "bounce",
        "overshoot",
        "M0 0 L0.3 1.4 C.4 .3 .9 .2 1 1",
    ] {
        let mut input = badge();
        let track = &mut input["tracks"][0];
        track["keyframes"][1]["svg"] = track["keyframes"][0]["svg"].clone();
        track["channels"]["opacity"] = json!([
            {"at":0,"value":0.2,"easing":curve},
            {"at":0.25,"value":0.99,"easing":"ease-out"},
            {"at":1,"value":0.1,"easing":"linear"}
        ]);
        let reverse = json!([{"op":"reverse_channel","track":"badge","property":"opacity"}]);
        let mut actual = edit(&input, reverse.clone());
        let keys = &actual["tracks"][0]["channels"]["opacity"];
        assert_eq!(keys[1]["at"], 0.75);
        assert_eq!(keys[0]["easing"], "ease-in");
        assert_eq!(keys[2]["easing"], "linear");
        assert_eq!(
            actual["tracks"][0]["keyframes"],
            input["tracks"][0]["keyframes"]
        );
        let twice = edit(&actual, reverse);
        assert_eq!(
            twice["tracks"][0]["channels"]["opacity"][0]["easing"],
            curve
        );
        for backwards in [true, false] {
            input["tracks"][0]["reverse"] = json!(backwards);
            actual["tracks"][0]["reverse"] = json!(!backwards);
            for n in 0..=48 {
                let t = f64::from(n) / 48.;
                let delta = (opacity(&actual, t) - opacity(&input, t)).abs();
                assert!(delta < 1e-12, "{curve} at {t}, delta={delta}");
            }
        }
    }
}

#[test]
fn key_ranges_keep_order_spacing_easing_and_independent_axes() {
    let mut input = badge();
    input["tracks"][0]["channels"] = json!({
        "translate_x":[{"at":0,"value":0},{"at":0.125,"value":4},
            {"at":0.25,"value":6,"easing":"ease"},{"at":0.625,"value":8},{"at":1,"value":10}],
        "translate_y":[{"at":0,"value":10},{"at":1,"value":0}]
    });
    let out = edit(
        &input,
        json!([
            {"op":"move_keys","track":"badge","property":"translate_x","first":2,"last":4,"at":0.25},
            {"op":"retime_keys","track":"badge","property":"translate_x","first":2,"last":4,"at":0.5,"end":0.75},
            {"op":"add_hold","track":"badge","index":1,"at":0.25},
            {"op":"add_hold","track":"badge","index":3,"at":0.75},
            {"op":"move_keys","track":"badge","first":2,"last":3,"at":0.125},
            {"op":"retime_keys","track":"badge","first":2,"last":3,"at":0.25,"end":0.5}
        ]),
    );
    let track = &out["tracks"][0];
    let x = &track["channels"]["translate_x"];
    assert_eq!(x[1]["at"], 0.5);
    assert_eq!(x[2]["at"], 0.5625);
    assert_eq!(x[2]["easing"], "ease");
    assert_eq!(x[3]["at"], 0.75);
    assert_eq!(
        track["channels"]["translate_y"],
        input["tracks"][0]["channels"]["translate_y"]
    );
    assert_eq!(track["keyframes"][1]["at"], 0.25);
    assert_eq!(track["keyframes"][2]["at"], 0.5);
    assert_eq!(track["keyframes"][1]["easing"], "ease-in-out");
}

#[test]
fn holds_keep_the_correct_outgoing_curve_and_restore_the_authored_keys() {
    let mut input = badge();
    input["tracks"][0]["channels"]["fill"] = json!([
        {"at":0,"value":"#fff"},{"at":0.25,"value":"#abc","easing":"ease"},{"at":1,"value":"#000"}
    ]);
    let held = edit(
        &input,
        json!([
            {"op":"add_hold","track":"badge","index":1,"at":0.25},
            {"op":"add_hold","track":"badge","index":3,"at":0.75},
            {"op":"add_hold","track":"badge","property":"fill","index":2,"at":0.5}
        ]),
    );
    assert_eq!(frame(&held, 0.375), frame(&input, 0.25));
    let restored = edit(
        &held,
        json!([
            {"op":"remove_hold","track":"badge","index":1},
            {"op":"remove_hold","track":"badge","index":2},
            {"op":"remove_hold","track":"badge","property":"fill","index":2}
        ]),
    );
    assert_eq!(restored, input);
}

#[test]
fn stagger_uses_supplied_order_and_keeps_track_durations() {
    let out = edit(
        &badge(),
        json!([
            {"op":"set_timing","track":"badge","duration_ms":100},
            {"op":"duplicate_track","track":"badge","new_id":"b"},
            {"op":"duplicate_track","track":"badge","new_id":"c"},
            {"op":"stagger_tracks","tracks":["c","badge","b"],"start_ms":50,"step_ms":175}
        ]),
    );
    for (i, start) in [225, 400, 50].iter().enumerate() {
        assert_eq!(out["tracks"][i]["start_ms"], *start);
        assert_eq!(out["tracks"][i]["duration_ms"], 100);
    }
}

#[test]
fn bad_ranges_missing_channels_and_overflow_identify_the_operation() {
    for bad in [
        json!({"op":"reverse_channel","track":"badge","property":"opacity"}),
        json!({"op":"copy_channel","track":"badge","property":"bad","to":"b"}),
        json!({"op":"move_keys","track":"badge","first":1,"last":1,"at":0.5}),
        json!({"op":"move_keys","track":"badge","first":2,"last":1,"at":0.25}),
        json!({"op":"retime_keys","track":"badge","first":1,"last":2,"at":0,"end":"bad"}),
        json!({"op":"retime_keys","track":"badge","first":1,"last":1,"at":0,"end":1}),
        json!({"op":"add_hold","track":"badge","index":1,"at":1}),
        json!({"op":"add_hold","track":"badge","index":2,"at":0.5,"property":null}),
        json!({"op":"remove_hold","track":"badge","index":1}),
        json!({"op":"stagger_tracks","tracks":["badge","badge"],"start_ms":0,"step_ms":1}),
        json!({"op":"stagger_tracks","tracks":["badge","b"],"start_ms":1,"step_ms":u32::MAX}),
        json!({"op":"stagger_tracks","tracks":["badge","b"],"start_ms":1,"step_ms":499}),
        json!({"op":"stagger_tracks","tracks":["badge","b"],"start_ms":0,"step_ms":0}),
    ] {
        let err = execute(json!({"command":"timeline","project":badge(),"ops":[
            {"op":"duplicate_track","track":"badge","new_id":"b"},bad]}))
        .unwrap_err();
        assert_eq!(err.command, Some(2), "{bad}");
        assert_eq!(err.code, "INVALID_TIMELINE_EDIT", "{bad}");
    }
    let mut invalid = badge();
    invalid["tracks"][0]["keyframes"][0]["easing"] = json!("reversed(reversed(ease))");
    assert!(execute(json!({"command":"frame","project":invalid,"at":0.5})).is_err());
}

#[test]
fn crossing_a_neighbor_or_exceeding_the_key_limit_fails_at_the_edit() {
    let mut input = badge();
    input["tracks"][0]["channels"]["rotation"] = Value::Array(
        (0..256)
            .map(|n| json!({"at":f64::from(n)/255.,"value":n}))
            .collect(),
    );
    for bad in [
        json!({"op":"move_keys","track":"badge","property":"rotation","first":2,"last":3,"at":0.5}),
        json!({"op":"add_hold","track":"badge","property":"rotation","index":1,"at":0.001}),
        json!({"op":"remove_hold","track":"badge","property":"rotation","index":2}),
    ] {
        let err = execute(json!({"command":"timeline","project":input,"ops":[bad]})).unwrap_err();
        assert_eq!(err.command, Some(1), "{bad}");
        assert_eq!(err.code, "INVALID_TIMELINE_EDIT", "{bad}");
    }
}

#[test]
fn schema_allows_geometry_or_channel_targets_and_keeps_patch_requirements() {
    let schema = command_schema("timeline").unwrap();
    let items = &schema["oneOf"][0]["properties"]["ops"]["items"];
    let rule = |name| {
        items["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|rule| rule["properties"]["op"]["const"] == name)
            .unwrap()
    };
    assert!(rule("move_keys").get("minProperties").is_none());
    assert_eq!(rule("set_key")["minProperties"], 4);
    assert_eq!(
        rule("stagger_tracks")["required"],
        json!(["tracks", "start_ms", "step_ms"])
    );
    assert_eq!(items["properties"]["tracks"]["uniqueItems"], true);
    assert_eq!(
        items["properties"]["ops"],
        command_schema("edit").unwrap()["oneOf"][0]["properties"]["ops"]
    );
}
