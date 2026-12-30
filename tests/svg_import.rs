use glyphtween::execute;
use resvg::{tiny_skia, usvg};
use serde_json::{Value, json};
use std::process::Command;

const HORIZON: &str = include_str!("../examples/horizon.svg");

fn source(body: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{body}</svg>"#)
}
fn import(xml: &str) -> Value {
    let result = execute(json!({"command":"import","source":xml})).unwrap();
    assert_eq!(result["warnings"], json!([]));
    result["project"].clone()
}
fn frame(project: &Value, t: f64) -> String {
    execute(json!({"command":"frame","project":project,"at":t})).unwrap()["svg"]
        .as_str()
        .unwrap()
        .into()
}
fn render(svg: &str) -> Vec<u8> {
    let doc = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &doc,
        tiny_skia::Transform::from_scale(8., 8.),
        &mut image.as_mut(),
    );
    image.take()
}
fn compare(actual: &str, expected: &str) {
    let a = render(actual);
    let b = render(expected);
    let sum: u64 = b.iter().map(|&x| u64::from(x)).sum();
    let delta: u64 = a
        .iter()
        .zip(&b)
        .map(|(&x, &y)| u64::from(x.abs_diff(y)))
        .sum();
    assert!(
        sum > 0 && delta * 250 < sum,
        "Pixel delta {delta}/{sum}: {actual}"
    );
}

#[test]
fn svg_clip_survives_vector_roundtrip_and_keeps_editable_names() {
    let mut project = import(HORIZON);
    assert_eq!(project["tracks"][0]["id"], "landscape");
    assert_eq!(project["tracks"][2]["id"], "sun");
    assert!(project["tracks"][0]["clip_svg"].is_string());
    compare(&frame(&project, 0.5), HORIZON);
    let vector = execute(json!({"command":"export","format":"vector","project":project})).unwrap();
    let xml = vector["xml"].as_str().unwrap();
    assert!(xml.contains("<clip-path"));
    compare(&frame(&import(xml), 0.5), HORIZON);
    project["tracks"][2]["keyframes"][1]["pose"] = json!({"translate":[0,10]});
    let moving = execute(json!({"command":"export","format":"avd","project":project})).unwrap();
    let xml = moving["xml"].as_str().unwrap();
    assert!(xml.contains("<clip-path") && xml.contains("translateY"));
    assert!(render(&frame(&project, 0.)) != render(&frame(&project, 1.)));
}

#[test]
fn transformed_and_reused_clips_preserve_scope_with_use_and_inline_styles() {
    let original = source(
        r##"
        <defs>
          <rect id="square" width="6" height="8"/>
          <clipPath id="window" transform="translate(1 1)"><use href="#square"/></clipPath>
        </defs>
        <g transform="translate(3 2)" clip-path="url(#window)" opacity=".75">
          <rect width="14" height="12" fill="blue"/>
          <path d="M1 4H15V15H1Z" fill="red"/>
        </g>
        <rect transform="translate(11 10)" width="12" height="14" style="fill:green;clip-path:url(#window)"/>
        <circle cx="21" cy="21" r="2" fill="orange"/>
    "##,
    );
    let project = import(&original);
    compare(&frame(&project, 0.5), &original);
    let animated = execute(json!({"command":"export","project":project})).unwrap();
    compare(animated["svg"].as_str().unwrap(), &original);
}

#[test]
fn nested_clipped_groups_keep_intersections_and_evenodd_clip_holes() {
    let original = source(
        r#"
        <defs>
          <clipPath id="ring"><path clip-rule="evenodd" d="M1 1H23V23H1Z M9 9H15V15H9Z"/></clipPath>
          <clipPath id="halves"><rect width="12" height="12"/><rect x="12" y="12" width="12" height="12"/></clipPath>
        </defs>
        <g clip-path="url(#ring)"><rect width="24" height="24" clip-path="url(#halves)" fill="teal"/></g>
    "#,
    );
    let project = import(&original);
    compare(&frame(&project, 0.), &original);
    let err = execute(json!({"command":"export","format":"avd","project":project})).unwrap_err();
    assert_eq!(err.code, "UNSUPPORTED_ANDROID");
}

#[test]
fn never_discards_an_unsupported_clip_or_loads_external_references() {
    for (body, code) in [
        (
            r#"<path clip-path="url(#missing)" d="M0 0H2"/>"#,
            "INVALID_CLIP",
        ),
        (
            r#"<path clip-path="url(https://example.org/a#c)" d="M0 0H2"/>"#,
            "UNSUPPORTED_REFERENCE",
        ),
        (
            r#"<clipPath id="a"/><path clip-path="url(#a)" d="M0 0H2"/>"#,
            "INVALID_CLIP",
        ),
        (
            r#"<clipPath id="a" clip-path="url(#a)"><circle r="2"/></clipPath><path clip-path="url(#a)" d="M0 0H2"/>"#,
            "UNSUPPORTED_CLIP",
        ),
        (
            r#"<path d="M2 3H4" stroke-miterlimit="0"/>"#,
            "UNSUPPORTED_ATTRIBUTE",
        ),
        (r#"<g><script>1</script></g>"#, "UNSUPPORTED_ELEMENT"),
    ] {
        let error = execute(json!({"command":"import","source":source(body)})).unwrap_err();
        assert_eq!(error.code, code, "{body}");
    }
    assert!(execute(json!({"command":"normalize","svg":HORIZON})).is_err());
}

#[test]
fn file_and_api_import_agree_for_both_xml_formats() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("project.json");
    for (path, xml) in [
        ("examples/horizon.svg", HORIZON),
        (
            "examples/needle.xml",
            include_str!("../examples/needle.xml"),
        ),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
            .args(["import", path, "--force", "--json", "-o"])
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        let p: Value = serde_json::from_slice(&std::fs::read(&output).unwrap()).unwrap();
        assert_eq!(p, import(xml));
    }
}

#[test]
fn bounding_box_clips_use_curve_extrema_and_local_group_coordinates() {
    for target in [
        r#"<path transform="translate(2 2)" d="M1 14 C1 -2 17 -2 17 14Z" clip-path="url(#box)"/>"#,
        r#"<g clip-path="url(#box)" transform="translate(1 1)"><rect x="1" y="2" width="12" height="10"/><rect transform="translate(8 8)" width="12" height="12"/></g>"#,
    ] {
        let input = source(&format!(
            r#"<defs><clipPath id="box" clipPathUnits="objectBoundingBox"><rect width=".7" height=".5"/></clipPath></defs>{target}"#
        ));
        compare(&frame(&import(&input), 0.), &input);
    }
}
