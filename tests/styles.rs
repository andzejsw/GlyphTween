use glyphtween::execute;
use resvg::{tiny_skia, usvg};
use serde_json::{Value, json};

fn svg(body: &str) -> String {
    format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'>{body}</svg>")
}

fn normalize(body: &str) -> String {
    let result = execute(json!({"command":"normalize","svg":svg(body)})).unwrap();
    result["svg"].as_str().unwrap().into()
}

fn import(body: &str) -> Value {
    execute(json!({"command":"import","source":svg(body)})).unwrap()["project"].clone()
}

fn pixels(svg: &str) -> Vec<u8> {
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
    let reference = pixels(&svg(expected));
    assert!(reference.iter().any(|&v| v != 0));
    assert!(pixels(actual) == reference, "{actual}");
}

#[test]
fn specificity_source_order_and_importance_are_per_property() {
    // Test against an explicit reference, independent of the renderer’s CSS support.
    let input = r#"
        <style type="text/css"><![CDATA[
          /* A selector list has a different specificity for each match. */
          *, #main { fill: teal }
          rect { fill: blue; stroke: pink }
          .a.b { fill: purple; stroke: orange !important }
          #main { stroke: navy }
          #second { fill: yellow !important; stroke: red !important }
          .b { fill: maroon }
        ]]></style>
        <rect id="main" class="b a" x="1" y="1" width="6" height="6" style="stroke:purple" />
        <rect id="second" class="a b" x="9" y="1" width="6" height="6"
              style="stroke:teal ! IMPORTANT; stroke:red; fill:blue"/>
        <rect class="b a" x="17" y="1" width="6" height="6" />
        <rect class="b" x="1" y="10" width="6" height="6" />
        <rect class="ba" x="9" y="10" width="6" height="6" style="fill:red; FILL:green"/>
        <circle cx="20" cy="13" r="3" fill="red"/>
        <defs><style media="all">.b {fill: red; fill: navy} rect {stroke: brown}</style></defs>"#;
    let expected = r#"
        <rect x="1" y="1" width="6" height="6" fill="teal" stroke="orange"/>
        <rect x="9" y="1" width="6" height="6" fill="yellow" stroke="teal"/>
        <rect x="17" y="1" width="6" height="6" fill="purple" stroke="orange"/>
        <rect x="1" y="10" width="6" height="6" fill="navy" stroke="brown"/>
        <rect x="9" y="10" width="6" height="6" fill="green" stroke="brown"/>
        <circle cx="20" cy="13" r="3" fill="teal"/>"#;
    let out = normalize(input);
    assert_eq!(out, normalize(input));
    for token in ["style", "class", "id=", "!important", "/*"] {
        assert!(!out.contains(token));
    }
    compare(&out, expected);
    assert_eq!(
        execute(json!({"command":"check","from":out,"to":out})).unwrap()["paths"],
        6
    );
    assert!(execute(json!({"command":"check","from":svg(input),"to":svg(input)})).is_err());
    let class_only = svg("<path class='a' d='M1 1L2 2'/>");
    assert!(execute(json!({"command":"check","from":class_only,"to":class_only})).is_err());
}

#[test]
fn descendant_child_and_compound_selectors_keep_the_correct_scope() {
    let input = r#"
        <g class="panel">
          <g><g><rect class="face front" width="6" height="6"/></g></g>
          <rect class="front" x="8" width="6" height="6"/>
          <rect class="face" x="16" width="6" height="6"/>
        </g>
        <rect class="front" y="10" width="6" height="6"/>
        <style>
          svg > g.panel > g rect.face.front { fill: red }
          g.panel > rect.front { fill: green }
          .panel rect { fill: blue }
          rect.Front { fill: yellow }
        </style>"#;
    compare(
        &normalize(input),
        r#"
        <rect width="6" height="6" fill="red"/>
        <rect x="8" width="6" height="6" fill="green"/>
        <rect x="16" width="6" height="6" fill="blue"/>
        <rect y="10" width="6" height="6"/>"#,
    );
}

#[test]
fn instances_inherit_at_each_use_and_declarations_override_inherited_importance() {
    let input = r#"
        <style>svg { fill: red !important; stroke: blue }
          .tile { fill:currentColor; stroke-width:2px }
          .muted { color: teal }
          .warm { color: orange }
          .outline { stroke:inherit; fill:initial; stroke-width:unset }
          .clear { stroke: none; opacity:1 }
        </style>
        <defs color='purple' stroke='black'>
          <g id='tile' class='tile'>
            <rect x='2' y='2' width='6' height='6'/>
            <rect class='outline' stroke='red' x='2' y='12' width='6' height='6'/>
          </g>
        </defs>
        <use href='#tile' class='muted'/>
        <use href='#tile' x='12' opacity='.2' class='warm clear'/>"#;
    let expected = r#"
        <rect x='2' y='2' width='6' height='6' fill='teal' stroke='blue' stroke-width='2'/>
        <rect x='2' y='12' width='6' height='6' stroke='blue' stroke-width='2'/>
        <rect x='14' y='2' width='6' height='6' fill='orange'/>
        <rect x='14' y='12' width='6' height='6'/>"#;
    compare(&normalize(input), expected);
    let frame = execute(json!({"command":"frame","project":import(input),"at":0.5})).unwrap();
    compare(frame["svg"].as_str().unwrap(), expected);
    assert!(
        normalize("<path class='unused' style='fill:currentColor' d='M0 0'/>")
            .contains("currentColor")
    );
}

