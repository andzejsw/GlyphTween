use glyphtween::execute;
use resvg::{tiny_skia, usvg};
use serde_json::{Value, json};

const ANDROID: &str = "http://schemas.android.com/apk/res/android";

fn project() -> Value {
    let mut p: Value = serde_json::from_str(include_str!("../docs/motion.json")).unwrap();
    p["duration_ms"] = json!(1000);
    p["tracks"][0]["channels"] = json!({
        "translate_x": [{"at":0,"value":-2,"easing":"accelerate"},{"at":1,"value":2}],
        "translate_y": [{"at":0,"value":1},{"at":0.25,"value":-2},{"at":1,"value":1}],
        "pivot_x": [{"at":0,"value":10},{"at":1,"value":14}],
        "pivot_y": [{"at":0,"value":11,"easing":"decelerate"},{"at":1,"value":13}],
        "scale_x": [{"at":0,"value":1},{"at":0.75,"value":0.625},{"at":1,"value":1}],
        "scale_y": [{"at":0,"value":0.5},{"at":1,"value":1.5}],
        "rotation": [{"at":0,"value":0},{"at":1,"value":90}]
    });
    p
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
    let mut image = tiny_skia::Pixmap::new(96, 96).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(4., 4.),
        &mut image.as_mut(),
    );
    image
}

#[test]
fn independent_axes_survive_svg_export_reversal_and_holds() {
    let mut p = project();
    let mid = frame(&p, 0.5);
    for transform in [
        "translate(-1 -1)",
        "translate(12 12.5)",
        "rotate(45)",
        "scale(0.75 1)",
        "translate(-12 -12.5)",
    ] {
        assert!(mid.contains(transform), "{mid}");
    }
    let forward = p.clone();
    let track = &mut p["tracks"][0];
    track["start_ms"] = json!(250);
    track["duration_ms"] = json!(500);
    track["reverse"] = json!(true);
    let svg =
        execute(json!({"command":"export","format":"svg","project":p})).unwrap()["svg"].take();
    let doc = roxmltree::Document::parse(svg.as_str().unwrap()).unwrap();
    for (kind, times) in [
        ("translate", "0;0.25;0.625;0.75;1"),
        ("scale", "0;0.25;0.375;0.75;1"),
    ] {
        assert!(
            doc.descendants().any(
                |n| n.attribute("type") == Some(kind) && n.attribute("keyTimes") == Some(times)
            )
        );
    }
    for i in 0..=32 {
        let t = f64::from(i) / 32.;
        let expected = pixels(&frame(&forward, (1.5 - 2. * t).clamp(0., 1.)));
        for source in [&p, &svg] {
            let actual = pixels(&frame(source, t));
            let diff = actual
                .data()
                .iter()
                .zip(expected.data())
                .map(|(x, y)| usize::from(x.abs_diff(*y)))
                .sum::<usize>();
            assert!(diff < 80, "pixel difference {diff} at {t}");
        }
    }
}

#[test]
fn all_nested_tracks_can_be_sampled_with_split_svg_transforms() {
    let mut p = project();
    let tracks: Vec<_> = (0usize..128)
        .map(|i| {
            let mut track = p["tracks"][0].clone();
            track["id"] = json!(i.to_string());
            track["parent"] = json!(i.checked_sub(1).map(|parent| parent.to_string()));
            track
        })
        .collect();
    p["tracks"] = json!(tracks);
    let svg =
        execute(json!({"command":"export","format":"svg","project":p})).unwrap()["svg"].take();
    let sampled = frame(&svg, 0.5);
    assert_eq!(sampled.matches("<path ").count(), 128);
}

