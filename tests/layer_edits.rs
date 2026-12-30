use glyphtween::execute;
use kurbo::Affine;
use roxmltree::Document;
use serde_json::{Value, json};
use std::{fs, process::Command};

const BOX: &str = "<svg viewBox='0 0 24 24'><path d='M1 1H5V9H1Z' fill='#123'/></svg>";

fn layer(id: &str, parent: Option<&str>, start: Value, end: Value) -> Value {
    json!({"id":id,"parent":parent,"keyframes":[
        {"at":0,"svg":BOX,"pose":start,"easing":"ease-in-out"},
        {"at":1,"svg":BOX.replace("H5","H9"),"pose":end}
    ]})
}

fn scene() -> Value {
    let group = json!({"translate":[3,4],"pivot":[7,5],"scale":[2,2],"rotation":90});
    json!({"version":2,"duration_ms":1000,"tracks":[
        layer("group",None,group.clone(),group),
        layer("ink",Some("group"),
            json!({"translate":[3,-2],"pivot":[1,2],"rotation":15,"fill":"#abc"}),
            json!({"translate":[-1,4],"pivot":[2,1],"rotation":230,"scale":[1.5,2],"fill":"#fff"}))
    ]})
}

fn request(project: &Value, ops: Value) -> Value {
    json!({"command":"timeline","project":project,"ops":ops})
}

fn flatten(project: &Value) -> Value {
    execute(request(
        project,
        json!([{"op":"flatten_group","track":"group"}]),
    ))
    .unwrap()["project"]
        .take()
}

fn frame(project: &Value, t: f64) -> String {
    execute(json!({"command":"frame","project":project,"at":t})).unwrap()["svg"]
        .as_str()
        .unwrap()
        .to_owned()
}

// Compare the actual sampled SVG matrices, including nested pivots, at times
// between authored keys. Equal endpoint coordinates alone could hide shear.
fn world_paths(project: &Value, t: f64) -> Vec<(String, Affine)> {
    let svg = frame(project, t);
    let doc = Document::parse(&svg).unwrap();
    doc.descendants()
        .filter(|n| n.has_tag_name("path"))
        .map(|path| {
            let world = path
                .ancestors()
                .filter_map(|n| n.attribute("transform"))
                .fold(Affine::IDENTITY, |local, text| {
                    let m: svgtypes::Transform = text.parse().unwrap();
                    Affine::new([m.a, m.b, m.c, m.d, m.e, m.f]) * local
                });
            (svg[path.range()].to_owned(), world)
        })
        .collect()
}

fn same_motion(before: &Value, after: &Value) {
    for t in [0., 0.137, 0.25, 0.5, 0.614, 0.875, 1.] {
        let a = world_paths(before, t);
        let b = world_paths(after, t);
        assert_eq!(a.len(), b.len());
        for ((path_a, ma), (path_b, mb)) in a.into_iter().zip(b) {
            assert_eq!(path_a, path_b);
            for (x, y) in ma.as_coeffs().into_iter().zip(mb.as_coeffs()) {
                assert!((x - y).abs() < 1e-9, "t={t} {ma:?} vs {mb:?}");
            }
        }
    }
}