#[test]
fn import_preserves_group_compositing_and_clip_definition_inheritance() {
    let input = r#"
        <defs class="cutout">
          <clipPath id="Window"><path d="M1 1H23V23H1Z M9 9H15V15H9Z"/></clipPath>
        </defs>
        <g class="group" opacity=".8" style="clip-path: none">
          <rect class="back" width="24" height="24"/>
          <rect class="front" x="4" y="4" width="16" height="16"/>
        </g>
        <style>
          .cutout { clip-rule: evenodd }
          .group { clip-path:URL('#Window') !important; opacity:.5 }
          .back { fill: red }
          .front { fill: blue }
        </style>"#;
    let project = import(input);
    let group = &project["tracks"][0];
    assert_eq!(group["keyframes"][0]["pose"]["opacity"], 0.5);
    assert!(
        group["clip_svg"]
            .as_str()
            .unwrap()
            .contains("fill-rule=\"evenodd\"")
    );
    let frame = execute(json!({"command":"frame","project":project,"at":0})).unwrap();
    compare(
        frame["svg"].as_str().unwrap(),
        r#"
        <clipPath id="w"><path clip-rule="evenodd" d="M1 1H23V23H1Z M9 9H15V15H9Z"/></clipPath>
        <g opacity=".5" clip-path="url(#w)">
          <rect width="24" height="24" fill="red"/>
          <rect x="4" y="4" width="16" height="16" fill="blue"/>
        </g>"#,
    );
    assert!(execute(json!({"command":"normalize","svg":svg(input)})).is_err());
}

fn rejected(css: &str, code: &str) {
    let source = svg(&format!("<style>{css}</style><path d='M0 0L1 1'/>"));
    for request in [
        json!({"command":"normalize","svg":source}),
        json!({"command":"import","source":source}),
    ] {
        let err = execute(request).unwrap_err();
        assert_eq!(err.code, code, "{err:?}");
        assert!(!err.hint.is_empty());
    }
}

#[test]
fn malformed_conditional_dynamic_and_remote_styles_fail_even_when_unmatched() {
    for css in [
        ".a { fill: teal",
        ".a, {stroke:none}",
        "p {fill:red !wrong}",
        "/*",
        "p {fill}",
        "p {fill:}",
    ] {
        rejected(css, "INVALID_STYLE");
    }
    for css in [
        "@import url(https://example.org/a);",
        "@media print {p {fill:red}}",
        ".ab\\63 {fill:red}",
    ] {
        rejected(css, "UNSUPPORTED_STYLE");
    }
    for css in [
        "path:hover{fill:red}",
        "[class]{fill:red}",
        "a+b{fill:red}",
        ".1{fill:red}",
        "g > {fill:red}",
    ] {
        rejected(css, "UNSUPPORTED_SELECTOR");
    }
    for css in [
        ".a{fill:url(file:///x)}",
        ".a{fill:var(--ink)}",
        "path{stroke:url(#g); stroke:blue}",
        ".unused{filter:blur(1px)}",
    ] {
        rejected(css, "UNSUPPORTED_ATTRIBUTE");
    }
    for body in [
        "<style onload='x()'/>",
        "<style type='text/plain'/>",
        "<style media='print'/>",
        "<style><script/></style>",
        "<style xmlns='urn:fake'>path{fill:red}</style>",
        "<style id='s'/><use href='#s'/>",
        "<defs><rect style='fill:url(http://example.org)'/></defs>",
        "<style>.unused{clip-path:url(https://example.org/a#c)}</style>",
        "<style>g{opacity:.5}</style><g/>",
    ] {
        let source = svg(&format!("{body}<path d='M0 0L1 1'/>"));
        assert!(
            execute(json!({"command":"normalize","svg":source})).is_err(),
            "{body}"
        );
        if !body.contains("opacity") {
            assert!(
                execute(json!({"command":"import","source":source})).is_err(),
                "{body}"
            );
        }
    }
}

#[test]
fn css_bytes_selectors_declarations_and_match_products_are_bounded() {
    rejected(&" ".repeat(256 * 1024 + 1), "STYLE_LIMIT");
    rejected(&"g{}".repeat(1025), "STYLE_LIMIT");
    rejected(&format!("g{{{}}}", "fill:red;".repeat(8193)), "STYLE_LIMIT");
    rejected(&format!("{}{{fill:red}}", ".a".repeat(513)), "STYLE_LIMIT");
    let body = format!(
        "<style>*{{{}}}</style>{}",
        "fill:red;".repeat(4000),
        "<g/>".repeat(1000)
    );
    let err = execute(json!({"command":"normalize","svg":svg(&body)})).unwrap_err();
    assert_eq!(err.code, "STYLE_LIMIT");
}

#[test]
fn documented_example_matches_file_and_api_conversions() {
    let input = include_str!("../docs/styles.md")
        .split_once("```svg")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0
        .trim();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("tiles.svg"), input).unwrap();
    for (command, output) in [("normalize", "flat.svg"), ("import", "tiles.json")] {
        let run = std::process::Command::new(env!("CARGO_BIN_EXE_glyphtween"))
            .current_dir(dir.path())
            .args([command, "tiles.svg", "-o", output])
            .output()
            .unwrap();
        assert!(run.status.success(), "{run:?}");
        let result = std::fs::read_to_string(dir.path().join(output)).unwrap();
        if command == "normalize" {
            let api = execute(json!({"command":command,"svg":input})).unwrap();
            assert_eq!(api["svg"], result);
            assert!(result.contains("#008080") && result.contains("#ffa500"));
        } else {
            let api = execute(json!({"command":command,"source":input})).unwrap();
            assert_eq!(
                api["project"],
                serde_json::from_str::<Value>(&result).unwrap()
            );
        }
    }
}
