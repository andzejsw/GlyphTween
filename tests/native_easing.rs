use glyphtween::execute;
use serde_json::{Value, json};

const S1: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M0 0 L8 0 L4 6 Z"/></svg>"#;
const S2: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 2 L10 2 L6 8 Z"/></svg>"#;

fn project(easing: &str, from: &str, to: &str) -> Value {
    json!({
        "version": 2,
        "duration_ms": 900,
        "tracks": [{
            "id": "x",
            "keyframes": [
                {"at": 0, "svg": from, "easing": easing},
                {"at": 1, "svg": to}
            ]
        }]
    })
}

fn request(command: &str, project: Value, format: &str, strict: bool) -> Value {
    json!({"command": command, "project": project, "format": format, "strict_fidelity": strict})
}

fn avd_xml(project: Value) -> String {
    let result = execute(request("export", project, "avd", true)).expect("avd export");
    result
        .as_str()
        .or_else(|| result.get("xml").and_then(Value::as_str))
        .expect("xml string")
        .to_owned()
}

#[test]
fn avd_maps_native_interpolators() {
    let accel = avd_xml(project("accelerate-decelerate", S1, S2));
    assert!(accel.contains("@android:anim/accelerate_decelerate_interpolator"));
    let bounce = avd_xml(project("bounce", S1, S2));
    assert!(bounce.contains("bounce_interpolator"));
    let fast = avd_xml(project("fast-out-slow-in", S1, S2));
    assert!(fast.contains("@android:interpolator/fast_out_slow_in"));
}

#[test]
fn avd_preflight_fidelity_is_empty() {
    let p = project("accelerate-decelerate", S1, S2);
    let r =
        execute(json!({"command": "preflight", "project": p, "format": "avd", "fidelity": true}))
            .expect("preflight");
    assert_eq!(r["fidelity"], json!([]));
}

#[test]
fn strict_svg_rejects_cosine_and_bounce() {
    for easing in ["accelerate-decelerate", "bounce"] {
        let p = project(easing, S1, S2);
        let r = execute(request("export", p, "svg", true));
        assert!(r.is_err(), "strict SVG must reject {easing}");
    }
}

#[test]
fn strict_avd_rejects_reversed_bounce() {
    let mut p = project("bounce", S2, S1);
    p["tracks"][0]["reverse"] = true.into();
    assert!(execute(request("export", p, "avd", true)).is_err());
}

#[test]
fn opacity_channel_uses_native_interpolator() {
    let mut p = project("linear", S1, S2);
    p["opacity"] = json!([
        {"at": 0, "value": 0.1, "easing": "accelerate-decelerate"},
        {"at": 1, "value": 1}
    ]);
    let xml = avd_xml(p);
    assert!(
        xml.contains("alpha") && xml.contains("@android:anim/accelerate_decelerate_interpolator")
    );
}
