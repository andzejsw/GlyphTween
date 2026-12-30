use glyphtween::execute;
use kurbo::Affine;
use roxmltree::Document;
use serde_json::{Value, json};

const SVG: &str = "<svg viewBox='0 0 24 24'><path d='M1 1L4 2V6Z'/></svg>";
const PAIR: &str = "<svg viewBox='0 0 24 24'><path d='M1 1L4 2V6Z'/><path d='M8 3H12V6Z'/></svg>";

fn track(id: &str, parent: Option<&str>, pose: Value) -> Value {
    let svg = if id == "ink" {
        SVG.replace("<path", "<path fill='#fa1234'")
    } else {
        SVG.to_owned()
    };
    json!({"id":id, "parent":parent, "keyframes":[
        {"at":0, "svg":svg, "pose":pose, "easing":"ease-in-out"},
        {"at":1, "svg":svg, "pose":pose}
    ]})
}

fn scene() -> Value {
    json!({"version":2,"duration_ms":1000,"tracks":[
        track("ink",Some("layer"),json!({"translate":[0,3]})),
        track("dest",None,json!({})),
        track("layer",Some("base"),json!({"translate":[2,1]})),
        track("base",None,json!({})),
        track("dot",Some("ink"),json!({"opacity":0.5})),
        track("edge",Some("layer"),json!({}))
    ]})
}

fn request(project: &Value, ops: Value) -> Value {
    json!({"command":"timeline","project":project,"ops":ops})
}

fn edit(project: &Value, ops: Value) -> Value {
    execute(request(project, ops)).unwrap()["project"].take()
}

