use super::*;

fn normalize(d: &str, cubic: bool) -> Geometry {
    let mut count = 0;
    let path = Geometry::parse_normalized(d, &mut count, Transform::default(), cubic).unwrap();
    assert_eq!(count, path.stats().0);
    path
}

#[test]
fn arcs_keep_exact_endpoints_and_reset_shorthand_reflection() {
    let data = "M0 0 a5 5 0 0 1 10 0 s2 3 4 5";
    assert_eq!(
        Geometry::parse(data, &mut 0).unwrap_err().code,
        "UNSUPPORTED_ARC"
    );
    let path = normalize(data, false);
    assert_eq!(path.stats(), (4, 1));
    let (_, first) = path.0[1].parts();
    assert!((first[4] - 5.0).abs() < 1e-12 && (first[5] + 5.0).abs() < 1e-12);
    assert_eq!(path.0[2].parts().1[4..], [10.0, 0.0]);
    assert_eq!(path.0[3].parts().1, [10.0, 0.0, 12.0, 3.0, 14.0, 5.0]);
}

#[test]
fn cubic_elevation_preserves_shorthand_coincident_vertices_and_closures() {
    let path = normalize("M0 0 H6 Q9 3 12 0 T18 0 h0 zz v3", true);
    assert_eq!(path.stats(), (9, 2));
    assert_eq!(
        path.sample(&path, 0.0),
        "M0 0 C2 0 4 0 6 0 C8 2 10 2 12 0 C14 -2 16 -2 18 0 C18 0 18 0 18 0 Z Z M0 0 C0 1 0 2 0 3"
    );
}

#[test]
fn matrix_applies_to_controls_and_points_after_relative_commands() {
    let matrix = Transform::new(0.0, 2.0, -3.0, 0.0, 5.0, 10.0);
    let path = Geometry::parse_normalized("m1 1 q2 3 4 0 l3 1", &mut 0, matrix, false).unwrap();
    assert_eq!(path.sample(&path, 0.0), "M2 12 Q-7 16 2 20 L-1 26");
}

#[test]
fn arcs_handle_zero_radii_and_very_small_units() {
    let path = normalize("M1 1 A2 0 0 0 1 3 3 A2 2 0 1 0 3 3", false);
    assert_eq!(path.sample(&path, 0.0), "M1 1 L3 3 L3 3");
    let tiny = normalize("M0 0 a1e-6 1e-6 0 0 1 2e-6 0", false);
    assert_eq!(tiny.stats(), (3, 1));
}

#[test]
fn transformed_coordinate_and_expansion_limits_are_checked() {
    let mut total = MAX_COMMANDS - 2;
    let err = Geometry::parse_normalized(
        "M0 0 A5 5 0 0 1 10 0",
        &mut total,
        Transform::default(),
        false,
    )
    .unwrap_err();
    assert_eq!(err.code, "TOO_MANY_COMMANDS");
    assert_eq!(total, MAX_COMMANDS - 2);
    let matrix = Transform::new(1e12, 0.0, 0.0, 1.0, 0.0, 0.0);
    let err = Geometry::parse_normalized("M0 0 L2 0", &mut total, matrix, false).unwrap_err();
    assert_eq!(err.code, "INVALID_COORDINATE");
    assert_eq!(total, MAX_COMMANDS - 2);
}
