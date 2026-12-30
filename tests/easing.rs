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
fn android_presets_agree_with_their_curves_in_both_directions() {
    for (name, equivalent) in [
        ("fast-out-slow-in", "cubic-bezier(.4,0,.2,1)"),
        ("fast-out-linear-in", "cubic-bezier(.4,0,1,1)"),
        ("linear-out-slow-in", "cubic-bezier(0,0,.2,1)"),
    ] {
        assert_eq!(motion(name, false)["svg"], motion(equivalent, false)["svg"]);
    }
    for name in [
        "accelerate",
        "decelerate",
        "accelerate-decelerate",
        "M0 0 A1 1 0 0 1 1 1",
    ] {
        let forward = motion(name, false);
        let reverse = motion(name, true);
        for i in 0..=48 {
            let t = f64::from(i) / 48.;
            let (expected, tolerance) = match name {
                "accelerate" => (t * t, 1e-8),
                "decelerate" => (t * (2. - t), 1e-8),
                "accelerate-decelerate" => ((1. - (std::f64::consts::PI * t).cos()) / 2., 0.000031),
                _ => (1. - (1. - t * t).sqrt(), 0.002),
            };
            let at = x(&forward, t);
            assert!(
                ((at - 6.) / 8. - expected).abs() < tolerance,
                "{name} at {t}: {at}"
            );
            assert!(
                (at - x(&reverse, 1. - t)).abs() < 1e-7,
                "{name} reversed at {t}"
            );
        }
    }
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
    let input = json!({"command":"animate","easing":"bounce","keyframes":vec![svg;32]});
    assert_eq!(execute(input).unwrap_err().code, "INVALID_TIMELINE");
    let large = svg.replace("M2 2", "M900000000000 2");
    let input = json!({"command":"animate","easing":"M0 0 L0.5 2 L1 1","from":svg,"to":large});
    assert_eq!(execute(input).unwrap_err().code, "INVALID_COORDINATE");
}

fn key_times(data: &Value) -> Vec<f64> {
    let doc = roxmltree::Document::parse(data["svg"].as_str().unwrap()).unwrap();
    let animation = doc
        .descendants()
        .find(|n| n.has_tag_name("animate"))
        .unwrap();
    assert_eq!(animation.attribute("calcMode"), Some("spline"));
    let times: Vec<f64> = animation
        .attribute("keyTimes")
        .unwrap()
        .split(';')
        .map(|s| s.parse().unwrap())
        .collect();
    assert!(times.windows(2).all(|p| p[0] < p[1]));
    let controls = animation.attribute("keySplines").unwrap().split(';');
    assert_eq!(controls.clone().count(), times.len() - 1);
    for spline in controls {
        assert!(
            spline
                .split_whitespace()
                .all(|c| (0.0..=1.).contains(&c.parse::<f64>().unwrap()))
        );
    }
    times
}

#[test]
fn cubic_presets_match_the_polynomials_between_keys() {
    for (name, count) in [
        ("anticipate", 3),
        ("overshoot", 3),
        ("anticipate-overshoot", 5),
    ] {
        let data = motion(name, false);
        assert_eq!(key_times(&data).len(), count, "{name}");
        for i in 0..=73 {
            let t = f64::from(i) / 73.;
            let u = t.min(1. - t);
            let half = 2. * u * u * (8. * u - 3.);
            let progress = match name {
                "anticipate" => t * t * (3. * t - 2.),
                "overshoot" => 1. + (t - 1.).powi(2) * (3. * t - 1.),
                _ if t < 0.5 => half,
                _ => 1. - half,
            };
            assert!(
                (x(&data, t) - (6. + 8. * progress)).abs() < 1e-8,
                "{name} at {t}"
            );
        }
    }
}

#[test]
fn custom_curve_keeps_both_extrema_even_with_equal_endpoints() {
    let path = "M0 0 C.01 -1 .2 1 .8 0 L1 1";
    let data = motion(path, false);
    let reversed = motion(path, true);
    let times = key_times(&data);
    assert_eq!(times.len(), 5);
    assert_eq!(times[3], 0.8);
    // Sample by source parameter, independently of the timeline's x inverse.
    for i in 0..=37 {
        let u = f64::from(i) / 37.;
        let v = 1. - u;
        let t = 3. * u * v * (0.01 * v + 0.2 * u) + 0.8 * u.powi(3);
        let expected = 6. + 8. * (3. * u * v * (u - v));
        assert!((x(&data, t) - expected).abs() < 1e-8);
        assert!((x(&reversed, 1. - t) - expected).abs() < 1e-8);
    }
}

#[test]
fn clipping_keeps_paint_constant_until_the_source_crosses_its_bound() {
    let svg = "<svg viewBox='0 0 24 24'><path d='M2 2H10V10Z'/></svg>";
    for reverse in [false, true] {
        let project = json!({"version":2, "duration_ms":900, "tracks":[
            {"id":"paint", "reverse":reverse, "keyframes":[
                {"at":0, "svg":svg, "easing":"anticipate-overshoot",
                    "pose":{"fill":"#081019","fill_opacity":0.04,"stroke_width":0.1}},
                {"at":1,"svg":svg,
                    "pose":{"fill":"#f0e2fd","fill_opacity":0.95,"stroke_width":5}}
            ]}
        ]});
        let output = execute(json!({"command":"export","project":project})).unwrap();
        for t in [0.02_f64, 0.18, 0.31, 0.36, 0.43, 0.54, 0.63, 0.88, 0.98] {
            let u = t.min(1. - t);
            let half = 2. * u * u * (8. * u - 3.);
            let y = if t < 0.5 { half } else { 1. - half };
            let at = if reverse { 1. - t } else { t };
            let mut fills = Vec::new();
            for input in [
                json!({"command":"frame","at":at,"project":project}),
                json!({"command":"frame","at":at,"svg":output["svg"]}),
            ] {
                let frame = execute(input).unwrap();
                let doc = roxmltree::Document::parse(frame["svg"].as_str().unwrap()).unwrap();
                let path = doc.descendants().find(|n| n.has_tag_name("path")).unwrap();
                let number = |name| path.attribute(name).unwrap().parse::<f64>().unwrap();
                assert!((number("fill-opacity") - (0.04 + y * 0.91).clamp(0., 1.)).abs() < 1e-8);
                assert!((number("stroke-width") - (0.1 + y * 4.9).max(0.)).abs() < 1e-8);
                let color = path
                    .attribute("fill")
                    .unwrap()
                    .parse::<svgtypes::Color>()
                    .unwrap();
                assert!(color.red.abs_diff((8. + y * 232.).round() as u8) <= 1);
                fills.push(color);
            }
            assert_eq!(fills[0], fills[1]);
        }
    }
}

#[test]
fn bounce_preserves_quadratics_and_limits_discontinuity_smoothing() {
    let data = motion("bounce", false);
    assert_eq!(key_times(&data).len(), 12);
    for (left, right, center, base) in [
        (0_f64, 0.3535, 0., 0.),
        (0.3535, 0.7408, 0.54719, 0.7),
        (0.7408, 0.9644, 0.8526, 0.9),
        (0.9644, 1.1226, 1.0435, 0.95),
    ] {
        for u in [
            left,
            center,
            left * 0.25 + right * 0.75,
            right - 2e-6,
            right - 1e-8,
        ] {
            let t = u / 1.1226;
            let expected = 8. * (u - center).powi(2) + base;
            let tolerance = if right - u < 2e-6 { 0.00044 } else { 1e-8 };
            assert!(
                ((x(&data, t) - 6.) / 8. - expected).abs() < tolerance,
                "{t}"
            );
        }
    }
}
