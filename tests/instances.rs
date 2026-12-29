use glyphtween::execute;
use resvg::{tiny_skia, usvg};
use serde_json::json;

fn svg(body: &str) -> String {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' viewBox='0 0 24 24'>{body}</svg>"
    )
}

fn pixels(input: &str) -> Vec<u8> {
    let tree = usvg::Tree::from_str(input, &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(192, 192).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(8., 8.),
        &mut image.as_mut(),
    );
    image.take()
}

fn reject(body: &str, code: &str) {
    let err = execute(json!({"command":"normalize", "svg":svg(body)})).unwrap_err();
    assert_eq!(err.code, code, "{err:?}");
}

#[test]
fn nested_instances_keep_paint_order_transforms_and_style_precedence() {
    let input = svg("
        <g transform='translate(1 2)' stroke='navy' fill='yellow'>
            <use href='#pair' x='2px' y='1' transform='scale(2)' fill='blue' style='fill:red'/>
            <use xlink:href='#pair' x='12' y='10' fill='green'/>
        </g>
        <defs fill='orange'>
            <g id='pair' transform='translate(1 1)'>
                <use xlink:href='#tile' x='-1'/>
                <rect x='2' y='2' width='4' height='4' fill='teal' style='fill:black;stroke:none'/>
            </g>
            <rect id='tile' width='4' height='4'/>
            <circle r='10'/>
        </defs>");
    assert_eq!(
        execute(json!({"command":"check","from":input,"to":input}))
            .unwrap_err()
            .code,
        "UNSUPPORTED_ELEMENT"
    );
    assert_eq!(
        execute(json!({"command":"inspect","svg":input})).unwrap()["paths"],
        4
    );
    let result = execute(json!({"command":"normalize","svg":input})).unwrap();
    let out = result["svg"].as_str().unwrap();
    assert_eq!(
        execute(json!({"command":"check","from":out,"to":out})).unwrap()["paths"],
        4
    );
    assert!(out.contains("M5 6 L13 6") && out.contains("stroke-width=\"2\""));
    assert!(out.contains("#ff0000") && out.contains("#008000"));
    assert!(!out.contains("href") && !out.contains("id="));
    assert!(pixels(&input) == pixels(out), "{out}");
}

#[test]
fn references_to_visible_nodes_copy_only_the_selected_subtree() {
    let input = svg(
        "<g fill='blue' transform='translate(3 5)'><path id='p' d='M1 1h2v2Z'/></g>
                     <use href='#p' x='10' fill='red'/>",
    );
    let result =
        execute(json!({"command":"normalize","svg":input,"viewBox":[0,0,48,48],"cubic":true}))
            .unwrap();
    let out = result["svg"].as_str().unwrap();
    assert!(out.contains("M8 12 C") && out.contains("M22 2 C"), "{out}");
    assert!(out.contains("#0000ff") && out.contains("#ff0000"));
}

#[test]
fn fail_closed_even_in_unreferenced_definitions() {
    for (malformed, code) in [
        ("<use/>", "INVALID_USE"),
        ("<use href='#p' xlink:href='outside.svg#p'/>", "INVALID_USE"),
        ("<use href='outside.svg#p'/>", "UNSUPPORTED_REFERENCE"),
        (
            "<use href='data:image/svg+xml,...'/>",
            "UNSUPPORTED_REFERENCE",
        ),
        ("<use href='#missing'/>", "UNKNOWN_REFERENCE"),
        ("<g id='p'/>", "DUPLICATE_ID"),
        ("<g id='a'><use href='#a'/></g>", "CYCLIC_REFERENCE"),
        (
            "<use id='a' href='#b'/><use id='b' href='#a'/>",
            "CYCLIC_REFERENCE",
        ),
        (
            "<symbol id='sym'/><use href='#sym'/>",
            "UNSUPPORTED_ELEMENT",
        ),
        ("<script/>", "UNSUPPORTED_ELEMENT"),
        ("<use href='#p' x='5%'/>", "UNSUPPORTED_UNIT"),
        ("<use href='#p' opacity='.2'/>", "UNSUPPORTED_ATTRIBUTE"),
        (
            "<use href='#p' style='opacity:.2'/>",
            "UNSUPPORTED_ATTRIBUTE",
        ),
        ("<use href='#p' width='3'/>", "UNSUPPORTED_ATTRIBUTE"),
        (
            "<use href='#p' xmlns:f='urn:fake' f:href='#p'/>",
            "UNSUPPORTED_ATTRIBUTE",
        ),
    ] {
        reject(
            &format!("<path id='p' d='M0 0L1 1'/><defs>{malformed}</defs>"),
            code,
        );
    }
    reject("<defs><path id='p' d='M0 0L1 1'/></defs>", "NO_PATHS");
    reject(
        "<use href='#p' transform='scale(2 1)' stroke='red'/><defs><line id='p' x2='3'/></defs>",
        "NONUNIFORM_STROKE",
    );
}

#[test]
fn repeated_instances_are_bounded_even_if_they_draw_nothing() {
    let mut chain = String::from("<defs><rect id='p0' width='1' height='1'/>");
    for i in 0..62 {
        chain.push_str(&format!("<use id='p{}' href='#p{i}' x='1'/>", i + 1));
    }
    let at_limit = svg(&format!("{chain}</defs><use href='#p62'/>"));
    let result = execute(json!({"command":"normalize","svg":at_limit})).unwrap();
    assert!(result["svg"].as_str().unwrap().contains("M62 0"));
    reject(
        &format!("{chain}</defs><g><use href='#p62'/></g>"),
        "GROUP_DEPTH",
    );

    let mut defs = String::from("<defs><g id='n0'/>");
    for i in 0..26 {
        defs.push_str(&format!(
            "<g id='n{}'><use href='#n{i}'/><use href='#n{i}'/></g>",
            i + 1
        ));
    }
    reject(
        &format!("{defs}</defs><use href='#n26'/>"),
        "USE_EXPANSION_LIMIT",
    );
    reject(
        &format!(
            "<defs><g id='p'><desc>{}</desc></g></defs>{}",
            "a".repeat(8192),
            "<use href='#p'/>".repeat(2048)
        ),
        "USE_EXPANSION_LIMIT",
    );
    reject(
        &format!(
            "<defs><line id='p'/></defs>{}",
            "<use href='#p'/>".repeat(1025)
        ),
        "TOO_MANY_PATHS",
    );
    reject(
        &format!(
            "<defs><path id='p' d='M0 0{}'/></defs>{}",
            "L1 1".repeat(16),
            "<use href='#p'/>".repeat(1024)
        ),
        "TOO_MANY_COMMANDS",
    );
}