#[test]
fn clipping_round_trip_preserves_geometry_timing_and_ids() {
    let mut before = scene();
    before["tracks"][0]["reverse"] = json!(true);
    before["tracks"][0]["start_ms"] = json!(250);
    let convert = |project: &Value, mask: bool| {
        execute(request(
            project,
            json!([{"op":"convert_track","track":"group","mask":mask}]),
        ))
        .unwrap()["project"]
            .take()
    };
    let mask = convert(&before, true);
    let mut expected = before.clone();
    expected["tracks"][0]["mask"] = json!(true);
    assert_eq!(mask, expected);
    for t in [0., 0.35, 0.7, 1.] {
        let drawable = frame(&before, t);
        let clipped = frame(&mask, t);
        assert!(clipped.contains("<clipPath") && clipped.contains("clip-path="));
        let geometry = |text: &str| {
            Document::parse(text)
                .unwrap()
                .descendants()
                .filter(|n| n.has_tag_name("path"))
                .map(|n| n.attribute("d").unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(geometry(&drawable), geometry(&clipped));
    }
    let xml = execute(json!({"command":"export","format":"avd","project":mask})).unwrap();
    assert!(xml["xml"].as_str().unwrap().contains("<clip-path "));
    assert_eq!(convert(&mask, false), before);
}

#[test]
fn nested_children_are_promoted_in_paint_order_even_when_listed_before_the_group() {
    let mut before = scene();
    let tracks = before["tracks"].as_array_mut().unwrap();
    tracks[0]["parent"] = json!("base");
    tracks[1]["reverse"] = json!(true);
    tracks[1]["start_ms"] = json!(100);
    tracks.insert(0, layer("first", Some("group"), json!({}), json!({})));
    tracks.insert(
        1,
        layer("base", None, json!({"rotation":15}), json!({"rotation":45})),
    );
    tracks.insert(3, layer("last", Some("base"), json!({}), json!({})));
    tracks.push(layer(
        "nested",
        Some("ink"),
        json!({"scale":[1,2]}),
        json!({}),
    ));
    let after = flatten(&before);
    let out = after["tracks"].as_array().unwrap();
    let ids: Vec<_> = out.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["base", "group", "first", "ink", "last", "nested"]);
    assert_eq!(out[1], before["tracks"][2]);
    assert_eq!(out[2]["parent"], "base");
    assert_eq!(out[3]["parent"], "base");
    assert_eq!(out[5], before["tracks"][5]);
    same_motion(&before, &after);
}

#[test]
fn static_nonuniform_scale_swaps_axes_for_a_quarter_turn() {
    let mut before = scene();
    for i in [0, 1] {
        before["tracks"][0]["keyframes"][i]["pose"]["scale"] = json!([2, 3]);
        before["tracks"][1]["keyframes"][i]["pose"]["rotation"] = json!(90);
    }
    let after = flatten(&before);
    assert!(after["tracks"][1].get("parent").is_none());
    assert_eq!(
        after["tracks"][1]["keyframes"][0]["pose"]["scale"],
        json!([3., 2.])
    );
    same_motion(&before, &after);
}

#[test]
fn moving_pivot_and_translating_child_keep_their_full_path() {
    let mut before = scene();
    before["tracks"][0]["keyframes"][1]["pose"] =
        json!({"translate":[-1,3],"pivot":[2,8],"rotation":430,"scale":[1,3]});
    before["tracks"][1]["keyframes"][0]["pose"] = json!({"translate":[2,4]});
    before["tracks"][1]["keyframes"][1]["pose"] = json!({"translate":[4,1]});
    same_motion(&before, &flatten(&before));
    let sunrise: Value = serde_json::from_str(include_str!("../docs/layers.json")).unwrap();
    let edited = execute(request(
        &sunrise,
        json!([{"op":"flatten_group","track":"sky"}]),
    ))
    .unwrap();
    same_motion(&sunrise, &edited["project"]);
}

#[test]
fn translating_group_updates_independent_translation_only() {
    let mut before = scene();
    for i in [0, 1] {
        before["tracks"][0]["keyframes"][i]["pose"] = json!({"translate":[1,2]});
    }
    before["tracks"][1]["channels"] = json!({
        "translate":[{"at":0,"value":[-1,4]},{"at":0.4,"value":[5,7],"easing":"ease-in"},{"at":1,"value":[0,1]}],
        "opacity":[{"at":0,"value":0.2},{"at":1,"value":1}]
    });
    let after = flatten(&before);
    assert_eq!(
        after["tracks"][1]["channels"]["translate"][1]["value"],
        json!([6., 9.])
    );
    assert_eq!(
        after["tracks"][1]["channels"]["opacity"],
        before["tracks"][1]["channels"]["opacity"]
    );
    same_motion(&before, &after);
}

#[test]
fn group_channels_use_the_active_values_and_refuse_mismatched_motion() {
    let mut before = scene();
    before["tracks"][0]["channels"] = json!({
        "rotation":[{"at":0,"value":30},{"at":0.4,"value":30},{"at":1,"value":30}],
        "translate":[{"at":0,"value":[-1,4],"easing":"ease-in-out"},{"at":1,"value":[0,1]}]
    });
    same_motion(&before, &flatten(&before));
    before["tracks"][0]["channels"]["translate"][0]["easing"] = json!("ease-in");
    let err = execute(request(
        &before,
        json!([{"op":"flatten_group","track":"group"}]),
    ))
    .unwrap_err();
    assert_eq!(err.command, Some(1));
    assert!(err.hint.contains("translate"));
}

#[test]
fn diagnostics_identify_incompatible_group_and_operation() {
    let flatten = json!({"op":"flatten_group","track":"group"});
    let convert = json!({"op":"convert_track","track":"group","mask":true});
    let check = |project: &Value, op: &Value, reason: &str| {
        let ops = json!([{"op":"set_timing","track":"group","start_ms":0},op]);
        let err = execute(request(project, ops)).unwrap_err();
        assert_eq!(err.command, Some(2));
        assert_eq!(err.code, "INVALID_TIMELINE_EDIT");
        assert!(err.hint.contains(reason), "{err:?}");
    };
    let mut before = scene();
    before["tracks"][0]["clip_svg"] = json!(BOX);
    check(&before, &flatten, "clip_svg");
    check(&before, &convert, "clip_svg");
    for (field, value, reason) in [
        ("opacity", json!(0.7), "opacity"),
        ("scale", json!([1, 3]), "shear"),
        ("rotation", json!(180), "rotates"),
        ("translate", json!([1, 2]), "duration"),
    ] {
        let mut p = scene();
        p["tracks"][0]["keyframes"][0]["pose"][field] = value.clone();
        if field == "scale" {
            p["tracks"][0]["keyframes"][1]["pose"][field] = value;
        }
        if field == "translate" {
            p["tracks"][1]["start_ms"] = json!(50);
        }
        check(&p, &flatten, reason);
    }
    let mut p = scene();
    p["tracks"][0]["mask"] = json!(true);
    check(&p, &flatten, "mask");
    p["tracks"].as_array_mut().unwrap().pop();
    p["tracks"][0]["mask"] = json!(false);
    check(&p, &flatten, "child");
    check(&p, &convert, "drawing");
    check(
        &p,
        &json!({"op":"convert_track","track":"group","mask":1}),
        "true",
    );
}

#[test]
fn failed_flatten_does_not_replace_an_in_place_project() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("project.json");
    let mut p = scene();
    p["tracks"][0]["keyframes"][0]["pose"]["opacity"] = json!(0.5);
    let original = p.to_string();
    fs::write(&file, &original).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args([
            "timeline",
            "project.json",
            "--ops",
            r#"[{"op":"flatten_group","track":"group"}]"#,
            "-o",
            "project.json",
            "--force",
        ])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
}
