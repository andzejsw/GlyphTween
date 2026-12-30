use glyphtween::{command_schema, execute};
use resvg::{tiny_skia, usvg};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};
use tempfile::TempDir;

const PLAY: &str = include_str!("../examples/play.svg");
const CURVE: &str = "M2 14 C2 2 22 2 22 14";
const BOX: &str = "M3 3 H21 V21 H3 Z";

fn svg(d: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="none" stroke="teal" stroke-width="2" d="{d}"/></svg>"#
    )
}
fn points(image: &str) -> Value {
    execute(json!({"command":"points","svg":image})).unwrap()
}
fn edit(image: &str, ops: Value) -> String {
    let result = execute(json!({"command":"edit","svg":image,"ops":ops})).unwrap();
    assert_eq!(result["edits"], ops.as_array().unwrap().len());
    result["svg"].as_str().unwrap().into()
}
fn render(image: &str) -> Vec<u8> {
    let doc = usvg::Tree::from_str(image, &usvg::Options::default()).unwrap();
    let mut pm = tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &doc,
        tiny_skia::Transform::from_scale(8., 8.),
        &mut pm.as_mut(),
    );
    pm.take()
}

#[test]
fn points_include_closing_edge_and_open_handles() {
    let out = points(&svg(BOX));
    assert_eq!(out["closed"], true);
    assert_eq!(out["segments"], 4);
    assert_eq!(
        out["anchors"][0],
        json!({"point":1,"xy":[3.,3.],"in":[3.,9.],"out":[9.,3.]})
    );
    let out = points(&svg(CURVE));
    assert_eq!(out["closed"], false);
    assert!(out["anchors"][0]["in"].is_null());
    assert!(out["anchors"][1]["out"].is_null());
    let poly = edit(&svg(BOX), json!([{"op":"insert","segment":4,"at":0.5}]));
    assert_eq!(points(&poly)["anchors"][4]["xy"], json!([3., 12.]));
}

#[test]
fn subdivision_is_a_reparameterization_at_every_sample() {
    let out = edit(&svg(CURVE), json!([{"op":"insert","segment":1,"at":0.375}]));
    let p = points(&out);
    let vec = |v: &Value| kurbo::Point::new(v[0].as_f64().unwrap(), v[1].as_f64().unwrap());
    let a = &p["anchors"];
    let part = |i: usize| {
        kurbo::CubicBez::new(
            vec(&a[i]["xy"]),
            vec(&a[i]["out"]),
            vec(&a[i + 1]["in"]),
            vec(&a[i + 1]["xy"]),
        )
    };
    use kurbo::ParamCurve;
    let original = kurbo::CubicBez::new((2., 14.), (2., 2.), (22., 2.), (22., 14.));
    for n in 0..=1024 {
        let t = f64::from(n) / 1024.;
        let actual = if t < 0.375 {
            part(0).eval(t / 0.375)
        } else {
            part(1).eval((t - 0.375) / 0.625)
        };
        assert!(actual.distance(original.eval(t)) < 1e-12);
    }
    let before = render(&svg(CURVE));
    let err: u64 = render(&out)
        .iter()
        .zip(&before)
        .map(|(&l, &r)| u64::from(l.abs_diff(r)))
        .sum();
    let total: u64 = before.iter().copied().map(u64::from).sum();
    assert!(err * 100 < total * 2, "{err}/{total}");
}

#[test]
fn move_preserves_curved_tangents_and_straight_neighbors() {
    let edited = edit(
        &svg("M2 14 C2 2 22 2 22 14 L2 20"),
        json!([
        {"op":"move","point":2,"to":[20,11]},
        {"op":"handle","point":1,"side":"out","to":[5,8]}]),
    );
    let a = &points(&edited)["anchors"];
    assert_eq!(a[0]["out"], json!([5., 8.]));
    assert_eq!(a[1]["in"], json!([20., -1.]));
    assert_eq!(a[1]["out"], json!([14., 14.]));
    let straight = edit(
        &edited,
        json!([{"op":"straighten","segment":1},{"op":"smooth","point":2}]),
    );
    let b = &points(&straight)["anchors"];
    assert_eq!(b[0]["out"], json!([8., 13.]));
    assert_eq!(b[1]["in"], json!([20., 10.]));
    assert_eq!(b[1]["out"], json!([20., 12.]));
}

