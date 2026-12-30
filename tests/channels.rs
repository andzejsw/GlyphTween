use glyphtween::execute;
use resvg::{tiny_skia, usvg};
use serde_json::{Value, json};

fn base() -> Value {
    serde_json::from_str(include_str!("../docs/motion.json")).unwrap()
}
fn ops() -> Value {
    serde_json::from_str(include_str!("../docs/channels.json")).unwrap()
}
fn edit(project: &Value, ops: Value) -> Value {
    execute(json!({"command":"timeline","project":project,"ops":ops})).unwrap()["project"].take()
}
fn export(project: &Value, format: &str) -> String {
    execute(json!({"command":"export","project":project,"format":format})).unwrap()
        [if format == "svg" { "svg" } else { "xml" }]
    .as_str()
    .unwrap()
    .into()
}
fn frame(input: &Value, t: f64) -> String {
    let key = if input.is_string() { "svg" } else { "project" };
    execute(json!({"command":"frame",(key):input,"at":t})).unwrap()["svg"]
        .as_str()
        .unwrap()
        .into()
}
fn pixels(svg: &str) -> tiny_skia::Pixmap {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(120, 120).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(5., 5.),
        &mut image.as_mut(),
    );
    image
}
fn agree(project: &Value) {
    let exported = Value::String(export(project, "svg"));
    for i in 0..=40 {
        let t = f64::from(i) / 40.;
        let left = pixels(&frame(project, t));
        let right = pixels(&frame(&exported, t));
        let error = left
            .data()
            .iter()
            .zip(right.data())
            .map(|(a, b)| usize::from(a.abs_diff(*b)))
            .sum::<usize>();
        assert!(error < 80, "project/SVG discrepancy {error} at {t}");
    }
}
#[test]
fn disjoint_trim_motion_keeps_exact_interval_easing() {
    let mut p: Value = serde_json::from_str(include_str!("../docs/trace.json")).unwrap();
    p["tracks"][0]["channels"] = json!({
        "trim_start":[{"at":0,"value":0.02,"easing":"ease-in"},{"at":0.5,"value":0.15},{"at":1,"value":0.15}],
        "trim_end":[{"at":0,"value":0.5},{"at":0.5,"value":0.5,"easing":"ease-out"},{"at":1,"value":0.9}]
    });
    let svg = export(&p, "svg");
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let dash = xml
        .descendants()
        .find(|n| n.attribute("attributeName") == Some("stroke-dasharray"))
        .unwrap();
    assert_eq!(dash.attribute("keyTimes"), Some("0;0.5;1"));
    assert_eq!(dash.attribute("calcMode"), Some("spline"));
    agree(&p);
}

#[test]
fn independent_easing_preserves_morph_keys_and_round_trips() {
    let input = base();
    let project = edit(&input, ops());
    assert_eq!(
        project["tracks"][0]["keyframes"],
        input["tracks"][0]["keyframes"]
    );
    let animated = export(&project, "svg");
    let doc = roxmltree::Document::parse(&animated).unwrap();
    for (attr, times) in [
        ("transform", "0;0.6;1"),
        ("opacity", "0;0.7;1"),
        ("fill", "0;0.4;1"),
        ("d", "0;1"),
    ] {
        let elem = doc
            .descendants()
            .find(|n| n.attribute("attributeName") == Some(attr))
            .unwrap();
        assert_eq!(elem.attribute("keyTimes"), Some(times));
    }
    assert!(frame(&project, 0.3).contains("rotate(67.5)"));
    assert!(frame(&project, 0.85).contains("opacity=\"0.75\""));
    agree(&project);
    let avd = export(&project, "avd");
    for name in ["rotation", "fillColor", "alpha", "pathData"] {
        assert!(
            avd.contains(&format!("propertyName=\"{name}\"")),
            "{name} in {avd}"
        );
    }
    let clear: Vec<_> = ["rotation", "fill", "opacity"]
        .into_iter()
        .map(|name| json!({"op":"clear_channel","track":"badge","property":name}))
        .collect();
    assert_eq!(edit(&project, json!(clear)), input);
}

#[test]
fn reversed_partial_track_holds_transform_and_paint_endpoints() {
    let mut p = edit(&base(), ops());
    let track = &mut p["tracks"][0];
    track["start_ms"] = json!(100);
    track["duration_ms"] = json!(300);
    track["reverse"] = json!(true);
    let channels = &mut track["channels"];
    channels["translate"] = json!([{"at":0,"value":[-2,0]},{"at":1,"value":[1,1]}]);
    channels["pivot"] = json!([{"at":0,"value":[12,12]},{"at":1,"value":[13,12]}]);
    channels["scale"] = json!([{"at":0,"value":[1,1]},{"at":1,"value":[0.8,0.9]}]);
    channels["fill_opacity"] = json!([{"at":0,"value":1},{"at":1,"value":0.5}]);
    assert_eq!(frame(&p, 0.), frame(&p, 0.2));
    assert_eq!(frame(&p, 1.), frame(&p, 0.8));
    let mid = frame(&p, 0.62);
    let angle: f64 = mid
        .split_once("rotate(")
        .unwrap()
        .1
        .split_once(')')
        .unwrap()
        .0
        .parse()
        .unwrap();
    assert!((angle - 67.5).abs() < 1e-10, "{mid}");
    agree(&p);
}

