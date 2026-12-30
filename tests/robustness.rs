//! Reproduce any failure with its printed request. Set GLYPHTWEEN_STRESS for longer runs.
use serde_json::{Value, json};
const BASE_CASES: usize = 500;
const MAX_CASES: usize = 100_000;
fn stress_cases() -> usize {
    match std::env::var("GLYPHTWEEN_STRESS") {
        Ok(raw) => raw
            .parse::<usize>()
            .map_or(BASE_CASES, |n| n.clamp(BASE_CASES, MAX_CASES)),
        Err(_) => BASE_CASES,
    }
}

fn svg_case(i: usize) -> String {
    let a = (i % 29) as i64;
    let b = ((i / 29) % 23) as i64;
    let c = 24 + (i % 17) as i64;
    let d = 24 + ((i / 17) % 19) as i64;
    let path = match i % 8 {
        0 => format!("M {a} {b} L {c} {d} Z"),
        1 => format!(
            "M{a} {b} C {} {} {} {} {c} {d} Z",
            a + 1,
            b + 2,
            c - 1,
            d - 2
        ),
        2 => format!("M {a} {b} Q {} {} {c} {d} Z", (a + c) / 2, (b + d) / 2),
        3 => format!("M{a} {b} H{c} V{d} Z"),
        4 => format!("M{a} {b} A10 10 0 0 1 {c} {d}"),
        5 => format!("M{a}e{b} {c} L {d} 0"),
        6 => format!("M{a} {b} C {c} NaN, 1,"),
        _ => format!("M{a},{b} L{c},{d} L{a},{d} Z"),
    };
    let width = c + 4;
    let height = d + 4;
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}"><path d="{path}" fill="black"/></svg>"#
    )
}

fn make_case(i: usize) -> Value {
    let svg = svg_case(i / 7);
    let mut p = json!({"version":2,"duration_ms":1000,"tracks":[{"id":"mark","keyframes":[{"at":0,"svg":svg},{"at":1,"svg":svg}]}]});
    let v = match (i / 11) % 8 {
        0 => Value::Null,
        1 => json!(false),
        2 => json!(1e80),
        3 => json!({"unknown":1}),
        4 => json!([0]),
        5 => json!("1"),
        _ => json!((i % 997) as f64 / 997.0),
    };
    match i % 7 {
        0..=2 => json!({"command":(["inspect","normalize","points"][i%7]),"svg":svg}),
        3 => json!({"command":"frame","project":p,"at":v}),
        4 => {
            p["tracks"][0]["keyframes"][1]["at"] = v;
            json!({"command":"describe","project":p})
        }
        5 => {
            json!({"command":"timeline","project":p,"suggest":true,"ops":[{"op":"edit_paths","track":"mark","index":1,"ops":[{"op":"insert","segment":1,"at":v}]}]})
        }
        _ => {
            json!({"command":"timeline","project":p,"ops":[{"op":"edit_paths","track":"mark","ops":[{"op":"simplify","tolerance":v}]}]})
        }
    }
}
#[test]
fn execute_is_deterministic_and_reports_expected_outcomes() {
    let mut successes = 0;
    let run =
        |request| glyphtween::execute(request).unwrap_or_else(|e| glyphtween::error_report(&e));
    let cases = stress_cases();
    for i in 0..cases {
        let request = make_case(i);
        let first = run(request.clone());
        assert_eq!(first, run(request.clone()), "case {i}: {request}");
        assert_eq!(first["version"], 1);
        if first["ok"] == true {
            successes += 1;
        } else {
            assert!(first["code"].is_string());
        }
    }
    assert!(successes > 0 && successes < cases);
}