#[test]
fn delete_first_last_and_wrapped_anchors() {
    let output = edit(&svg(BOX), json!([{"op":"delete","point":1}]));
    let p = points(&output);
    assert_eq!(p["segments"], 3);
    assert_eq!(p["anchors"][0]["xy"], json!([21., 3.]));
    assert_eq!(p["anchors"][0]["in"], json!([15., 9.]));
    let line = edit(
        &svg("M0 0L1 1L2 2L3 3L4 4"),
        json!([
        {"op":"delete","point":1},{"op":"delete","point":4},{"op":"delete","point":2}]),
    );
    assert_eq!(points(&line)["segments"], 1);
    assert_eq!(points(&line)["anchors"][1]["xy"], json!([3., 3.]));
}

#[test]
fn split_and_merge_round_trip_open_and_closed_on_disk() {
    for (d, cut) in [
        (
            "M2 8 Q5 1 12 10 C17 6 22 8 22 14",
            json!({"op":"split","point":2}),
        ),
        (BOX, json!({"op":"split","point":4,"other":2})),
        (
            "M2 2 H20 Q22 22 9 21 L2 18 Z",
            json!({"op":"split","point":1,"other":3}),
        ),
    ] {
        let halves = edit(&svg(d), json!([cut]));
        assert_eq!(points(&halves)["paths"], 2);
        let whole = edit(&halves, json!([{"op":"merge"}]));
        assert_eq!(points(&whole)["paths"], 1);
        assert_eq!(points(&whole)["segments"], points(&svg(d))["segments"]);
        assert!(render(&whole) == render(&svg(d)), "{d}");
    }
}

#[test]
fn opening_rotates_and_keeps_cubics_then_closing_restores_them() {
    let open = edit(&svg(BOX), json!([{"op":"open","point":3}]));
    let p = points(&open);
    assert_eq!(p["closed"], false);
    assert_eq!(p["anchors"][0]["xy"], json!([21., 21.]));
    assert_eq!(p["anchors"][4]["xy"], p["anchors"][0]["xy"]);
    let closed = edit(&open, json!([{"op":"close"},{"op":"reverse"}]));
    assert_eq!(points(&closed)["segments"], 4);
    assert!(render(&closed) == render(&svg(BOX)));
}

#[test]
fn compound_edits_preserve_order_and_transform_only_the_selected_geometry() {
    let image = svg("M1 1L4 4 M2 4L6 8");
    let result = execute(json!({"command":"edit","svg":image,"ops":[
        {"op":"separate"},{"op":"transform","path":2,"matrix":[2,0,0,2,1,-1]},
        {"op":"combine"},{"op":"transform","subpath":2,"matrix":[0,1,-1,0,20,0]}]}))
    .unwrap();
    assert_eq!(result["warnings"].as_array().unwrap().len(), 2);
    let output = result["svg"].as_str().unwrap();
    assert!(output.contains("stroke-width=\"2\""));
    assert_eq!(points(output)["subpaths"], 2);
    assert_eq!(points(output)["anchors"][0]["xy"], json!([1., 1.]));
    let second =
        execute(json!({"command":"points","svg":output,"subpath":2,"fields":["anchors"]})).unwrap();
    assert_eq!(second["anchors"][0]["xy"], json!([13., 5.]));
    assert!(second.get("paths").is_none());
    let merged = edit(&image, json!([{"op":"separate"},{"op":"merge"}]));
    assert_eq!(points(&merged)["segments"], 3);
}

