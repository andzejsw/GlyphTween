use super::*;
use resvg::{tiny_skia, usvg};
use serde_json::json;

fn svg(body: &str) -> String {
    format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'>{body}</svg>")
}

#[test]
fn disjoint_intersection_still_normalizes() {
    let input = svg("<rect width='4' height='4'/><rect x='10' width='4' height='4'/>");
    let empty = boolean(&input, "intersect").unwrap();
    assert!(empty.contains("fill=\"none\""));
    Icon::normalize(&empty, None, false).unwrap();
    assert!(raster(&empty).iter().all(|&b| b == 0));
}

const SIDE: u32 = 192;

fn raster(svg: &str) -> Vec<u8> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(SIDE, SIDE).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(8., 8.),
        &mut image.as_mut(),
    );
    image.take()
}

fn compare(actual: &str, reference: &str) {
    Icon::normalize(actual, None, false).unwrap();
    compare_pixels(actual, reference);
}

fn compare_pixels(actual: &str, reference: &str) {
    let expected = raster(reference);
    let pixels = raster(actual);
    let error = expected
        .iter()
        .zip(pixels)
        .map(|(&a, b)| u64::from(a.abs_diff(b)))
        .sum::<u64>();
    let mass = expected.iter().map(|&v| u64::from(v)).sum::<u64>();
    assert!(
        mass > 0 && error * 40 <= mass,
        "raster delta {error}/{mass} against {reference}"
    );
}

#[test]
fn document_order_and_parity_for_three_operands() {
    let input = svg(
        "<g transform='translate(2 2)'><rect width='12' height='20' fill='red' fill-opacity='.5'/>
        <rect x='4' width='12' height='20' fill='green'/>
        <path d='M8 0 V20 H20 V0' fill='blue'/></g>",
    );
    for (op, shape) in [
        ("union", "M2 2H22V22H2Z"),
        ("subtract", "M2 2H6V22H2Z"),
        ("intersect", "M10 2H14V22H10Z"),
        ("exclude", "M2 2H6V22H2Z M10 2H14V22H10Z M18 2H22V22H18Z"),
    ] {
        let out = boolean(&input, op).unwrap();
        assert_eq!(out, boolean(&input, op).unwrap());
        assert_eq!(out.matches("<path").count(), 1);
        compare(
            &out,
            &svg(&format!("<path d='{shape}' fill='red' fill-opacity='.5'/>")),
        );
    }
}

#[test]
fn opposite_winding_holes_self_crossings_and_evenodd_are_local() {
    for (rule, inner) in [
        ("evenodd", "M5 5H19V19H5Z"),
        ("nonzero", "M5 5V19H19V5Z"),
        ("nonzero", "M5 5H19V19H5Z"),
        ("evenodd", "M5 5L19 19V5L5 19Z"),
    ] {
        let input = svg(&format!(
            "<path fill-rule='{rule}' d='M1 1H23V23H1Z {inner}'/><path d='M8 8V16H16V8Z'/>"
        ));
        compare(&boolean(&input, "union").unwrap(), &input);
    }
    let input = svg("<circle cx='12' cy='12' r='10'/><circle cx='12' cy='12' r='6'/>");
    let ring = svg("<circle fill='none' stroke='black' stroke-width='4' cx='12' cy='12' r='8'/>");
    for op in ["subtract", "exclude"] {
        compare(&boolean(&input, op).unwrap(), &ring);
    }
}

#[test]
fn caps_joins_miter_limits_and_translucent_overlaps_match_reference() {
    for cap in ["butt", "round", "square"] {
        for join in ["miter", "round", "bevel"] {
            for miter in ["1", "4"] {
                let input = svg(&format!(
                    "<path d='M3 19 L12 5 L21 19 M3 14H21' fill='none' stroke='#124d97'
                    stroke-linecap='{cap}' stroke-linejoin='{join}' stroke-miterlimit='{miter}'
                    stroke-opacity='.75' opacity='.6' stroke-width='3'/>"
                ));
                let out = outline(&input).unwrap();
                assert_eq!(out.matches("<path").count(), 1);
                assert!(!out.contains("stroke"));
                assert!(out.contains("fill-opacity=\"0.75\"") && out.contains("opacity=\"0.6\""));
                compare(&out, &input);
            }
        }
    }
}

#[test]
fn outlines_preserve_holes_curves_layers_transforms_and_dots() {
    for body in [
        "<g fill='none' stroke='red' transform='scale(2)'><circle cx='6' cy='6' r='5'/></g>",
        "<path stroke='blue' fill='none' stroke-width='2' d='M1 12C3 1 11 1 12 12S21 23 23 12'/>",
        "<path stroke='red' stroke-width='2' d='M2 2H22V22H2Z M6 6V18H18V6Z' fill='green' fill-rule='evenodd'/>
            <path fill='blue' d='M4 4H12V12Z'/>",
        "<line x1='8' y1='8' x2='8' y2='8' stroke='red' stroke-linecap='round' stroke-width='6'/>",
        "<line x1='8' y1='8' x2='8' y2='8' stroke='red' stroke-linecap='square' stroke-width='6'/>",
        "<line x1='4' y1='4' x2='18' y2='18' stroke='currentColor' stroke-width='4' opacity='.6'/>",
        "<circle cx='12' cy='12' r='3' fill='none' stroke='red' stroke-width='10'/>",
    ] {
        let input = svg(body);
        let out = outline(&input).unwrap();
        assert!(!out.contains("stroke"));
        assert_eq!(out, outline(&input).unwrap());
        compare(&out, &input);
    }
}

