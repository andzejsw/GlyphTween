use glyphtween::execute;
use kurbo::{BezPath, Shape};
use roxmltree::Document;
use serde_json::{Value, json};

const BOX: &str = "<svg viewBox='0 0 24 24'><path d='M1 1H9V9H1Z' fill='#123'/></svg>";

fn layer(id: &str, svg: &str, pose: Value) -> Value {
    json!({"id":id,"keyframes":[{"at":0,"svg":svg,"pose":pose},{"at":1,"svg":svg,"pose":pose}]})
}

fn scene() -> Value {
    let a = layer("a", BOX, json!({"opacity":0.5}));
    let mut b = layer("b", BOX, json!({"fill":"#fed"}));
    b["channels"] = json!({
        "translate_x":[{"at":0,"value":4},{"at":1,"value":4}],
        "opacity":[{"at":0,"value":0.75},{"at":1,"value":0.75}]
    });
    let mut group = layer("g", BOX, json!({}));
    group["keyframes"][1]["pose"]["rotation"] = json!(60);
    let mut project = json!({"version":2,"duration_ms":1000,"tracks":[b,group,a]});
    for i in [0, 2] {
        project["tracks"][i]["parent"] = json!("g");
    }
    project
}

fn request(project: &Value, op: &Value) -> Value {
    json!({"command":"timeline","project":project,"ops":[op]})
}

fn edit(project: &Value, op: &Value) -> Value {
    execute(request(project, op)).unwrap()["project"].take()
}

