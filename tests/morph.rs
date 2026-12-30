use glyphtween::execute;
use resvg::{tiny_skia, usvg};
use serde_json::{Value, json};
use std::{fs, process::Command};
use tempfile::TempDir;

const SUN: &str = include_str!("../examples/sun.svg");
const MOON: &str = include_str!("../examples/moon.svg");
const RED: &str = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><circle cx='12' cy='12' r='8' fill='#ff0000'/></svg>";
const GREEN: &str = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><rect x='4' y='4' width='16' height='16' fill='#00ff00'/></svg>";

fn icon(body: &str) -> String {
    format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'>{body}</svg>")
}

fn raster(svg: &str) -> Vec<u8> {
    let doc = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &doc,
        tiny_skia::Transform::from_scale(8., 8.),
        &mut image.as_mut(),
    );
    image.take()
}

fn compare(actual: &[u8], expected: &[u8]) {
    let mass: u64 = expected
        .iter()
        .skip(3)
        .step_by(4)
        .map(|&a| u64::from(a))
        .sum();
    let diff: u64 = actual
        .iter()
        .zip(expected)
        .map(|(&a, &b)| u64::from(a.abs_diff(b)))
        .sum();
    let error = diff as f64 / (4 * mass) as f64;
    assert!(error <= 0.015, "foreground-relative error {error:.4}");
}

fn frame(data: &Value, at: f64) -> String {
    let exported = execute(json!({"command":"frame","svg":data["svg"],"at":at})).unwrap();
    let project = execute(json!({"command":"frame","project":data["project"],"at":at})).unwrap();
    let svg = exported["svg"].as_str().unwrap();
    compare(&raster(svg), &raster(project["svg"].as_str().unwrap()));
    svg.to_owned()
}

fn verify(from: &str, to: &str) -> Value {
    let result=execute(json!({"command":"morph","from":from,"to":to,"fields":["project","svg","repairs","warnings"]})).unwrap();
    assert_eq!(result["valid"], true, "{:?}", result["warnings"]);
    compare(&raster(&frame(&result, 0.)), &raster(from));
    compare(&raster(&frame(&result, 1.)), &raster(to));
    for t in [0.25, 0.5, 0.75] {
        frame(&result, t);
    }
    result
}

#[test]
fn changing_fill_uses_real_color_interpolation() {
    let result = verify(RED, GREEN);
    let mid = frame(&result, 0.5);
    assert!(mid.contains("#808000"), "{mid}");
    assert_eq!(result["project"]["tracks"].as_array().unwrap().len(), 1);
    let strict = execute(json!({"command":"animate","from":RED,"to":GREEN})).unwrap_err();
    assert_eq!(strict.code, "UNSUPPORTED_ELEMENT");
    let auto = execute(json!({"command":"animate","from":RED,"to":GREEN,"auto":true})).unwrap();
    assert_eq!(auto["svg"], result["svg"]);
}

#[test]
fn fading_rays_and_compound_strokes_preserve_endpoints_in_both_directions() {
    let simple =
        icon("<path d='M4 4V20' stroke='currentColor' stroke-width='2' stroke-linecap='round'/>");
    let extra = simple.replace("M4 4V20", "M4 4V20 M14 6Q21 12 14 18");
    for (a, b) in [(SUN, MOON), (simple.as_str(), extra.as_str())] {
        for (from, to) in [(a, b), (b, a)] {
            let result = verify(from, to);
            assert!(result["repairs"].as_u64().unwrap() >= 2);
            assert!(frame(&result, 0.5).contains("opacity=\"0.5\""));
        }
    }
}

#[test]
fn fill_and_stroke_alpha_width_and_path_opacity_are_independent() {
    let a = icon(
        "<path d='M5 5H19V19H5Z' fill='none' stroke='red' stroke-width='2' stroke-opacity='.25'/>",
    );
    let b = icon(
        "<path d='M5 5H19V19H5Z' fill='#00ff00' fill-opacity='.6' stroke='blue' stroke-width='4' stroke-opacity='.75' opacity='.5'/>",
    );
    let mid = frame(&verify(&a, &b), 0.5);
    for attrib in [
        "fill-opacity=\"0.3\"",
        "stroke=\"#800080\"",
        "stroke-width=\"3\"",
        "stroke-opacity=\"0.5\"",
        "opacity=\"0.75\"",
    ] {
        assert!(mid.contains(attrib), "missing {attrib} in {mid}");
    }
}