#[test]
fn invalid_operations_paints_and_extreme_geometry_fail_explicitly() {
    let single = svg("<rect width='5' height='5'/>");
    assert_eq!(
        boolean(&single, "xor").unwrap_err().code,
        "INVALID_OPERATION"
    );
    assert_eq!(
        boolean(&single, "union").unwrap_err().code,
        "BOOLEAN_OPERANDS"
    );
    assert_eq!(outline(&single).unwrap_err().code, "NO_STROKES");
    let stroke = svg("<rect width='4' height='4'/><circle r='6' stroke='red' opacity='.2'/>");
    let error = boolean(&stroke, "union").unwrap_err();
    assert_eq!((error.code, error.path), ("BOOLEAN_PAINT", Some(2)));
    assert_eq!(outline(&stroke).unwrap_err().code, "OUTLINE_OPACITY");
    let huge = svg("<path d='M0 0L1e12 1' stroke='red'/>");
    assert_eq!(outline(&huge).unwrap_err().code, "PATH_OP_RANGE");
    let tiny = svg("<path d='M0 0L1 1' stroke='red' stroke-width='1e-80'/>");
    assert_eq!(outline(&tiny).unwrap_err().code, "PATH_OP_RANGE");
    let crowded = svg(&format!(
        "<path d='{}'/><rect width='4' height='4'/>",
        "M0 0L24 24L24 0L0 24Z ".repeat(300)
    ));
    assert_eq!(
        boolean(&crowded, "union").unwrap_err().code,
        "PATH_OP_LIMIT"
    );
    let curves = svg(&format!(
        "<path fill='none' stroke='red' d='M1 1{}'/>",
        "Q10 10 1 1 ".repeat(513)
    ));
    assert_eq!(outline(&curves).unwrap_err().code, "PATH_OP_LIMIT");
}

#[test]
fn subnormal_tangents_and_large_offsets_do_not_break_clipping() {
    let tiny = svg(
        "<path d='M0 0C1e-288 0 0 1e-288 0 0' fill='none' stroke='black' stroke-linecap='round'/>",
    );
    let dot = svg("<path d='M0 0L0 0' fill='none' stroke='black' stroke-linecap='round'/>");
    assert_eq!(outline(&tiny).unwrap(), outline(&dot).unwrap());
    let input = "<svg viewBox='1000000000 -1000000000 24 24'>
        <g transform='translate(1000000000 -1000000000)'>
        <rect width='12' height='12'/><rect x='6' width='12' height='12'/></g></svg>";
    let out = boolean(input, "intersect").unwrap();
    let icon = Icon::normalize(&out, None, false).unwrap();
    assert_eq!(
        icon.paths[0].data.bounds(),
        [
            1_000_000_006.,
            -1_000_000_000.,
            1_000_000_012.,
            -999_999_988.
        ]
    );
}

#[test]
fn disjoint_sheets_are_combined_in_one_overlay() {
    let mut body = String::new();
    for i in 0..1024 {
        body.push_str(&format!(
            "<rect x='{}' y='{}' width='.5' height='.5'/>",
            i % 32,
            i / 32
        ));
    }
    let result = boolean(&svg(&body), "union").unwrap();
    let icon = Icon::normalize(&result, None, false).unwrap();
    assert_eq!(icon.paths[0].data.stats(), (5120, 1024));
}

#[test]
fn shared_edges_zero_area_and_duplicate_shapes_are_well_defined() {
    let square = "<rect width='12' height='12'/>";
    let input = svg(&format!("{square}<rect x='12' width='12' height='12'/>"));
    let union = boolean(&input, "union").unwrap();
    compare(&union, &input);
    assert_eq!(union.matches('M').count(), 1);
    let pair = svg(&format!("{square}{square}"));
    for op in ["exclude", "subtract"] {
        assert!(raster(&boolean(&pair, op).unwrap()).iter().all(|&b| b == 0));
    }
    let dot = svg("<path d='M4 4L4 4' stroke='black' fill='none'/>");
    let empty = outline(&dot).unwrap();
    Icon::normalize(&empty, None, false).unwrap();
    assert!(raster(&empty).iter().all(|&b| b == 0));
}

#[test]
fn separated_diagonal_and_curved_strokes_fade_despite_shared_bounds() {
    for (base, extra) in [
        ("M2 2L17 17", "M2 8L17 23"),
        ("M2 2Q18 2 21 16", "M2 10Q12 10 14 23"),
    ] {
        let stroke = |d: &str| {
            svg(&format!(
                "<path d='{d}' stroke='blue' stroke-width='2'
            stroke-linecap='square' opacity='.6' fill='none'/>"
            ))
        };
        let a = stroke(base);
        let b = stroke(&format!("{base} {extra}"));
        let project = crate::execute(
            json!({"command":"morph", "from":a, "to":b, "fields":["project","warnings"]}),
        )
        .unwrap();
        assert!(
            project["warnings"].to_string().contains("disjoint"),
            "{project}"
        );
        let mid =
            crate::execute(json!({"command":"frame", "project":project["project"], "at":0.5}))
                .unwrap();
        let reference = svg(&format!(
            "<g stroke='blue' stroke-width='2' stroke-linecap='square' fill='none'>
            <path d='{base}' opacity='.6'/><path d='{extra}' opacity='.3'/></g>"
        ));
        compare_pixels(mid["svg"].as_str().unwrap(), &reference);
    }
}
