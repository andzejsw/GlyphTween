use glyphtween::execute;
use serde_json::{Value, json};

fn import(interpolator: &str, extra: Vec<Value>) -> Value {
    let mut blocks = vec![json!({
        "id":"a", "layerId":"shape", "type":"path", "propertyName":"pathData",
        "fromValue":"M6 4 H8 V6 H6 Z", "toValue":"M14 4 H16 V6 H14 Z",
        "startTime":0, "endTime":1001, "interpolator":interpolator
    })];
    blocks.extend(extra);
    let source = json!({
        "version":2,
        "layers":{"vectorLayer":{"type":"vector","id":"root","width":24,"height":24,
            "children":[{"type":"path","id":"shape","pathData":"M6 4 H8 V6 H6 Z","fillColor":"#123"}]}},
        "timeline":{"animation":{"id":"a", "duration":1001, "blocks":blocks}}
    });
    let mut response = execute(json!({"command":"import","source":source})).unwrap();
    let export = execute(json!({"command":"export","project":response["project"]})).unwrap();
    response["svg"] = export["svg"].clone();
    response
}

fn sample(result: &Value, at: f64, progress: f64, tolerance: f64) {
    for key in ["project", "svg"] {
        let frame = execute(json!({"command":"frame", (key):result[key], "at":at})).unwrap();
        let doc = roxmltree::Document::parse(frame["svg"].as_str().unwrap()).unwrap();
        let path = doc
            .descendants()
            .find(|n| n.has_tag_name("path") && n.attribute("fill") != Some("none"))
            .unwrap();
        let value = path.attribute("d").unwrap()[1..]
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!(
            ((value - 6.) / 8. - progress).abs() < tolerance,
            "{key} at {at} got {value} for {progress}"
        );
    }
}

#[test]
fn import_keeps_fractional_extrema_and_restricts_splines_at_other_blocks() {
    let result = import(
        "ANTICIPATE",
        vec![json!({
            "id":"hold","layerId":"shape","type":"number","propertyName":"fillAlpha",
            "fromValue":1, "toValue":1, "startTime":105, "endTime":753
        })],
    );
    assert_eq!(result["warnings"], json!([]));
    let keys = result["project"]["tracks"][1]["keyframes"]
        .as_array()
        .unwrap();
    assert_eq!(keys.len(), 5);
    assert!((keys[2]["at"].as_f64().unwrap() - 4. / 9.).abs() < 1e-14);
    for i in 0..=23 {
        let t = f64::from(i) / 23.;
        sample(&result, t, t * t * (3. * t - 2.), 1e-8);
    }
}

#[test]
fn imported_custom_excursions_preserve_source_parameterization() {
    let result = import("M0 0 C.01 -1 .2 1 .8 0 L1 1", vec![]);
    assert_eq!(result["warnings"], json!([]));
    let keys = result["project"]["tracks"][1]["keyframes"]
        .as_array()
        .unwrap();
    assert_eq!(keys.len(), 5);
    for i in 0..=23 {
        let u = f64::from(i) / 23.;
        let v = 1. - u;
        let t = 3. * u * v * (0.01 * v + 0.2 * u) + 0.8 * u.powi(3);
        sample(&result, t, 3. * u * v * (u - v), 1e-8);
    }
}

#[test]
fn conflicting_curves_sample_more_densely_near_a_vertical_tangent() {
    let result = import(
        "M0 0 C0 1 0 1 1 1",
        vec![json!({
            "id":"fade","layerId":"shape","type":"number","propertyName":"fillAlpha",
            "fromValue":0.2, "toValue":1, "startTime":0, "endTime":1001,"interpolator":"LINEAR"
        })],
    );
    let warning = result["warnings"][0].as_str().unwrap();
    assert!(
        warning.contains("pathData")
            && warning.contains("fillAlpha")
            && warning.contains("linear intervals")
    );
    let keys = result["project"]["tracks"][1]["keyframes"]
        .as_array()
        .unwrap();
    assert!(keys.len() <= 65);
    for t in [1e-7_f64, 0.00001, 0.001, 0.01, 0.1, 0.33, 0.66] {
        sample(&result, t, 1. - (1. - t.cbrt()).powi(3), 0.002);
    }
}

#[test]
fn cosine_import_matches_end_slopes_with_sixteen_cubics() {
    let result = import("ACCELERATE_DECELERATE", vec![]);
    let warning = result["warnings"][0].as_str().unwrap();
    assert!(warning.contains("16 cubic intervals"), "{warning}");
    assert_eq!(
        result["project"]["tracks"][1]["keyframes"]
            .as_array()
            .unwrap()
            .len(),
        17
    );
    for i in 0..=96 {
        let t = f64::from(i) / 96.;
        let expected = 0.5 - 0.5 * (t * std::f64::consts::PI).cos();
        sample(&result, t, expected, 2e-6);
    }
}
