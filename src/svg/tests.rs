use super::*;

fn icon(d: &str) -> String {
    format!("<svg viewBox='0 0 24 24'><path d='{d}'/></svg>")
}

#[test]
fn parsed_pairs_reuse_only_matching_inputs_and_expire() {
    let cache = PairCache::default();
    let left = icon("M1 1L4 5");
    let right = icon("M2 3L6 7");
    let pair = cache.parse(&left, &right).unwrap();
    for (a, b) in [(&left, &right), (&right, &left), (&left, &left)] {
        let cached = cache.parse(a, b).unwrap();
        let fresh = Pair::parse(a, b).unwrap();
        for t in [0., 0.5, 1.] {
            assert_eq!(cached.frame(t), fresh.frame(t));
        }
    }
    assert!(cache.parse(&left, "<svg/>").is_err());
    assert_eq!(cache.0.borrow().len(), 3);
    // A freshly booted test host may have less than 15 minutes on its clock.
    let Some(expired) = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(901))
    else {
        return;
    };
    for entry in cache.0.borrow_mut().iter_mut() {
        entry.used = expired;
    }
    let again = cache.parse(&left, &right).unwrap();
    assert_eq!(pair.frame(0.5), again.frame(0.5));
    assert_eq!(cache.0.borrow().len(), 1);
}

#[test]
fn parsed_pairs_bound_source_and_geometry_storage() {
    let cache = PairCache::default();
    let heavy = icon(&format!("M0 0{}", "L1 2".repeat(256)));
    let padded = icon(&format!("M0 0L1 2{}", " ".repeat(8192)));
    for svg in [heavy, padded] {
        cache.parse(&svg, &svg).unwrap();
        assert!(cache.0.borrow().is_empty());
    }
    for i in 0..10 {
        let svg = icon(&format!("M0 0L1 {i}"));
        cache.parse(&svg, &svg).unwrap();
    }
    assert_eq!(cache.0.borrow().len(), 8);
}

fn assert_normalized(raw: &str, expected: &str) {
    let pair = Pair::parse(&icon(raw), &icon(expected)).unwrap();
    let svg = pair.frame(0.5);
    let doc = Document::parse(&svg).unwrap();
    let path = doc.descendants().find(|n| n.has_tag_name("path")).unwrap();
    assert_eq!(path.attribute("d"), Some(expected));
    assert_eq!(Pair::parse(&svg, &svg).unwrap().frame(0.5), svg);
}

#[test]
fn subpaths_keep_closures_coincident_vertices_and_relative_origins() {
    assert_normalized(
        "m1,2 2,0 h0 v2 zz m1,2 v-3 z l2 2",
        "M1 2 L3 2 L3 2 L3 4 Z Z M2 4 L2 1 Z M2 4 L4 6",
    );
}

#[test]
fn shorthand_reflects_only_matching_curve_controls() {
    assert_normalized(
        "M0 0 q1 3 2 0 t2 0 2 0 s1 2 2 0 1 4 2 0 T10 1",
        "M0 0 Q1 3 2 0 Q3 -3 4 0 Q5 3 6 0 C6 0 7 2 8 0 C9 -2 9 4 10 0 Q10 0 10 1",
    );
}

#[test]
fn coordinates_interpolate_including_control_points() {
    let pair = Pair::parse(
        &icon("M1e12 0 C3 4 1 2 5 6"),
        &icon("M1e-8 8 C-3 0 3 4 7 8"),
    )
    .unwrap();
    assert!(pair.frame(0.5).contains("C0 2 2 3 6 7"));
    assert!(pair.frame(1.0).contains("M1e-8 8 C-3 0 3 4 7 8"));
}

#[test]
fn shared_style_is_canonical_and_path_overrides_win() {
    let a = "<svg viewBox='0,0,24,24' fill='red' stroke='currentColor' stroke-width='2.0'>
               <path d='M1 1' fill='black'/><path d='M2 2'/>
             </svg>";
    let b = "<svg viewBox='0 0 24 24'>
               <path stroke='currentColor' stroke-width='2' d='M1 1'/>
               <path stroke-width='2' stroke='currentColor' fill='#F00' d='M2 2'/>
             </svg>";
    let svg = Pair::parse(a, b).unwrap().frame(0.5);
    assert_eq!(svg.matches("fill=\"#ff0000\"").count(), 1);
    assert_eq!(svg.matches("stroke=\"currentColor\"").count(), 2);
    let err = Pair::parse(a, &b.replace("#F00", "blue")).err().unwrap();
    assert_eq!((err.code, err.path), ("STYLE_MISMATCH", Some(2)));
}

#[test]
fn unsupported_content_is_never_passed_through() {
    for path in [
        "<path d='M0 0' onload='x()'/>",
        "<path d='M0 0' fill='url(#paint)'/>",
        "<path d='M0 0' transform='scale(2)'/>",
        "<path d='M0 0'><animate/></path>",
        "<path d='M0 0' xmlns='urn:not-svg'/>",
        "<style/>",
        "<script/>",
        "<use href='outside.svg'/>",
    ] {
        let svg = format!("<svg viewBox='0 0 24 24'>{path}</svg>");
        let err = Pair::parse(&icon("M0 0"), &svg).err().unwrap();
        assert_eq!((err.exit, err.side), (3, Some("to")), "{path}");
    }
}

#[test]
fn malformed_numbers_and_data_fail_validation() {
    for bad in [
        "",
        "M1",
        "M1 1,",
        "M1 1, L2 2",
        "L1 1",
        "MNaN 2",
        "M1e999 0",
        "M1e12 0 h1",
    ] {
        assert_eq!(
            Pair::parse(&icon(bad), &icon("M1 1")).err().unwrap().exit,
            2,
            "{bad}"
        );
    }
    for bad in ["", "0 0 -1 1", "0 0 1 NaN", "0,,0,1,1", "0 0 1 1 1"] {
        assert!(view_box(bad).is_err(), "{bad}");
    }
}

#[test]
fn errors_locate_the_first_incompatible_command() {
    for (target, code) in [
        ("M0 0 A1 1 0 0 0 1 2", "UNSUPPORTED_ARC"),
        ("M0 0 Q1 0 1 1", "COMMAND_MISMATCH"),
        ("M0 0", "COMMAND_MISMATCH"),
    ] {
        let err = Pair::parse(&icon("M0 0 H1"), &icon(target)).err().unwrap();
        assert_eq!((err.code, err.path, err.command), (code, Some(1), Some(2)));
    }
}

#[test]
fn command_limit_applies_across_paths() {
    let mut count = 16_383;
    Geometry::parse("M0 0", &mut count).unwrap();
    let err = Geometry::parse("M0 0", &mut count).unwrap_err();
    assert_eq!(err.code, "TOO_MANY_COMMANDS");
}