fn run(dir: &TempDir, args: &[&str], exit: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn one_shot_cli_and_agent_return_the_same_validated_animation() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("sun.svg"), SUN).unwrap();
    fs::write(dir.path().join("moon.svg"), MOON).unwrap();
    let args = [
        "morph",
        "sun.svg",
        "moon.svg",
        "--duration",
        "400",
        "--auto",
        "--validate",
        "-o",
        "icon.svg",
        "--json",
    ];
    let result = run(&dir, &args, 0);
    assert_eq!(result["valid"], true);
    assert_eq!(result["output"], "icon.svg");
    assert_eq!(result["repairs"], 9);
    assert!(result.get("svg").is_none() && result.get("project").is_none());
    let saved = fs::read_to_string(dir.path().join("icon.svg")).unwrap();
    let req = json!({"command":"morph","from":SUN,"to":MOON,"duration_ms":400});
    let api = execute(req.clone()).unwrap();
    assert_eq!(api["svg"], saved);
    assert_eq!(api["warnings"], result["warnings"]);
    assert_eq!(api["repairs"], result["repairs"]);
    assert!(api.get("project").is_none());
    let mut compact = req;
    compact["fields"] = json!(["repairs"]);
    assert_eq!(
        execute(compact).unwrap(),
        json!({"ok":true,"valid":true,"repairs":9,"version":1})
    );
    assert_eq!(run(&dir, &args, 4)["code"], "OUTPUT_EXISTS");
    assert_eq!(
        fs::read_to_string(dir.path().join("icon.svg")).unwrap(),
        saved
    );
}

#[test]
fn strict_assessment_precedes_writing_even_with_force() {
    let dir = tempfile::tempdir().unwrap();
    let clipped = icon("<path d='M-5 5H20V20H-5Z'/>");
    fs::write(dir.path().join("a.svg"), clipped).unwrap();
    let file = dir.path().join("out.svg");
    fs::write(&file, "previous").unwrap();
    let mut args = [
        "morph", "a.svg", "a.svg", "--strict", "--force", "-o", "out.svg", "--json",
    ];
    let failed = run(&dir, &args, 3);
    assert_eq!(failed["code"], "MORPH_VALIDATION_FAILED");
    assert_eq!(fs::read_to_string(&file).unwrap(), "previous");
    args[3] = "--validate";
    let success = run(&dir, &args, 0);
    assert_eq!(success["valid"], false);
    assert_ne!(fs::read_to_string(file).unwrap(), "previous");
    let err = run(
        &dir,
        &[
            "morph",
            "a.svg",
            "a.svg",
            "-o",
            "bad.svg",
            "--frames",
            "0",
            "--validate",
            "--json",
        ],
        2,
    );
    assert_eq!(err["code"], "USAGE");
    assert!(!dir.path().join("bad.svg").exists());
}

#[test]
fn unsupported_style_changes_are_explicit_and_never_ignored() {
    for (a, b, code) in [
        ("stroke='currentColor'", "stroke='red'", "UNRESOLVED_COLOR"),
        (
            "stroke='red' stroke-linecap='round'",
            "stroke='blue'",
            "STYLE_MISMATCH",
        ),
        (
            "fill='red' fill-rule='evenodd'",
            "fill='blue'",
            "STYLE_MISMATCH",
        ),
    ] {
        let path = |attrs: &str| icon(&format!("<path d='M4 4H20V20H4Z' {attrs}/>"));
        let err = execute(json!({"command":"morph","from":path(a),"to":path(b)})).unwrap_err();
        assert_eq!(err.code, code);
        assert_eq!(err.path, Some(1));
    }
}

#[test]
fn a_new_stroke_fades_in_without_a_black_flash() {
    let from = icon("<path d='M4 4H20V20H4Z' fill='#ff000080'/>");
    let to = icon(
        "<path d='M4 4H20V20H4Z' stroke-linejoin='round' stroke='blue' stroke-width='3' fill='red'/>",
    );
    let result = verify(&from, &to);
    let mid = frame(&result, 0.5);
    assert!(mid.contains("stroke=\"#0000ff\"") && mid.contains("stroke-opacity=\"0.5\""));
}