fn frame(project: &Value, at: f64) -> String {
    execute(json!({"command":"frame","project":project,"at":at})).unwrap()["svg"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn morph_preserves_animated_parent_and_timing_and_holds_both_endpoints() {
    let mut project = scene();
    project["tracks"][2]["start_ms"] = json!(100);
    project["tracks"][2]["duration_ms"] = json!(800);
    project["tracks"][0]["hidden"] = json!(true);
    for i in [0, 1] {
        project["tracks"][0]["keyframes"][i]["svg"] = json!(BOX.replace("H9V9H1", "L9 5L1 9"));
    }
    let after = edit(
        &project,
        &json!({
            "op":"morph_tracks","track":"a","to":"b","at":0.25,"end":0.75,"easing":"ease-in-out"
        }),
    );
    assert_eq!(after["tracks"].as_array().unwrap().len(), 2);
    assert_eq!(after["tracks"][0], project["tracks"][1]);
    let track = &after["tracks"][1];
    for field in ["id", "parent", "start_ms", "duration_ms"] {
        assert_eq!(track[field], project["tracks"][2][field]);
    }
    let keys = track["keyframes"].as_array().unwrap();
    assert_eq!(keys.len(), 4);
    assert_eq!(keys[0]["svg"], keys[1]["svg"]);
    assert_eq!(keys[2]["svg"], keys[3]["svg"]);
    assert_ne!(keys[0]["svg"], keys[3]["svg"]);
    assert_eq!(keys[1]["easing"], "ease-in-out");
    assert_eq!(keys[1]["at"], 0.25);
    assert_eq!(keys[2]["at"], 0.75);
    let before = frame(&after, 0.2);
    let middle = frame(&after, 0.5);
    let end = frame(&after, 0.8);
    assert!(before.contains(r#"opacity="0.5""#), "{before}");
    let mid = Document::parse(&middle).unwrap();
    let translate: svgtypes::Transform = mid
        .descendants()
        .filter_map(|n| n.attribute("transform"))
        .find(|t| t.starts_with("translate"))
        .unwrap()
        .parse()
        .unwrap();
    assert!((translate.e - 2.).abs() < 1e-10, "{middle}");
    assert!(middle.contains(r##"fill="#888888""##), "{middle}");
    assert!(end.contains("translate(4 0)"), "{end}");
    assert!(end.contains(r#"opacity="0.75""#));
    assert!(end.contains(r##"fill="#ffeedd""##));
}

#[test]
fn morph_animates_stroke_paint_width_and_transforms_and_can_retain_target() {
    let stroke = "<svg viewBox='0 0 24 24'><path d='M2 2L8 9' fill='none' stroke='#123'/></svg>";
    let a = layer("a", stroke, json!({"rotation":30,"stroke_width":3}));
    let b = layer(
        "b",
        stroke,
        json!({"rotation":90,"stroke":"#fed","stroke_width":5,"scale":[2,1],"pivot":[5,7]}),
    );
    let project = json!({"version":2,"duration_ms":1000,"tracks":[a,b]});
    let after = edit(
        &project,
        &json!({"op":"morph_tracks","track":"a","to":"b","keep_target":true}),
    );
    assert_eq!(after["tracks"][1], project["tracks"][1]);
    let mid = frame(&after, 0.5);
    for expected in [
        "rotate(60)",
        "scale(1.5 1)",
        "translate(2.5 3.5)",
        r#"stroke-width="4""#,
        r##"stroke="#888888""##,
    ] {
        assert!(mid.contains(expected), "{expected} in {mid}");
    }
}

#[test]
fn booleans_use_shared_parent_coordinates_and_first_operand_paint() {
    let project = scene();
    for (operation, area) in [
        ("union", 96.),
        ("subtract", 32.),
        ("intersect", 32.),
        ("exclude", 64.),
    ] {
        let after = edit(
            &project,
            &json!({"op":"boolean_tracks","operation":operation,"tracks":["a","b"]}),
        );
        assert_eq!(after["tracks"][0], project["tracks"][1]);
        let source = &after["tracks"][1];
        assert_eq!(source["parent"], "g");
        assert_eq!(source["id"], "a");
        let key = &source["keyframes"][0];
        assert_eq!(key["pose"]["opacity"], 0.5);
        let svg = key["svg"].as_str().unwrap();
        let doc = Document::parse(svg).unwrap();
        let path = doc.descendants().find(|n| n.has_tag_name("path")).unwrap();
        assert_eq!(path.attribute("fill"), Some("#112233"));
        let bez = BezPath::from_svg(path.attribute("d").unwrap()).unwrap();
        assert!(
            (bez.area().abs() - area).abs() < 0.001,
            "{operation}: {svg}"
        );
        if operation == "subtract" {
            assert!((bez.bounding_box().x1 - 5.).abs() < 0.001);
        }
    }
    let reversed = edit(
        &project,
        &json!({"op":"boolean_tracks","operation":"subtract","tracks":["b","a"],"keep_target":true}),
    );
    assert_eq!(reversed["tracks"][2], project["tracks"][2]);
    assert_eq!(
        reversed["tracks"][0]["keyframes"][0]["pose"]["opacity"],
        0.75
    );
    assert!(reversed["tracks"][0].get("channels").is_none());
    assert!(
        reversed["tracks"][0]["keyframes"][0]["svg"]
            .as_str()
            .unwrap()
            .contains("#ffeedd")
    );
}

#[test]
fn unsafe_edits_fail_at_the_matching_operation() {
    let morph = json!({"op":"morph_tracks","track":"a","to":"b"});
    let check = |project: &Value, op: &Value, reason: &str| {
        let error = execute(request(project, op)).unwrap_err();
        assert_eq!(error.command, Some(1));
        assert_eq!(error.code, "INVALID_TIMELINE_EDIT");
        assert!(error.hint.contains(reason), "{error:?}");
    };
    for (patch, reason) in [
        (json!({"to":"a"}), "once"),
        (json!({"at":0.6,"end":0.4}), "at < end"),
        (json!({"keep_target":"maybe"}), "boolean"),
        (json!({"to":"missing"}), "existing"),
    ] {
        let mut op = morph.clone();
        op.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        check(&scene(), &op, reason);
    }
    let boolean = json!({"op":"boolean_tracks","tracks":["a","b"],"operation":"union"});
    for op in [&morph, &boolean] {
        let mut p = scene();
        p["tracks"][0]["channels"]["opacity"][1]["value"] = json!(0.9);
        check(&p, op, "static");
        let mut p = scene();
        p["tracks"][2]["keyframes"][1]["svg"] = json!(BOX.replace("H9", "H7"));
        check(&p, op, "static");
        let mut p = scene();
        p["tracks"][0]["parent"] = Value::Null;
        check(&p, op, "parent");
        let mut p = scene();
        p["tracks"][2]["clip_svg"] = json!(BOX);
        check(&p, op, "unclipped");
        let mut p = scene();
        p["tracks"]
            .as_array_mut()
            .unwrap()
            .push(layer("child", BOX, json!({})));
        p["tracks"][3]["parent"] = json!("a");
        check(&p, op, "children");
    }
}

#[test]
fn align_uses_curve_extrema_and_parent_space_without_changing_paint() {
    let mut p = scene();
    p["tracks"][0]["channels"]["opacity"][1]["value"] = json!(0.9);
    let after = edit(
        &p,
        &json!({"op":"align_tracks","tracks":["a","b"],"edge":"left"}),
    );
    let b = &after["tracks"][0];
    assert_eq!(b["channels"]["translate_x"][0]["value"], 0.);
    assert_eq!(b["channels"]["translate_x"][1]["value"], 0.);
    assert_eq!(
        b["channels"]["opacity"],
        p["tracks"][0]["channels"]["opacity"]
    );
    assert_eq!(b["keyframes"], p["tracks"][0]["keyframes"]);
    assert_eq!(after["tracks"][1], p["tracks"][1]);
    let after = edit(
        &p,
        &json!({"op":"align_tracks","tracks":["b","a"],"edge":"right","reference":"first"}),
    );
    assert_eq!(
        after["tracks"][2]["keyframes"][0]["pose"]["translate"],
        json!([4., 0.])
    );
    let after = edit(
        &p,
        &json!({"op":"align_tracks","tracks":["a","b"],"edge":"center_x"}),
    );
    assert_eq!(
        after["tracks"][2]["keyframes"][1]["pose"]["translate"],
        json!([2., 0.])
    );
    assert_eq!(
        after["tracks"][0]["channels"]["translate_x"][1]["value"],
        2.
    );

    // The cubic reaches y=6, not the y=8 control hull. Rotate 90 degrees
    // around (1,1) after scaling X, then align to a nonzero viewBox center.
    let arch =
        "<svg viewBox='10 20 24 24'><path d='M0 0C0 8 8 8 8 0' fill='none' stroke='red'/></svg>";
    let a = layer(
        "a",
        arch,
        json!({"rotation":90,"scale":[2,1],"pivot":[1,1]}),
    );
    let p = json!({"version":2,"duration_ms":100,"tracks":[a]});
    let after = edit(
        &p,
        &json!({"op":"align_tracks","tracks":["a"],"edge":"center","reference":"canvas"}),
    );
    let pose = &after["tracks"][0]["keyframes"][0]["pose"];
    assert_eq!(pose["translate"], json!([23., 25.]));
    assert_eq!(pose["rotation"], 90);
}

#[test]
fn distribute_sorts_by_position_and_leaves_endpoints_and_paint_order() {
    let a = layer("a", BOX, json!({}));
    let b = layer("b", BOX, json!({"translate":[10,7]}));
    let c = layer(
        "c",
        &BOX.replace("H9V9", "H5V5"),
        json!({"translate":[32,32]}),
    );
    let p = json!({"version":2,"duration_ms":100,"tracks":[b,c,a]});
    for (axis, spacing, want) in [
        ("x", "centers", json!([15., 7.])),
        ("y", "centers", json!([10., 15.])),
        ("x", "gaps", json!([16., 7.])),
        ("y", "gaps", json!([10., 16.])),
    ] {
        let out = edit(
            &p,
            &json!({"op":"distribute_tracks","tracks":["b","a","c"],"axis":axis,"spacing":spacing}),
        );
        assert_eq!(out["tracks"][0]["keyframes"][0]["pose"]["translate"], want);
        assert_eq!(out["tracks"][1], p["tracks"][1]);
        assert_eq!(out["tracks"][2], p["tracks"][2]);
    }
}

#[test]
fn layout_rejects_invalid_selections_axes_and_negative_gaps() {
    let p = scene();
    for op in [
        json!({"op":"align_tracks","tracks":["a"],"reference":"canvas","edge":"center"}),
        json!({"op":"align_tracks","tracks":["a"],"edge":"unknown"}),
        json!({"op":"align_tracks","tracks":[],"edge":"center"}),
        json!({"op":"align_tracks","tracks":["a","a"],"edge":"left"}),
        json!({"op":"distribute_tracks","tracks":["a","b"],"axis":"x"}),
    ] {
        assert_eq!(
            execute(request(&p, &op)).unwrap_err().code,
            "INVALID_TIMELINE_EDIT"
        );
    }
    let mut p = scene();
    let mut c = layer("c", BOX, json!({}));
    c["parent"] = json!("g");
    p["tracks"].as_array_mut().unwrap().push(c);
    for (axis, spacing) in [("z", "centers"), ("y", "intervals"), ("x", "gaps")] {
        let op =
            json!({"op":"distribute_tracks","tracks":["a","b","c"],"axis":axis,"spacing":spacing});
        assert_eq!(
            execute(request(&p, &op)).unwrap_err().code,
            "INVALID_TIMELINE_EDIT"
        );
    }
}

#[test]
fn malformed_intermediate_operands_cannot_disappear_into_a_new_track() {
    let a = layer("a", BOX, json!({}));
    let project = json!({"version":2,"duration_ms":100,"tracks":[a]});
    let mut b = layer("b", BOX, json!({}));
    let different = layer("b", &BOX.replace("24 24", "32 32"), json!({}));
    let mut bad = vec![different];
    for channel in [
        json!({"opacity":[]}),
        json!({"translate_x":[[0,2],[1,2]]}),
        json!({"opacity":[{"at":0,"value":1,"easing":"bogus"},{"at":1,"value":1}]}),
        json!({"scale":[{"at":0,"value":[2,2]},{"at":1,"value":[2,2]}],"scale_x":[{"at":0,"value":2},{"at":1,"value":2}]}),
    ] {
        b["channels"] = channel;
        bad.push(b.clone());
    }
    for track in bad {
        for op in [
            json!({"op":"morph_tracks","track":"a","to":"b"}),
            json!({"op":"boolean_tracks","tracks":["a","b"],"operation":"union"}),
        ] {
            let err = execute(json!({"command":"timeline","project":project,"ops":[
                {"op":"add_track","track":track}, op
            ]}))
            .unwrap_err();
            assert_eq!(err.command, Some(2), "{err:?}");
        }
    }
}

#[test]
fn multiple_cutters_are_consumed_in_one_operation() {
    let mut project = scene();
    let mut c = layer("c", BOX, json!({"translate":[-2,0]}));
    c["parent"] = json!("g");
    project["tracks"].as_array_mut().unwrap().push(c);
    let after = edit(
        &project,
        &json!({
            "op":"boolean_tracks","tracks":["a","c","b"],"operation":"subtract"
        }),
    );
    assert_eq!(after["tracks"].as_array().unwrap().len(), 2);
    assert_eq!(after["tracks"][1]["id"], "a");
    let svg = after["tracks"][1]["keyframes"][0]["svg"].as_str().unwrap();
    let doc = Document::parse(svg).unwrap();
    let path = doc.descendants().find(|n| n.has_tag_name("path")).unwrap();
    let bez = BezPath::from_svg(path.attribute("d").unwrap()).unwrap();
    assert!(bez.area().abs() < 1e-8);
}