#[test]
fn rejects_bad_indices_invalid_cuts_style_loss_and_unbounded_work() {
    for (d, op, code) in [
        (BOX, json!({"op":"open","point":0}), "INVALID_POINT"),
        (BOX, json!({"op":"move","point":1,"to":[2]}), "INVALID_EDIT"),
        (
            BOX,
            json!({"op":"split","point":1,"other":2}),
            "INVALID_EDIT",
        ),
        (
            BOX,
            json!({"op":"split","point":1,"other":4}),
            "INVALID_EDIT",
        ),
        (BOX, json!({"op":"split","point":1}), "INVALID_EDIT"),
        (
            BOX,
            json!({"op":"delete","point":2,"typo":1}),
            "INVALID_EDIT",
        ),
        (
            CURVE,
            json!({"op":"insert","segment":2,"at":0.1}),
            "INVALID_SEGMENT",
        ),
        (
            CURVE,
            json!({"op":"insert","segment":1,"at":1}),
            "INVALID_EDIT",
        ),
        (CURVE, json!({"op":"split","point":1}), "INVALID_EDIT"),
        (CURVE, json!({"op":"delete","point":1}), "INVALID_EDIT"),
        (
            CURVE,
            json!({"op":"handle","point":1,"side":"in","to":[1,2]}),
            "INVALID_EDIT",
        ),
        (
            CURVE,
            json!({"op":"transform","matrix":[1e13,0,0,1,0,0]}),
            "INVALID_EDIT",
        ),
        (
            CURVE,
            json!({"op":"reverse","subpath":2}),
            "INVALID_SUBPATH",
        ),
        (BOX, json!({"op":"combine","path":2}), "INVALID_PATH_INDEX"),
    ] {
        let err = execute(json!({"command":"edit","svg":svg(d),"ops":[op]})).unwrap_err();
        assert_eq!(err.code, code, "{op}");
        assert_eq!(err.command, Some(1));
    }
    let different = svg(BOX).replace("</svg>", "<path d='M1 1L2 2'/></svg>");
    for op in ["merge", "combine"] {
        assert_eq!(
            execute(json!({"command":"edit","svg":different,"ops":[{"op":op}]}))
                .unwrap_err()
                .code,
            "STYLE_MISMATCH"
        );
    }
    for n in [0, 257] {
        let ops = vec![json!({"op":"reverse"}); n];
        assert_eq!(
            execute(json!({"command":"edit","svg":PLAY,"ops":ops}))
                .unwrap_err()
                .code,
            "INVALID_EDIT"
        );
    }
    let large = svg(&format!("M0 0{}", " L1 2".repeat(1024)));
    assert_eq!(
        execute(json!({"command":"edit","svg":large,"ops":[{"op":"insert","segment":1,"at":0.5}]}))
            .unwrap_err()
            .code,
        "ALIGNMENT_LIMIT"
    );
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_glyphtween"))
}
#[test]
fn cli_does_not_replace_destination_after_a_failed_edit() {
    let dir = TempDir::new().unwrap();
    let out = dir.path().join("old.svg");
    fs::write(&out, "original").unwrap();
    let bad = json!([{"op":"reverse"},{"op":"delete","point":999}]);
    let result = cli()
        .args(["edit", "examples/play.svg", "--ops", &bad.to_string(), "-o"])
        .arg(&out)
        .args(["--force", "--json"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    let err: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(err["command"], 2);
    assert_eq!(err["path"], 1);
    assert_eq!(fs::read_to_string(&out).unwrap(), "original");
}

#[test]
fn cli_stdin_and_api_use_the_same_edits() {
    let ops = json!([{"op":"insert","segment":2,"at":0.5},{"op":"move","point":3,"to":[10,12]}]);
    let dir = TempDir::new().unwrap();
    let out = dir.path().join("new.svg");
    let mut child = cli()
        .args(["edit", "examples/play.svg", "--ops", "-", "--json", "-o"])
        .arg(&out)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(ops.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["edits"], 2);
    assert!(data.get("svg").is_none());
    assert_eq!(fs::read_to_string(&out).unwrap(), edit(PLAY, ops));
    let inspected = cli().arg("points").arg(&out).output().unwrap();
    let p: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    assert_eq!(p["anchors"][2]["xy"], json!([10., 12.]));
    assert_eq!(
        command_schema("edit").unwrap()["oneOf"][0]["properties"]["ops"]["maxItems"],
        256
    );
}
