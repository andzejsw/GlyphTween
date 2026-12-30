use glyphtween::execute;
use resvg::{tiny_skia, usvg};
use serde_json::json;

fn icon(body: &str) -> String {
    format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'>{body}</svg>")
}

fn stroke(d: &str, attrs: &str) -> String {
    icon(&format!(
        "<path fill='none' stroke='#305080' stroke-width='2' d='{d}' {attrs}/>"
    ))
}

fn raster(svg: &str) -> Vec<u8> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(8., 8.),
        &mut image.as_mut(),
    );
    image.take()
}

// Compare all premultiplied channels with hand-drawn reference frames. A
// second coat at the intersection or a stray cap must not be hidden by
// averaging errors over a mostly transparent canvas.
fn verify(a: &str, b: &str, mid: &str, tracks: usize, warning: &str) {
    for (from, to) in [(a, b), (b, a)] {
        let out = execute(json!({
            "command":"morph", "from":from, "to":to, "fields":["svg","project","warnings"]
        }))
        .unwrap();
        assert_eq!(out["project"]["tracks"].as_array().unwrap().len(), tracks);
        assert!(
            out["warnings"].to_string().contains(warning),
            "{}",
            out["warnings"]
        );
        for (t, reference) in [(0., from), (0.5, mid), (1., to)] {
            let expected = raster(reference);
            for key in ["project", "svg"] {
                let sample = execute(json!({"command":"frame", (key):out[key], "at":t})).unwrap();
                let svg = sample["svg"].as_str().unwrap();
                let actual = raster(svg);
                // A tiny intersection can be too small to affect the aggregate
                // error, yet visibly darker if the two strokes paint separately.
                let peak_alpha = |pixels: &[u8]| pixels.iter().skip(3).step_by(4).copied().max();
                assert_eq!(peak_alpha(&actual), peak_alpha(&expected), "{key} at {t}");
                let error: u64 = actual
                    .iter()
                    .zip(&expected)
                    .map(|(&x, &y)| u64::from(x.abs_diff(y)))
                    .sum();
                let mass: u64 = expected
                    .iter()
                    .skip(3)
                    .step_by(4)
                    .map(|&x| u64::from(x))
                    .sum();
                assert!(
                    error * 200 <= mass,
                    "{key} at {t}, delta {error}/{mass}: {svg}"
                );
            }
        }
    }
}

#[test]
fn shared_stroke_moves_without_dimming_or_double_painting() {
    for cap in ["butt", "round", "square"] {
        let paint = format!("stroke-linecap='{cap}' stroke-opacity='.75'");
        let a = stroke("M2 10H20", &format!("{paint} opacity='.75'"));
        let b = stroke("M11 4V20 M20 14H2", &format!("{paint} opacity='.25'"));
        let d = if cap != "butt" {
            // The zero-length cap is hidden under the original horizontal stroke.
            "M2 12H20 M11 7V15"
        } else {
            "M2 12H20 M11 8V16"
        };
        let mid = stroke(d, &format!("{paint} opacity='.5'"));
        verify(&a, &b, &mid, 1, "Collapsed");
    }
}

#[test]
fn a_curved_stroke_can_hide_a_round_cap_at_its_end_or_interior() {
    let paint = "stroke-linecap='round'";
    let curve = "M4 16 C4 8 20 8 20 16";
    let a = stroke(curve, paint);
    for (branch, half) in [("M4 12V20", "M4 14V18"), ("M6 4V20", "M6.25 7.75V15.75")] {
        let b = stroke(&format!("{curve} {branch}"), paint);
        let mid = stroke(&format!("{curve} {half}"), paint);
        verify(&a, &b, &mid, 1, "Collapsed");
    }
}

const LENS: &str = "M4 12 C4 4 20 4 20 12 C20 20 4 20 4 12 Z";

#[test]
fn curved_branch_grows_from_its_attachment_inside_a_closed_cubic() {
    for join in ["round", "miter", "bevel"] {
        let paint = format!(
            "stroke-linecap='round' stroke-linejoin='{join}' opacity='.5' stroke-opacity='.75'"
        );
        // The attachment is at t = 1/4 on the first cubic, away from either join.
        let a = stroke(LENS, &paint);
        let b = stroke(&format!("{LENS} M6.5 7.5 C6.5 4 5 3 3 3"), &paint);
        let mid = stroke(
            &format!("{LENS} M6.5 7.5 C6.5 5.75 5.75 5.25 4.75 5.25"),
            &paint,
        );
        verify(&a, &b, &mid, 1, "Collapsed");
    }
}

#[test]
fn a_single_cubic_loop_can_cover_a_translucent_round_cap() {
    let paint = "stroke-linecap='round' stroke-opacity='.6'";
    let base = "M12 16 C1 1 23 1 12 16 Z";
    let a = stroke(base, paint);
    let b = stroke(&format!("{base} M4 8H12"), paint);
    let mid = stroke(&format!("{base} M6.453125 7.78125H10.453125"), paint);
    verify(&a, &b, &mid, 1, "Collapsed");
}

