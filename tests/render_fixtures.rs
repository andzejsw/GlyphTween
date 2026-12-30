//! Keep the checked-in, human-reviewed examples as decoded pixel fixtures.
use base64::Engine;
use glyphtween::execute;
use resvg::tiny_skia::Pixmap;
use serde_json::{Value, json};

fn compare(source: Value, size: usize, golden: &[u8]) {
    let mut req = source;
    req["command"] = "preview".into();
    req["frames"] = 7.into();
    req["columns"] = 7.into();
    req["size"] = size.into();
    let result = execute(req).unwrap();
    let image = base64::engine::general_purpose::STANDARD
        .decode(result["png_base64"].as_str().unwrap())
        .unwrap();
    let actual = Pixmap::decode_png(&image).unwrap();
    let expected = Pixmap::decode_png(golden).unwrap();
    assert_eq!(actual.width() as usize, 7 * size);
    assert_eq!(actual.height() as usize, size);
    assert_eq!(actual.width(), expected.width());
    assert_eq!(actual.height(), expected.height());
    // Bound per-frame differences, allowing subpixel rounding across CPU targets.
    for frame in 0..7 {
        let mut delta = 0u64;
        for y in 0..size {
            let start = (y * 7 + frame) * size * 4;
            let range = start..start + size * 4;
            delta += actual.data()[range.clone()]
                .iter()
                .zip(&expected.data()[range])
                .map(|(x, y)| u64::from(x.abs_diff(*y)))
                .sum::<u64>();
        }
        let mean = delta as f64 / (size * size * 4) as f64;
        assert!(mean < 0.25, "frame {frame}: mean byte difference {mean}");
    }
}

#[test]
fn checkmark_trim_and_paint_match_reviewed_frames() {
    let p: Value = serde_json::from_str(include_str!("../docs/trace.json")).unwrap();
    compare(
        json!({"project":p}),
        96,
        include_bytes!("../docs/trace.png"),
    );
}

#[test]
fn sun_moon_alignment_and_fades_match_reviewed_frames() {
    let result = execute(json!({
        "command": "morph",
        "from": include_str!("../examples/sun.svg"),
        "to": include_str!("../examples/moon.svg"),
        "duration_ms": 400
    }))
    .unwrap();
    compare(
        json!({"svg":result["svg"]}),
        80,
        include_bytes!("../docs/sun-moon.png"),
    );
}
