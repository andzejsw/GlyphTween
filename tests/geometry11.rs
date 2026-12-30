use glyphtween::execute;
use serde_json::{Value, json};
use std::process::Command;

const ARCH: &str = "M0 0 C0 1 1 1 1 0";
const BOX: &str = "M1 1H5V4H1Z";

fn svg(d: &str) -> String {
    format!("<svg viewBox='0 0 24 24'><path d='{d}'/></svg>")
}

fn edited(d: &str, ops: Value) -> Value {
    execute(json!({"command":"edit","svg":svg(d),"ops":ops})).unwrap()["svg"].take()
}

fn points(art: &Value, subpath: usize) -> Value {
    execute(json!({"command":"points","svg":art,"subpath":subpath})).unwrap()["anchors"].take()
}

fn close(value: &Value, expected: f64) {
    assert!(
        (value.as_f64().unwrap() - expected).abs() < 1e-8,
        "{value} != {expected}"
    );
}

#[test]
fn curved_bounds_and_projections_follow_the_cubic() {
    let m =
        execute(json!({"command":"measure","svg":svg(ARCH),"distance":1.0,"nearest":[0.5,2.0]}))
            .unwrap();
    assert_eq!(m["bounds"], json!([0., 0., 1., 0.75]));
    assert_eq!(m["winding"], "open");
    close(&m["length"], 2.);
    for location in [&m["point"], &m["nearest"]] {
        assert_eq!(location["segment"], 1);
        close(&location["distance"], 1.);
        close(&location["at"], 0.5);
        close(&location["xy"][0], 0.5);
        close(&location["xy"][1], 0.75);
    }
    close(&m["nearest"]["gap"], 1.25);
}

#[test]
fn closed_paths_measure_implicit_edge_and_reverse_winding() {
    let input = format!(
        "<svg viewBox='0 0 24 24'><path d='{ARCH}'/><path transform='translate(2 3)' d='{ARCH}{BOX}'/></svg>"
    );
    let m = execute(
        json!({"command":"measure","svg":input,"path":2,"subpath":2,"distance":14,"nearest":[1,6]}),
    )
    .unwrap();
    assert_eq!(m["closed"], true);
    assert_eq!(m["segments"], 4);
    assert_eq!(m["winding"], "clockwise");
    assert_eq!(m["bounds"], json!([3., 4., 7., 7.]));
    close(&m["length"], 14.);
    close(&m["point"]["xy"][1], 4.);
    assert_eq!(m["nearest"]["segment"], 4);
    close(&m["nearest"]["distance"], 12.);
    close(&m["nearest"]["gap"], 2.);
    let r = execute(json!({"command":"measure","svg":edited(BOX,json!([{"op":"reverse"}])),"fields":["winding"]})).unwrap();
    assert_eq!(r["winding"], "counterclockwise");
    assert!(r.get("length").is_none());
}

#[test]
fn collapsed_and_large_translated_contours_are_well_defined() {
    let dot =
        execute(json!({"command":"measure","svg":svg("M5 8L5 8Z"),"distance":0,"nearest":[5,7]}))
            .unwrap();
    assert_eq!(dot["winding"], "degenerate");
    close(&dot["length"], 0.);
    close(&dot["nearest"]["gap"], 1.);
    assert_eq!(dot["point"]["xy"], json!([5., 8.]));
    let near_limit =
        execute(json!({"command":"measure","svg":svg("M999999999990 999999999990h4v3h-4z")}))
            .unwrap();
    assert_eq!(near_limit["winding"], "clockwise");
    let diagonal = execute(json!({"command":"measure","svg":svg("M1 1L2 2L5 5Z")})).unwrap();
    assert_eq!(diagonal["winding"], "degenerate");
    let mixed =
        execute(json!({"command":"measure","svg":svg("M0 0L1e-14 0L1e12 1"),"distance":2.5e-15}))
            .unwrap();
    close(&mixed["point"]["at"], 0.25);
}

#[test]
fn invalid_measurements_do_not_clamp_or_guess() {
    for (field, value, code) in [
        ("distance", json!(-0.2), "INVALID_DISTANCE"),
        ("distance", json!(15), "INVALID_DISTANCE"),
        ("nearest", json!([1e15, 0]), "INVALID_COORDINATE"),
        ("path", json!(2), "INVALID_PATH_INDEX"),
        ("subpath", json!(2), "INVALID_SUBPATH"),
    ] {
        let err = execute(json!({"command":"measure","svg":svg(BOX),(field):value})).unwrap_err();
        assert_eq!(err.code, code);
    }
}

#[test]
fn bending_moves_the_chosen_point_without_moving_endpoints() {
    let result = edited(
        ARCH,
        json!([
            {"op":"bend","segment":1,"at":0.25,"delta":[2,-3]},
            {"op":"insert","segment":1,"at":0.25}
        ]),
    );
    let a = points(&result, 1);
    assert_eq!(a[0]["xy"], json!([0., 0.]));
    assert_eq!(a[2]["xy"], json!([1., 0.]));
    close(&a[1]["xy"][0], 0.15625 + 2.);
    close(&a[1]["xy"][1], 0.5625 - 3.);
}