fn frame(project: &Value, at: f64) -> String {
    execute(json!({"command":"frame","project":project,"at":at})).unwrap()["svg"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn published_layer_examples_run_on_the_supplied_projects() {
    let sunrise: Value = serde_json::from_str(include_str!("../docs/layers.json")).unwrap();
    let mut recipes = include_str!("../docs/layers.md")
        .split("```json")
        .skip(1)
        .map(|block| serde_json::from_str::<Value>(block.split_once("```").unwrap().0).unwrap());
    let preview = edit(&sunrise, recipes.next().unwrap());
    assert_eq!(frame(&preview, 0.5).matches("<path ").count(), 2);
    let detached = edit(&sunrise, recipes.next().unwrap());
    assert!(detached["tracks"][1]["parent"].is_null());
    let bars = execute(recipes.next().unwrap()).unwrap()["project"].take();
    assert_eq!(frame(&bars, 0.5).matches("<path ").count(), 1);
    let separate = edit(&bars, recipes.next().unwrap());
    assert_eq!(frame(&separate, 0.5).matches("<path ").count(), 2);
    let clipped = edit(&sunrise, recipes.next().unwrap());
    assert!(frame(&clipped, 0.5).contains("<clipPath"));
}

#[test]
fn copy_interleaved_subtree_preserves_external_parent_and_internal_paint_order() {
    let mut before = scene();
    before["tracks"][2]["mask"] = true.into();
    before["tracks"][0]["channels"] =
        json!({"scale":[{"at":0,"value":[1,2]},{"at":1,"value":[2,1]}]});
    before["tracks"][4]["hidden"] = true.into();
    let after = edit(
        &before,
        json!([{"op":"duplicate_group","track":"layer","new_id":"copy"}]),
    );
    let out = after["tracks"].as_array().unwrap();
    assert_eq!(out.len(), 10);
    assert_eq!(&out[..6], before["tracks"].as_array().unwrap());
    for (i, (j, id, parent)) in [
        (0, "copy/ink", "copy"),
        (2, "copy", "base"),
        (4, "copy/dot", "copy/ink"),
        (5, "copy/edge", "copy"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut expected = before["tracks"][j].clone();
        expected["id"] = id.into();
        expected["parent"] = parent.into();
        assert_eq!(out[i + 6], expected);
    }
    let svg = frame(&after, 0.5);
    assert!(svg.contains("url(#clip2)") && svg.contains("url(#clip7)"));
}

#[test]
fn copy_checks_generated_id_collisions_and_capacity() {
    let mut before = scene();
    let ops = json!([{"op":"duplicate_group","track":"layer","new_id":"copy"}]);
    before["tracks"][1]["id"] = "copy/dot".into();
    let error = execute(request(&before, ops.clone())).unwrap_err();
    assert_eq!(error.command, Some(1));
    assert!(error.hint.contains("unique"));
    let tracks = before["tracks"].as_array_mut().unwrap();
    tracks.extend((0..120).map(|i| track(&i.to_string(), None, json!({}))));
    let error = execute(request(&before, ops)).unwrap_err();
    assert!(error.hint.contains("128"));
}

#[test]
fn visibility_hides_nested_art_and_clip_definitions_without_overwriting_child_flags() {
    let mut before = scene();
    before["tracks"][0]["clip_svg"] = SVG.into();
    before["tracks"][5]["hidden"] = true.into();
    let hidden = edit(
        &before,
        json!([{"op":"set_visibility","track":"layer","visible":false}]),
    );
    assert_eq!(hidden["tracks"][2]["hidden"], true);
    let animated = execute(json!({"command":"export","format":"svg","project":hidden})).unwrap();
    for svg in [
        frame(&hidden, 0.5),
        animated["svg"].as_str().unwrap().to_owned(),
    ] {
        assert_eq!(svg.matches("<path ").count(), 2);
        assert!(!svg.contains("clipPath"));
    }
    let shown = edit(
        &hidden,
        json!([{"op":"set_visibility","track":"layer","visible":true}]),
    );
    assert_eq!(shown, before);
    let flat = edit(&hidden, json!([{"op":"flatten_group","track":"layer"}]));
    assert_eq!(frame(&flat, 0.5), frame(&hidden, 0.5));
}

// Inspect the ink's world matrix even when its new parent changes paint order.
fn world(scene: &Value, t: f64) -> Affine {
    let svg = frame(scene, t);
    Document::parse(&svg)
        .unwrap()
        .descendants()
        .find(|n| n.attribute("fill") == Some("#fa1234"))
        .unwrap()
        .ancestors()
        .filter_map(|n| n.attribute("transform"))
        .fold(Affine::IDENTITY, |local, text| {
            let m: svgtypes::Transform = text.parse().unwrap();
            Affine::new([m.a, m.b, m.c, m.d, m.e, m.f]) * local
        })
}

fn compare(before: &Value, after: &Value) {
    for t in [0., 0.081, 0.239, 0.5, 0.7, 0.919, 1.] {
        let (a, b) = (world(before, t), world(after, t));
        for (x, y) in a.as_coeffs().into_iter().zip(b.as_coeffs()) {
            assert!((x - y).abs() < 1e-9, "t={t} {a:?} vs {b:?}");
        }
    }
}

fn move_ink(project: &Value, parent: Option<&str>) -> Value {
    edit(
        project,
        json!([{"op":"reparent_track","track":"ink","parent":parent}]),
    )
}

#[test]
fn reparent_inverts_parent_rotation_before_unequal_scales_and_keeps_descendants() {
    let mut before = scene();
    before["tracks"][0]["keyframes"][1]["pose"] =
        json!({"translate":[-4,2],"scale":[1,3],"pivot":[7,5]});
    before["tracks"][2] = track(
        "layer",
        Some("base"),
        json!({"rotation":117,"scale":[1.25,1.25],"pivot":[2,6]}),
    );
    before["tracks"][1] = track(
        "dest",
        None,
        json!({"rotation":27,"translate":[3,-2],"pivot":[4,8],"scale":[1,3]}),
    );
    before["tracks"][1]["channels"] = json!({"scale_x":[{"at":0,"value":2},{"at":1,"value":2}],
        "pivot_y":[{"at":0,"value":1},{"at":1,"value":1}]});
    let after = move_ink(&before, Some("dest"));
    assert_eq!(after["tracks"][0]["parent"], "dest");
    assert_eq!(after["tracks"][4], before["tracks"][4]);
    compare(&before, &after);
    let root = move_ink(&after, None);
    assert!(root["tracks"][0].get("parent").is_none());
    compare(&before, &root);
}

#[test]
fn reparent_follows_synchronized_animated_destination_and_skips_shared_ancestors() {
    let mut before = scene();
    before["tracks"][1]["parent"] = "base".into();
    before["tracks"][1]["keyframes"][1]["pose"] =
        json!({"rotation":270,"pivot":[3,4],"translate":[9,-2]});
    before["tracks"][0]["keyframes"][1]["pose"] = json!({"translate":[4,2]});
    before["tracks"][3]["channels"] =
        json!({"scale_y":[{"at":0,"value":0},{"at":0.1,"value":2},{"at":1,"value":1}]});
    compare(&before, &move_ink(&before, Some("dest")));
}

#[test]
fn fixed_offsets_shift_scalar_channels_and_use_pose_values_on_the_other_axis() {
    let mut before = scene();
    before["tracks"][0]["channels"] = json!({"translate_x":[{"at":0,"value":2},{"at":0.3,"value":5},{"at":1,"value":7}],
        "pivot_y":[{"at":0,"value":3},{"at":1,"value":2}]});
    before["tracks"][2]["channels"] =
        json!({"translate_y":[{"at":0,"value":-4},{"at":1,"value":-4}]});
    before["tracks"][1] = track("dest", None, json!({"translate":[1,2]}));
    let after = move_ink(&before, Some("dest"));
    assert_eq!(
        after["tracks"][0]["channels"]["translate_x"][1]["value"],
        6.
    );
    assert_eq!(
        after["tracks"][0]["keyframes"][0]["pose"]["translate"],
        json!([0., -3.])
    );
    compare(&before, &after);
    compare(
        &before,
        &edit(&before, json!([{"op":"flatten_group","track":"layer"}])),
    );
}

#[test]
fn reparent_rejects_cycles_singular_scales_shear_and_incompatible_clocks() {
    for (parent, pose, reason) in [
        ("dot", json!({}), "cycle"),
        ("dest", json!({"scale":[0,1]}), "nonzero"),
        ("dest", json!({"scale":[1,3],"rotation":30}), "shear"),
        ("dest", json!({"scale":[2,2]}), "constant"),
        ("dest", json!({"translate":[2,2]}), "duration"),
    ] {
        let mut before = scene();
        before["tracks"][1]["keyframes"][1]["pose"] = pose.clone();
        if matches!(reason, "shear" | "nonzero") {
            before["tracks"][1]["keyframes"][0]["pose"] = pose;
        }
        let ops = json!([{"op":"set_timing","track":"ink","start_ms":50},
            {"op":"reparent_track","track":"ink","parent":parent}]);
        let error = execute(request(&before, ops)).unwrap_err();
        assert_eq!(error.command, Some(2));
        assert!(error.hint.contains(reason), "{error:?}");
    }
}

#[test]
fn geometry_recipes_edit_all_keys_with_track_fields_unchanged() {
    let mut before = scene();
    before["tracks"][0]["keyframes"][0]["svg"] = PAIR.into();
    before["tracks"][0]["keyframes"][1]["svg"] = PAIR.replace("H12", "H17").into();
    before["tracks"][0]["channels"] = json!({"opacity":[{"at":0,"value":0.25},{"at":1,"value":1}]});
    for ops in [
        json!([{"op":"combine","path":1},{"op":"transform","subpath":2,"matrix":[1,0,0,1,1,2]}]),
        json!([{"op":"separate"},{"op":"reverse","path":2}]),
    ] {
        let after = edit(
            &before,
            json!([{"op":"edit_paths","track":"ink","ops":ops}]),
        );
        for key in before["tracks"][0]["keyframes"].as_array_mut().unwrap() {
            key["svg"] =
                execute(json!({"command":"edit","svg":key["svg"],"ops":ops})).unwrap()["svg"]
                    .take();
        }
        assert_eq!(before, after);
    }
}

#[test]
fn nested_geometry_errors_keep_outer_operation_inner_edit_and_key_context() {
    let ops = json!([{"op":"set_key","track":"ink","index":1,"svg":PAIR},
        {"op":"edit_paths","track":"ink","ops":[{"op":"reverse"},{"op":"combine"}]}]);
    let err = execute(request(&scene(), ops)).unwrap_err();
    assert_eq!(err.command, Some(2));
    assert_eq!(err.path, Some(1));
    for text in ["ink", "Key 2", "Edit 2"] {
        assert!(err.hint.contains(text), "{err:?}");
    }
}
