use glyphtween::execute;
use serde_json::{Value, json};

fn svg(d: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path stroke="red" fill="none" d="{d}"/></svg>"#
    )
}

fn request(a: &str, b: &str) -> Value {
    json!({"command":"fix","from":svg(a),"to":svg(b)})
}

fn anchors(image: &Value, s: usize) -> Vec<[f64; 2]> {
    let out = execute(json!({"command":"points","svg":image,"subpath":s})).unwrap();
    out["anchors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| serde_json::from_value(p["xy"].clone()).unwrap())
        .collect()
}

#[test]
fn redundant_commands_follow_the_short_leg_and_preserve_the_corner() {
    for (a, b) in [
        ("M1 1 H20 V9 H12", "M12 9 H20 V3 V1 H1"),
        ("M1 1 H4 H20 V9 H12", "M1 1 H20 V3 V9 H12"),
        ("M4 1 H20 V9 H1 V1 Z", "M1 1 V9 H20 V1 Z"),
    ] {
        let out = execute(request(a, b)).unwrap();
        let p = anchors(&out["from"], 1);
        let q = anchors(&out["to"], 1);
        assert_eq!(p.len(), q.len());
        assert_eq!(p[0], anchors(&json!(svg(a)), 1)[0]);
        for (x, y) in p.iter().zip(q) {
            assert!((x[0] - y[0]).hypot(x[1] - y[1]) < 1e-7, "{out}");
        }
    }
}

#[test]
fn smooth_loop_can_start_inside_a_cubic_of_the_other_outline() {
    // Both loops trace the same two cubics. The first starts a quarter
    // of the way along the top curve, where neither contour has a corner.
    let a = "M5.125 5.25 C10.75 .75 22 3 22 12 C22 24 2 24 2 12 C2 9 3.25 6.75 5.125 5.25 Z";
    let b = "M2 12 C2 0 22 0 22 12 C22 24 2 24 2 12 Z";
    let out = execute(request(a, b)).unwrap();
    let points = |image: &Value| {
        execute(json!({"command":"points","svg":image})).unwrap()["anchors"].clone()
    };
    let (p, q) = (points(&out["from"]), points(&out["to"]));
    assert_eq!(p.as_array().unwrap().len(), 3);
    assert_eq!(p[0]["xy"], json!([5.125, 5.25]));
    for i in 0..3 {
        for key in ["xy", "in", "out"] {
            for axis in 0..2 {
                assert!(
                    (p[i][key][axis].as_f64().unwrap() - q[i][key][axis].as_f64().unwrap()).abs()
                        < 1e-7,
                    "{out}"
                );
            }
        }
    }
}

#[test]
fn original_anchor_numbers_survive_subpath_pairing_reversal_and_new_knots() {
    let mut r = request("M1 1 H7 V4 H9 M1 18 H20", "M1 1 H20 M1 18 H5 V16 H9 V14");
    r["align"] = json!([{"subpaths":[2,1],"pins":[[1,3,2],[1,1,5],[1,2,3],[2,1,2]]}]);
    let out = execute(r).unwrap();
    let p = anchors(&out["from"], 1);
    let q = anchors(&out["to"], 1);
    for (x, y) in [
        ([1., 1.], [9., 14.]),
        ([7., 1.], [5., 16.]),
        ([7., 4.], [5., 18.]),
        ([9., 4.], [1., 18.]),
    ] {
        assert_eq!(q[p.iter().position(|&v| v == x).unwrap()], y);
    }
    assert_eq!(anchors(&out["to"], 2), [[20., 1.], [1., 1.]]);
}

#[test]
fn closed_pins_can_wrap_the_seam_and_force_subdivision_on_both_sides() {
    let d = "M1 1 H20 V20 H1 Z";
    let mut r = request(d, d);
    r["align"] = json!([{"pins":[[1,4,2],[1,2,3],[1,3,1]]}]);
    let out = execute(r).unwrap();
    let p = anchors(&out["from"], 1);
    let q = anchors(&out["to"], 1);
    assert_eq!(p[0], [1., 1.]);
    assert_eq!(p.len(), 5);
    for (x, y) in [
        ([20., 1.], [20., 20.]),
        ([20., 20.], [1., 1.]),
        ([1., 20.], [20., 1.]),
    ] {
        assert_eq!(q[p.iter().position(|&v| v == x).unwrap()], y);
    }
}

#[test]
fn invalid_indices_duplicates_and_crossings_fail_before_writing() {
    let d = "M1 1 H20 V20 H1 Z M2 2 H4 V4 H2";
    let mut r = request(d, d);
    for order in [
        json!([1]),
        json!([0, 2]),
        json!([1, 1]),
        json!([1, 3]),
        json!([2, 1]),
    ] {
        r["align"] = json!([{"subpaths":order}]);
        assert_eq!(execute(r.clone()).unwrap_err().code, "INVALID_SUBPATH_MAP");
    }
    for pins in [
        json!([[0, 1, 1]]),
        json!([[1, 0, 1]]),
        json!([[1, 1, 5]]),
        json!([[2, 1, 2]]),
        json!([[1, 1, 1], [1, 1, 2]]),
        json!([[1, 2, 1], [1, 3, 1]]),
        json!([[2, 1, 1], [2, 2, 3], [2, 3, 2]]),
        json!([[1, 1, 1], [1, 2, 3], [1, 3, 2], [1, 4, 4]]),
    ] {
        r["align"] = json!([{"pins":pins}]);
        let e = execute(r.clone()).unwrap_err();
        assert_eq!(e.code, "INVALID_PIN", "{pins}");
        assert_eq!(e.path, Some(1));
    }
}

#[test]
fn pins_cannot_reverse_only_the_hole_under_nonzero_fill() {
    let rings =
        svg("M1 1 H20 V20 H1 Z M4 4 V16 H16 V4 Z").replace("fill=\"none\"", "fill=\"black\"");
    let pins = json!([
        [1, 1, 1],
        [1, 2, 2],
        [1, 3, 3],
        [2, 1, 1],
        [2, 2, 4],
        [2, 3, 3]
    ]);
    let r = json!({"command":"fix","from":rings,"to":rings,"align":[{"pins":pins}]});
    assert_eq!(execute(r).unwrap_err().code, "INVALID_PIN");
    let even = rings.replace("<path", "<path fill-rule=\"evenodd\"");
    let r = json!({"command":"fix","from":even,"to":even,"align":[{"pins":pins}]});
    let out = execute(r).unwrap();
    assert_eq!(anchors(&out["to"], 2)[1], [16., 4.]);
}