#[test]
fn trim_channels_preserve_independent_dash_length_and_phase() {
    let mut p = base();
    let track = &mut p["tracks"][0];
    for key in track["keyframes"].as_array_mut().unwrap() {
        key["svg"] =
            json!("<svg viewBox='0 0 24 24'><path fill='none' stroke='#000' d='M2 12H22'/></svg>");
    }
    track["channels"] = json!({
        "stroke":[{"at":0,"value":"#000000"},{"at":1,"value":"#cccccc"}],
        "stroke_width":[{"at":0,"value":2},{"at":1,"value":4}],
        "stroke_opacity":[{"at":0,"value":1},{"at":1,"value":0.5}],
        "trim_end":[{"at":0,"value":0.3},{"at":0.5,"value":0.7},{"at":1,"value":0.9}],
        "trim_offset":[{"at":0,"value":0,"easing":"accelerate"},{"at":1,"value":0.1}]
    });
    let mid = frame(&p, 0.5);
    assert!(
        mid.contains("stroke-width=\"3\"") && mid.contains("stroke-opacity=\"0.75\""),
        "{mid}"
    );
    agree(&p);
    p["tracks"][0]["channels"]["trim_start"] = json!([{"at":0,"value":0},{"at":1,"value":0.2}]);
    assert!(export(&p, "svg").contains("stroke-dasharray"));
    assert!(export(&p, "avd").contains("trimPathStart"));
    let mut invalid = p.clone();
    invalid["tracks"][0]["channels"]["trim_start"][1]["value"] = json!(0.95);
    let e = execute(json!({"command":"export","project":invalid})).unwrap_err();
    assert!(
        e.hint.contains("trim_start") && e.hint.contains("trim_end"),
        "{e:?}"
    );
    let c = &mut p["tracks"][0]["channels"];
    c["trim_end"] = json!([{"at":0,"value":0.3},{"at":1,"value":0.9}]);
    c["trim_offset"][0]
        .as_object_mut()
        .unwrap()
        .remove("easing");
    agree(&p);
    assert!(export(&p, "avd").contains("trimPathStart"));
}

#[test]
fn invalid_first_edit_is_reported_even_when_replaced_in_the_same_recipe() {
    let good = ops()[0].clone();
    let mut bad = good.clone();
    bad["keys"][0]["easing"] = json!("typo");
    let e = execute(json!({"command":"timeline","project":base(),"ops":[bad,good]})).unwrap_err();
    for clue in ["badge", "rotation", "Key 1"] {
        assert!(e.hint.contains(clue), "{e:?}");
    }
    assert!(execute(json!({"command":"timeline","project":base(),"ops":[{"op":"clear_channel","track":"badge","property":"fill"}]})).is_err());
}

#[test]
fn trim_follows_morph_with_independent_clocks() {
    let mut p: Value = serde_json::from_str(include_str!("../docs/trace.json")).unwrap();
    let svg = export(&p, "svg");
    assert!(svg.contains(r#"pathLength="1""#));
    assert!(!frame(&p, 0.5).contains("pathLength"));
    let avd = export(&p, "avd");
    for key in [
        "pathData",
        "trimPathEnd",
        "trimPathStart",
        "translateX",
        "translateY",
    ] {
        assert!(avd.contains(&format!("propertyName=\"{key}\"")), "{key}");
    }
    let exported = Value::String(svg);
    for i in 0..=80 {
        let t = f64::from(i) / 80.;
        let left = pixels(&frame(&p, t));
        let right = pixels(&frame(&exported, t));
        let error = left
            .data()
            .iter()
            .zip(right.data())
            .map(|(a, b)| usize::from(a.abs_diff(*b)))
            .sum::<usize>();
        assert!(error < 1450, "normalized dash mismatch {error} at {t}");
    }
    // Valid endpoints do not guarantee that the start stays behind the end.
    let c = &mut p["tracks"][0]["channels"];
    c["trim_start"] = json!([{"at":0,"value":0,"easing":"decelerate"},{"at":1,"value":0.8}]);
    c["trim_end"] = json!([{"at":0,"value":0.1,"easing":"accelerate"},{"at":1,"value":1}]);
    let e = execute(json!({"command":"export","project":p})).unwrap_err();
    assert!(e.hint.contains("mark") && e.hint.contains("trim_start"));
}

#[test]
fn offset_with_coincident_trim_ends_stays_empty_and_bounded() {
    let mut p: Value = serde_json::from_str(include_str!("../docs/trace.json")).unwrap();
    let channels = &mut p["tracks"][0]["channels"];
    channels["trim_start"] =
        json!([{"at":0,"value":0.1,"easing":"ease-in-out"},{"at":1,"value":0.7}]);
    channels["trim_end"] = channels["trim_start"].clone();
    channels["trim_offset"] = json!([{"at":0,"value":0},{"at":1,"value":0.2}]);
    let svg = Value::String(export(&p, "svg"));
    for at in [0., 0.38, 1.] {
        assert!(
            pixels(&frame(&svg, at))
                .data()
                .iter()
                .all(|byte| *byte == 0)
        );
    }
    channels_with_many_keys(&mut p);
    let e = execute(json!({"command":"export","project":p})).unwrap_err();
    assert!(
        e.hint.contains("256 dash keys") && e.hint.contains("mark"),
        "{e:?}"
    );
}

fn channels_with_many_keys(p: &mut Value) {
    for (shift, name) in [(0, "trim_start"), (1, "trim_end")] {
        p["tracks"][0]["channels"][name] = Value::Array(
            (0..=200)
                .map(|i| {
                    let at = if i == 0 {
                        0.
                    } else if i == 200 {
                        1.
                    } else {
                        f64::from(2 * i + shift) / 400.
                    };
                    json!({"at":at,"value":0.5*f64::from(shift)+0.1*at})
                })
                .collect(),
        );
    }
}
