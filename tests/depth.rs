use glyphtween::execute;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

const ICON: &str = "<svg viewBox='0 0 24 24'><path d='M1 1H23V23Z'/></svg>";

fn nested_svg(depth: usize) -> String {
    format!(
        "<svg viewBox='0 0 24 24'>{}<path d='M1 1H23V23Z'/>{}</svg>",
        "<g opacity='0.99'>".repeat(depth),
        "</g>".repeat(depth)
    )
}

fn project(count: usize) -> Value {
    let pose = json!({"translate":[0.01,0],"scale":[0.99,0.99],"pivot":[12,12],
                      "rotation":0.1,"opacity":0.999});
    let tracks: Vec<_> = (0..count)
        .map(|i| {
            json!({"id":i.to_string(), "parent":i.checked_sub(1).map(|p| p.to_string()),
            "keyframes":[{"svg":ICON,"pose":pose,"at":0},{"svg":ICON,"pose":pose,"at":1}]})
        })
        .collect();
    json!({"version":2,"duration_ms":300,"tracks":tracks})
}

#[test]
fn rendered_depth_counts_groups_created_by_transforms() {
    let request = json!({"command":"export","format":"png-frames","frames":2,
                         "size":16,"project":project(32)});
    assert_eq!(execute(request).unwrap_err().code, "RENDER_DEPTH");
    let at_limit = json!({"command":"validate","frames":2,"size":16,"svg":nested_svg(64)});
    assert_eq!(execute(at_limit).unwrap()["frames"], 2);
}

#[test]
fn excessive_nesting_is_a_per_item_batch_error() {
    let requests = json!([
        {"command":"preview","frames":2,"size":16,"svg":nested_svg(65)},
        {"command":"validate","frames":2,"size":16,"project":project(128)},
        {"command":"validate","frames":2,"size":16,"svg":nested_svg(512)},
        {"command":"validate","frames":2,"size":16,"svg":ICON}
    ]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_glyphtween"))
        .args(["batch", "--jobs", "2"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(requests.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    for i in 0..3 {
        assert_eq!(report["results"][i]["code"], "RENDER_DEPTH");
    }
    assert_eq!(report["results"][3]["ok"], true);
}

#[test]
fn a_mask_needs_a_drawing_track_in_the_project() {
    let mut data = project(1);
    data["tracks"][0]["mask"] = json!(true);
    let err = execute(json!({"command":"export","project":data})).unwrap_err();
    assert_eq!(err.code, "INVALID_TIMELINE");
    let mut data = project(2);
    data["tracks"][0]["mask"] = json!(true);
    let output = execute(json!({"command":"export","project":data})).unwrap();
    let frame = execute(json!({"command":"frame","svg":output["svg"],"at":0})).unwrap();
    assert!(frame["svg"].as_str().unwrap().contains("clip-path"));
}
