use glyphtween::execute;
use serde_json::{Value, json};

fn request(a: &str, b: &str) -> Value {
    let svg = |paths: &str| format!("<svg viewBox='0 0 300 30'>{paths}</svg>");
    json!({"command":"fix", "from":svg(a), "to":svg(b)})
}

fn squares(points: &[(usize, usize)]) -> String {
    points
        .iter()
        .map(|(x, y)| format!("<path d='M{x} {y}h1v1h-1Z'/>"))
        .collect()
}

fn mapped(input: &Value, map: &[usize]) -> Value {
    let mut input = input.clone();
    input["map"] = json!(map);
    execute(input).unwrap()["to"].clone()
}

#[test]
fn global_assignment_avoids_a_greedy_trap_and_respects_map() {
    // At x=4 the nearest target is 0, but the second source already sits there.
    let input = request(&squares(&[(4, 0), (0, 0)]), &squares(&[(0, 0), (10, 0)]));
    let result = execute(input.clone()).unwrap();
    assert_eq!(result["to"], mapped(&input, &[2, 1]));
    assert_ne!(result["to"], mapped(&input, &[1, 2]));
    assert!(result["warnings"].to_string().contains("[2, 1]"));
}

#[test]
fn ties_are_global_and_repeatable() {
    let to = squares(&[(0, 0), (10, 0)]);
    // Both rows prefer the first target by the same margin. Neither row ties.
    let input = request(&squares(&[(2, 0), (2, 5)]), &to);
    let first = execute(input.clone()).unwrap();
    assert_eq!(first, execute(input).unwrap());
    let warnings = first["warnings"].to_string();
    assert!(warnings.contains("equal cost") && warnings.contains("--map"));

    // The local tie at x=5 has a unique resolution.
    let input = request(&squares(&[(5, 0), (0, 0)]), &to);
    let result = execute(input.clone()).unwrap();
    assert_eq!(result["to"], mapped(&input, &[2, 1]));
    assert!(!result["warnings"].to_string().contains("equal cost"));
}

#[test]
fn paint_and_closure_take_priority_over_distance() {
    for (a, b) in [
        (
            "<path fill='red' d='M0 0h1v1Z'/><path fill='blue' d='M8 0h1v1Z'/>",
            "<path fill='blue' d='M0 0h1v1Z'/><path fill='red' d='M8 0h1v1Z'/>",
        ),
        (
            "<path d='M0 0h1v1'/><path d='M8 0h1v1Z'/>",
            "<path d='M0 0h1v1Z'/><path d='M8 0h1v1'/>",
        ),
        (
            "<path d='M0 0h1v1Z'/><path d='M8 0h1v1Z M10 0h1v1Z'/>",
            "<path d='M0 0h1v1Z M2 0h1v1Z'/><path d='M8 0h1v1Z'/>",
        ),
    ] {
        let input = request(a, b);
        assert_eq!(
            execute(input.clone()).unwrap()["to"],
            mapped(&input, &[2, 1])
        );
    }
}

#[test]
fn overlaps_and_strokes_keep_target_paint_order() {
    for paths in [
        ["<path d='M0 0h4v4Z'/>", "<path d='M2 0h4v4Z'/>"],
        [
            "<path stroke='red' d='M0 0h1'/>",
            "<path stroke='red' d='M8 0h1'/>",
        ],
    ] {
        let input = request(&paths.concat(), &[paths[1], paths[0]].concat());
        let result = execute(input.clone()).unwrap();
        assert_eq!(result["to"], mapped(&input, &[1, 2]));
        assert_ne!(result["to"], mapped(&input, &[2, 1]));
        assert!(result["warnings"].to_string().contains("document order"));
    }
}

#[test]
fn large_paint_groups_have_a_warned_stable_fallback() {
    for n in [128, 129] {
        let mut points: Vec<_> = (0..n).map(|i| (i * 2, 0)).collect();
        let from = squares(&points);
        points.reverse();
        let result = execute(request(&from, &squares(&points))).unwrap();
        assert_eq!(
            result["warnings"].to_string().contains("More than 128"),
            n > 128
        );
        assert_eq!(result["from"] == result["to"], n == 128);
    }
}
