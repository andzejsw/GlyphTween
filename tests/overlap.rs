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
fn nearest_round_cap_hides_a_point_on_a_curved_stroke() {
    let paint = "stroke-linecap='round'";
    let curve = "M4 16 C4 8 20 8 20 16";
    let a = stroke(curve, paint);
    let b = stroke(&format!("{curve} M6 4V20"), paint);
    let mid = stroke(&format!("{curve} M5 10V18"), paint);
    verify(&a, &b, &mid, 1, "Collapsed");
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