#[test]
fn single_axis_keeps_other_components_on_the_pose_clock() {
    let mut p = project();
    let track = &mut p["tracks"][0];
    track.as_object_mut().unwrap().remove("channels");
    track["keyframes"][0]["pose"] =
        json!({"translate":[10,2],"scale":[1,4],"pivot":[9,12],"opacity":1});
    track["keyframes"][1]["pose"] =
        json!({"translate":[10,6],"scale":[2,4],"pivot":[9,8],"opacity":0.5});
    let ops: Vec<_> = [("translate_x", 1), ("scale_y", 2), ("pivot_x", 11)]
        .into_iter()
        .map(|(property, value)| {
            json!({"op":"set_channel","track":"badge","property":property,
            "keys":[{"at":0,"value":value},{"at":1,"value":value}]})
        })
        .collect();
    let edited =
        execute(json!({"command":"timeline","project":p,"ops":ops})).unwrap()["project"].take();
    assert_eq!(
        edited["tracks"][0]["keyframes"],
        p["tracks"][0]["keyframes"]
    );
    let mid = frame(&edited, 0.5);
    for text in [
        "translate(1 4)",
        "scale(1.5 2)",
        "translate(11 10)",
        "opacity=\"0.75\"",
    ] {
        assert!(mid.contains(text), "{mid}");
    }
}

#[test]
fn android_animates_separate_group_properties_and_samples_the_same_pose() {
    let p = project();
    let avd = execute(json!({"command":"export","format":"avd","project":p})).unwrap();
    let doc = roxmltree::Document::parse(avd["xml"].as_str().unwrap()).unwrap();
    for (name, initial, duration) in [
        ("translateX", "-2", "1000"),
        ("translateY", "1", "250"),
        ("scaleX", "1", "750"),
        ("scaleY", "0.5", "1000"),
        ("pivotX", "10", "1000"),
        ("pivotY", "11", "1000"),
        ("rotation", "0", "1000"),
    ] {
        let anim = doc
            .descendants()
            .find(|n| n.attribute((ANDROID, "propertyName")) == Some(name))
            .unwrap();
        assert_eq!(anim.attribute((ANDROID, "valueFrom")), Some(initial));
        assert_eq!(anim.attribute((ANDROID, "duration")), Some(duration));
    }
    let vector =
        execute(json!({"command":"export","format":"vector","at":0.5,"project":p})).unwrap();
    let imported = execute(json!({"command":"import","source":vector["xml"]})).unwrap();
    assert_eq!(
        pixels(&frame(&p, 0.5)).data(),
        pixels(&frame(&imported["project"], 0.)).data()
    );
}

#[test]
fn android_requires_matching_scale_values_and_easing_for_strokes() {
    let mut p = project();
    let track = &mut p["tracks"][0];
    for key in track["keyframes"].as_array_mut().unwrap() {
        key["svg"] =
            json!("<svg viewBox='0 0 24 24'><path d='M4 10H20' stroke='red' fill='none'/></svg>");
    }
    track["channels"]["scale_y"] = track["channels"]["scale_x"].clone();
    let export = |p: &Value| execute(json!({"command":"export","format":"avd","project":p}));
    export(&p).unwrap();
    p["tracks"][0]["channels"]["scale_y"][0]["easing"] = json!("accelerate");
    assert_eq!(export(&p).unwrap_err().code, "UNSUPPORTED_ANDROID");
}

#[test]
fn paired_and_scalar_channels_conflict_and_axes_require_bounded_numbers() {
    for (pair, name) in [
        ("translate", "translate_x"),
        ("scale", "scale_y"),
        ("pivot", "pivot_x"),
    ] {
        let mut p = project();
        p["tracks"][0]["channels"][pair] = json!([{"at":0,"value":[0,0]},{"at":1,"value":[1,1]}]);
        let err = execute(json!({"command":"export","project":p})).unwrap_err();
        assert_eq!(err.code, "INVALID_TIMELINE");
        assert!(
            err.hint.contains("badge")
                && err.hint.contains(pair)
                && err.hint.contains("conflicting")
        );
        for value in [json!([1, 2]), json!(1e13), json!(null), json!("8")] {
            let mut p = project();
            p["tracks"][0]["channels"][name][0]["value"] = value;
            let err = execute(json!({"command":"export","project":p})).unwrap_err();
            assert!(err.hint.contains(name) && err.hint.contains("Key 1"));
        }
    }
}