#[test]
fn empty_holes_and_extra_islands_can_grow_or_shrink() {
    let from = icon("<path fill-rule='evenodd' d='M2 2H22V22H2Z'/>");
    let to = icon("<path fill-rule='evenodd' d='M2 2H22V22H2Z M6 6H10V10H6Z M14 14H18V18H14Z'/>");
    for (a, b) in [(&from, &to), (&to, &from)] {
        let result = verify(a, b);
        assert_eq!(result["project"]["tracks"].as_array().unwrap().len(), 1);
        assert!(result["warnings"].to_string().contains("Collapsed"));
    }
}

#[test]
fn automatic_sequences_keep_one_geometry_per_key_and_return_to_the_start() {
    let play = include_str!("../examples/play-unsplit.svg");
    let pause = include_str!("../examples/pause.svg");
    for (a, b) in [(play, pause), (SUN, MOON), (MOON, SUN)] {
        let request = json!({"command":"animate","keyframes":[a,b,a],"auto":true,"duration_ms":900,"easing":"ease-in"});
        let result = execute(request.clone()).unwrap();
        assert_eq!(result, execute(request).unwrap());
        for track in result["project"]["tracks"].as_array().unwrap() {
            let keys = &track["keyframes"];
            assert_eq!(keys[0]["svg"], keys[2]["svg"]);
            assert_eq!(keys[0]["pose"], keys[2]["pose"]);
            assert_eq!(keys[0]["easing"], "ease-in");
            assert_eq!(keys[1]["easing"], "ease-in");
            assert!(keys[2].get("easing").is_none());
        }
        for (t, expected) in [(0., a), (0.5, b), (1., a)] {
            compare(&raster(&frame(&result, t)), &raster(expected));
        }
        for t in [0.25, 0.49999, 0.50001, 0.75] {
            frame(&result, t);
        }
    }
}

#[test]
fn three_distinct_poses_keep_color_opacity_width_and_viewport_in_reverse() {
    let end = icon(
        "<g transform='translate(3 3)'><path d='M1 1L17 1L15 17L9 16L1 17Z' opacity='.6' fill='#0000ff80' stroke='black' stroke-width='2'/></g>",
    );
    let green = GREEN
        .replace("0 0 24 24", "0 0 48 48")
        .replace("<rect ", "<rect transform='scale(2)' ");
    let result = execute(
        json!({"command":"animate","keyframes":[RED,green,end],"auto":true,"reverse":true}),
    )
    .unwrap();
    for (t, expected) in [(0., end.as_str()), (0.5, GREEN), (1., RED)] {
        compare(&raster(&frame(&result, t)), &raster(expected));
    }
    for t in [0.25, 0.75] {
        frame(&result, t);
    }
}

#[test]
fn guided_layered_pair_keeps_pin_when_paint_changes() {
    let a = icon("<path d='M1 1 H20 V20 H1Z' fill='red'/>");
    let b = a.replace("red", "green");
    let result=execute(json!({"command":"morph","from":a,"to":b,"align":[{"pins":[[1,1,2]]}],"fields":["project","svg"]})).unwrap();
    let target = &result["project"]["tracks"][0]["keyframes"][1]["svg"];
    let points = execute(json!({"command":"points","svg":target})).unwrap();
    assert_eq!(points["anchors"][0]["xy"], json!([20.0, 1.0]));
    compare(&raster(&frame(&result, 1.)), &raster(&b));
}

#[test]
fn automatic_sequences_check_key_indices_and_shared_grid_budget() {
    let result = execute(json!({"command":"animate","keyframes":[RED,GREEN,"<svg>"],"auto":true}))
        .unwrap_err();
    assert!(result.hint.starts_with("Keyframe 3."), "{result:?}");
    let many = icon(&"<path d='M1 1L4 1L2 4Z'/>".repeat(129));
    assert_eq!(
        execute(json!({"command":"animate","keyframes":[RED,many,GREEN],"auto":true}))
            .unwrap_err()
            .code,
        "MORPH_LIMIT"
    );
    let mut keys = vec![RED.to_string(); 256];
    keys[0] = icon(&format!("<path d='M1 1{}Z'/>", "l0.01 0.01 ".repeat(520)));
    assert_eq!(
        execute(json!({"command":"animate","keyframes":keys,"auto":true}))
            .unwrap_err()
            .code,
        "ALIGNMENT_LIMIT"
    );
    assert_eq!(
        execute(json!({"command":"animate","keyframes":[RED,GREEN,RED],"map":[1],"auto":true}))
            .unwrap_err()
            .code,
        "INVALID_REQUEST"
    );
}