#[test]
fn uncertain_coverage_on_curves_keeps_the_warned_crossfade() {
    for (cap, base) in [
        ("square", LENS),
        ("round", "M11 12 C11 11 13 11 13 12 C13 13 11 13 11 12 Z"),
    ] {
        let paint = format!("stroke-linecap='{cap}' opacity='.5'");
        let extra = format!("{base} M12 2V12");
        let a = stroke(base, &paint);
        let b = stroke(&extra, &paint);
        let mid = icon(&format!(
            "<g fill='none' stroke='#305080' stroke-width='2' stroke-linecap='{cap}'>
             <path d='{base}' opacity='.25'/><path d='{extra}' opacity='.25'/></g>"
        ));
        verify(&a, &b, &mid, 2, "Crossfading");
    }
}

#[test]
fn a_closed_stroke_can_cover_a_new_branch_for_every_join() {
    for join in ["round", "miter", "bevel"] {
        let paint = format!("stroke-linecap='round' stroke-linejoin='{join}' opacity='.5'");
        let a = stroke("M4 4H20V20H4Z", &paint);
        let b = stroke("M4 4H20V20H4Z M12 2V12", &paint);
        let mid = stroke("M4 4H20V20H4Z M12 3V8", &paint);
        verify(&a, &b, &mid, 1, "Collapsed");
    }
}

#[test]
fn a_stroked_hole_preserves_the_compound_fill_and_opacity() {
    let paint = |d: &str| {
        icon(&format!(
            "<path d='{d}' fill='#2678af' stroke='#192830' stroke-width='2' opacity='.6'/>"
        ))
    };
    let a = paint("M3 3H21V21H3Z");
    let b = paint("M3 3H21V21H3Z M4 8V16H12V8Z");
    let mid = paint("M3 3H21V21H3Z M6 10V14H10V10Z");
    verify(&a, &b, &mid, 1, "Collapsed");
}

#[test]
fn incompatible_caps_preserve_both_original_paints() {
    let a = stroke("M2 12H20", "stroke-linecap='butt'");
    let b = stroke("M2 12H20 M11 4V20", "stroke-linecap='round'");
    let mid = icon(
        "<g fill='none' stroke='#305080' stroke-width='2'>
         <path d='M2 12H20' opacity='.5'/>
         <path d='M2 12H20 M11 4V20' stroke-linecap='round' opacity='.5'/>
         </g>",
    );
    verify(&a, &b, &mid, 2, "STYLE_MISMATCH");
}

#[test]
fn distant_extra_fades_even_when_the_shared_contours_intersect() {
    let paint = "stroke-linecap='square' opacity='.5'";
    let a = stroke("M2 8H20 M11 3V13", paint);
    let b = stroke("M2 8H20 M11 3V13 M2 20H20", paint);
    let mid = icon(
        "<g fill='none' stroke='#305080' stroke-width='2' stroke-linecap='square'>
         <path d='M2 8H20 M11 3V13' opacity='.5'/>
         <path d='M2 20H20' opacity='.25'/>
         </g>",
    );
    verify(&a, &b, &mid, 2, "disjoint");
}

#[test]
fn repeated_cubic_endpoint_controls_still_cover_a_round_cap() {
    let paint = "stroke-linecap='round' stroke-opacity='.6'";
    let base = "M4 12C4 12 12 4 20 12C12 20 4 12 4 12Z";
    let a = stroke(base, paint);
    let b = stroke(&format!("{base} M9 3V15"), paint);
    let mid = stroke(&format!("{base} M9 6V12"), paint);
    verify(&a, &b, &mid, 1, "Collapsed");
}

#[test]
fn square_cap_can_hide_at_a_perpendicular_crossing() {
    let paint = "stroke-linecap='square' stroke-opacity='.75' opacity='.6'";
    let base = "M3 3L21 21 M3 21L21 3";
    let a = stroke(base, paint);
    let b = stroke(&format!("{base} M12 2V22"), paint);
    let mid = stroke(&format!("{base} M12 7V17"), paint);
    verify(&a, &b, &mid, 1, "Collapsed");
}

#[test]
fn acute_or_short_crossings_do_not_hide_a_square_cap() {
    let paint = "stroke-linecap='square' opacity='.5'";
    for base in ["M3 3L21 21 M3 20L21 4", "M11 11L13 13 M11 13L13 11"] {
        let a = stroke(base, paint);
        let b = stroke(&format!("{base} M12 2V22"), paint);
        let out =
            execute(json!({"command":"morph","from":a,"to":b,"fields":["warnings"]})).unwrap();
        assert!(out["warnings"].to_string().contains("Crossfading"), "{out}");
    }
}

#[test]
fn exposed_square_cap_keeps_a_warned_crossfade() {
    let paint = "stroke-linecap='square' opacity='.5'";
    let a = stroke("M4 4L20 20", paint);
    let b = stroke("M4 4L20 20 M4 20L20 4", paint);
    let mid = icon(
        "<g fill='none' stroke='#305080' stroke-width='2' stroke-linecap='square'>
         <path d='M4 4L20 20' opacity='.25'/>
         <path d='M4 4L20 20 M4 20L20 4' opacity='.25'/>
         </g>",
    );
    verify(&a, &b, &mid, 2, "Crossfading");
}
