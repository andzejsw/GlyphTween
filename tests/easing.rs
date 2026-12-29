use glyphtween::execute;
use serde_json::{Value, json};

fn motion(easing: &str, reverse: bool) -> Value {
    let square = |x: i32| format!("<svg viewBox='0 0 24 24'><path d='M{x} 8h4v4h-4z'/></svg>");
    execute(json!({"command":"animate","from":square(6),"to":square(14),
        "duration_ms":900,"delay_ms":20,"loop":true,"reverse":reverse,"easing":easing}))
    .unwrap()
}

fn x(data: &Value, at: f64) -> f64 {
    let first = |key: &str| {
        let response = execute(json!({"command":"frame", (key):data[key],"at":at})).unwrap();
        let svg = response["svg"].as_str().unwrap();
        let doc = roxmltree::Document::parse(svg).unwrap();
        let path = doc.descendants().find(|n| n.has_tag_name("path")).unwrap();
        let d = path.attribute("d").unwrap();
        d[1..]
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<f64>()
            .unwrap()
    };
    let a = first("project");
    let b = first("svg");
    assert!((a - b).abs() < 1e-8, "time {at}: project {a}, SVG {b}");
    a
}

#[test]
fn native_easing_presets_keep_excursions_and_reverse_with_the_motion() {
    for name in ["bounce", "anticipate", "overshoot", "anticipate-overshoot"] {
        let forward = motion(name, false);
        let reverse = motion(name, true);
        for at in [0., 0.07, 0.25, 0.38, 0.52, 0.75, 0.911, 1.] {
            assert!(
                (x(&forward, at) - x(&reverse, 1. - at)).abs() < 1e-7,
                "{name} at {at}"
            );
        }
        assert_eq!(x(&forward, 0.), 6.);
        assert_eq!(x(&forward, 1.), 14.);
        if name.starts_with("anticipate") {
            assert!(x(&forward, 0.25) < 6.);
        }
        if name.ends_with("overshoot") {
            assert!(x(&forward, 0.75) > 14.);
        }
        if name == "bounce" {
            assert!(x(&forward, 0.31) > x(&forward, 0.47));
        }
    }
}

#[test]
fn path_easing_preserves_breakpoints_and_non_monotonic_vertical_progress() {
    let result = motion("M0 0 L0.25 0.6 C0.5 0.6 0.5 0.2 0.75 0.2 L1 1", false);
    assert!((x(&result, 0.25) - 10.8).abs() < 1e-8);
    assert!((x(&result, 0.5) - 9.2).abs() < 1e-8);
    assert!((x(&result, 0.75) - 7.6).abs() < 1e-8);
    assert!(result["svg"].as_str().unwrap().contains("keySplines"));
}

#[test]
fn curve_expansion_does_not_bypass_timeline_limits() {
    let svg = "<svg viewBox='0 0 24 24'><path d='M2 2H10V10Z'/></svg>";
    for cmd in ["animate", "morph"] {
        let large = " ".repeat(65_536) + "linear";
        let input = json!({"command":cmd,"easing":large,"from":svg,"to":svg});
        assert_eq!(execute(input).unwrap_err().code, "INVALID_REQUEST");
    }
    let input = json!({"command":"animate","easing":"bounce","keyframes":vec![svg;8]});
    assert_eq!(execute(input).unwrap_err().code, "INVALID_TIMELINE");
    let large = svg.replace("M2 2", "M900000000000 2");
    let input = json!({"command":"animate","easing":"M0 0 L0.5 2 L1 1","from":svg,"to":large});
    assert_eq!(execute(input).unwrap_err().code, "INVALID_COORDINATE");
}