#[test]
fn handle_modes_control_opposite_direction_and_length_per_edit() {
    for (mode, opposite) in [
        ("disconnected", [1., 2.]),
        ("mirrored", [3., -2.]),
        ("asymmetric", [3., 0.]),
    ] {
        let art = edited(
            "M0 0 C0 0 1 2 3 2 L6 0",
            json!([
                {"op":"handle","point":2,"side":"out","to":[3,6],"mode":mode}
            ]),
        );
        let a = points(&art, 1);
        assert_eq!(a[1]["in"], json!(opposite));
        assert_eq!(a[1]["out"], json!([3., 6.]));
    }
    let art = edited(
        BOX,
        json!([
            {"op":"handle","point":1,"side":"in","to":[2,1],"mode":"mirrored"},
            {"op":"corner","point":2}
        ]),
    );
    let a = points(&art, 1);
    assert_eq!(a[0]["out"], json!([0., 1.]));
    assert_eq!(a[1]["in"], a[1]["xy"]);
    assert_eq!(a[1]["out"], a[1]["xy"]);
}

#[test]
fn new_contours_and_duplicates_are_addressable_in_order() {
    let art = edited(
        BOX,
        json!([
            {"op":"add_contour","points":[[2,2],[4,2]]},
            {"op":"append","subpath":2,"to":[3,3]},
            {"op":"duplicate","subpath":2,"point":3},
            {"op":"move","subpath":2,"point":4,"to":[2,3]},
            {"op":"add_contour","points":[[2,2],[2,3],[3,2]],"closed":true},
            {"op":"duplicate","point":1}
        ]),
    );
    let outer = points(&art, 1);
    assert_eq!(outer.as_array().unwrap().len(), 5);
    assert_eq!(outer[0]["xy"], outer[1]["xy"]);
    let next = points(&art, 2);
    assert_eq!(next[2]["xy"], json!([3., 3.]));
    assert_eq!(next[3]["xy"], json!([2., 3.]));
    let third = execute(json!({"command":"measure","svg":art,"subpath":3})).unwrap();
    assert_eq!(third["closed"], true);
    assert_eq!(third["segments"], 3);
    assert_eq!(third["winding"], "counterclockwise");
}

#[test]
fn invalid_geometry_rejects_the_whole_sequence_with_location() {
    for op in [
        json!({"op":"bend","segment":1,"at":1,"delta":[1,1]}),
        json!({"op":"bend","segment":1,"at":0.5,"delta":[1]}),
        json!({"op":"handle","point":1,"side":"out","to":[1,1],"mode":"asymmetric"}),
        json!({"op":"handle","point":1,"side":"out","to":[1,1],"mode":null}),
        json!({"op":"append","to":[0,1]}),
        json!({"op":"add_contour","points":[[1,1],[2,2]],"closed":true}),
        json!({"op":"add_contour","points":[[0,0],[1,1],[0,0]],"closed":true}),
        json!({"op":"add_contour","points":[[1,1],[1e13,1]]}),
        json!({"op":"add_contour","points":[[1,1],[2,2]],"closed":"true"}),
    ] {
        let err = execute(json!({"command":"edit","svg":svg(BOX),"ops":[{"op":"reverse"},op]}))
            .unwrap_err();
        assert_eq!(err.code, "INVALID_EDIT");
        assert_eq!(err.path, Some(1));
        assert_eq!(err.command, Some(2));
    }
}

#[test]
fn measure_cli_and_file_free_results_agree() {
    let cli = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .args([
            "measure",
            "examples/play-unsplit.svg",
            "--nearest",
            "5,12",
            "--distance",
            "4",
        ])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let result: Value = serde_json::from_slice(&cli.stdout).unwrap();
    let request = json!({"command":"measure","svg":include_str!("../examples/play-unsplit.svg"),"nearest":[5,12],"distance":4});
    assert_eq!(result, execute(request).unwrap());
}

#[test]
fn cli_rejects_bad_queries_with_json_errors() {
    for (flag, value, code) in [
        ("--nearest", "4,5,6", "USAGE"),
        ("--distance", "500", "INVALID_DISTANCE"),
        ("--nearest", "NaN,0", "USAGE"),
        ("--subpath", "2", "INVALID_SUBPATH"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
            .args(["measure", "examples/play-unsplit.svg", flag, value])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["ok"], false);
        assert_eq!(result["code"], code);
    }
}

#[test]
fn timeline_edits_run_the_documented_bend_on_each_key() {
    let svg = include_str!("../examples/play-unsplit.svg");
    let sample = include_str!("../docs/geometry.md")
        .split("```json")
        .nth(2)
        .unwrap()
        .split("```")
        .next()
        .unwrap();
    let ops: Value = serde_json::from_str(sample).unwrap();
    let project = json!({"version":2,"duration_ms":300,"tracks":[{"id":"mark","keyframes":[
        {"at":0,"svg":svg},
        {"at":1,"svg":svg.replace("18 12","22 12")}
    ]}]});
    let edited = execute(json!({"command":"timeline","project":project,"ops":[
        {"op":"edit_paths","track":"mark","ops":ops}
    ]}))
    .unwrap();
    let keys = edited["project"]["tracks"][0]["keyframes"]
        .as_array()
        .unwrap();
    assert_eq!(keys.len(), 2);
    for key in keys {
        let m = execute(json!({"command":"measure","svg":key["svg"],"nearest":[2,12]})).unwrap();
        close(&m["nearest"]["gap"], 0.);
        assert_eq!(m["nearest"]["segment"], 3);
    }
}
