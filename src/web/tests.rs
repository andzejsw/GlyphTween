use super::*;
use crate::project;
use flate2::read::DeflateDecoder;
use std::{collections::BTreeMap, io::Read};

fn pair(duration_ms: u32) -> Animation {
    let project = json!({
        "version":1, "duration_ms":duration_ms,
        "from":"<svg viewBox='-4 1 24 12'><path d='M0 4H4V8Z'/></svg>",
        "to":"<svg viewBox='-4 1 24 12'><path d='M0 4H16V8Z'/></svg>"
    });
    project::decode(&project.to_string()).unwrap()
}

// Follow the central directory as a ZIP reader would, independently verify
// each local header, decompress its payload and check the recorded CRC.
fn unpack(bytes: &[u8]) -> BTreeMap<String, String> {
    let short = |at| u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as usize;
    let long = |at| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let end = bytes.len() - 22;
    assert_eq!(&bytes[end..end + 4], b"PK\x05\x06");
    let mut entry = long(end + 16);
    assert_eq!(long(end + 12), end - entry);
    assert_eq!(short(end + 8), short(end + 10));
    let mut files = BTreeMap::new();
    for _ in 0..short(end + 10) {
        assert_eq!(&bytes[entry..entry + 4], b"PK\x01\x02");
        let local = long(entry + 42);
        assert_eq!(&bytes[local..local + 4], b"PK\x03\x04");
        assert_eq!(&bytes[local + 4..local + 30], &bytes[entry + 6..entry + 32]);
        assert_eq!(short(local + 8), 8);
        let name_len = short(entry + 28);
        let name = &bytes[entry + 46..entry + 46 + name_len];
        assert_eq!(name, &bytes[local + 30..local + 30 + name_len]);
        let start = local + 30 + name_len;
        let mut data = String::new();
        DeflateDecoder::new(&bytes[start..start + long(entry + 20)])
            .read_to_string(&mut data)
            .unwrap();
        assert_eq!(data.len(), long(entry + 24));
        assert_eq!(crc32fast::hash(data.as_bytes()) as usize, long(entry + 16));
        let path = String::from_utf8(name.to_vec()).unwrap();
        assert!(files.insert(path, data).is_none());
        entry += 46 + name_len;
    }
    assert_eq!(entry, end);
    files
}

#[test]
fn zip_samples_exact_ticks_and_a_partial_interval_in_both_default_variants() {
    let project = pair(75);
    let bytes = bundle(&project, "zip", None).unwrap();
    assert_eq!(bytes, bundle(&project, "zip", None).unwrap());
    let files = unpack(&bytes);
    let manifest: Value = serde_json::from_str(&files["manifest.json"]).unwrap();
    assert_eq!(manifest["duration_ms"], 75);
    assert_eq!(manifest["delay_ms"], 0);
    assert_eq!(manifest["loop"], false);
    assert_eq!(files.len(), 1 + 4 + 6);
    for (i, (fps, count)) in [(30, 4), (60, 6)].into_iter().enumerate() {
        let variant = &manifest["variants"][i];
        assert_eq!(variant["fps"], fps);
        assert_eq!(variant["frame_count"], count);
        for index in 0..count {
            let path = format!("{fps}fps/frame-{index:04}.svg");
            let t = (f64::from(index) / (75. * f64::from(fps) / 1000.)).min(1.);
            assert_eq!(variant["frames"][index as usize], path);
            assert_eq!(files[&path], project.frame(t));
        }
    }
}

#[test]
fn web_matches_the_sampled_sheet_and_holds_the_endpoint() {
    let project = pair(125);
    let bytes = bundle(&project, "web", Some(20)).unwrap();
    assert_eq!(bytes, bundle(&project, "web", Some(20)).unwrap());
    let files = unpack(&bytes);
    assert_eq!(files.len(), 4);
    let css = &files["sprites.css"];
    assert!(css.contains("animation: glyphtween-20 125ms step-end 0ms 1 both"));
    assert!(css.contains("aspect-ratio: 24 / 12"));
    assert!(css.contains(r#"url("20fps/sheet.svg") 0% 0% / 200% 200%"#));
    for (time, x, y) in [(0, 0, 0), (40, 100, 0), (80, 0, 100), (100, 100, 100)] {
        assert!(css.contains(&format!("{time}% {{ background-position: {x}% {y}%; }}")));
    }
    let expected = crate::sprites::sheet(4, 2, 4096, |i| {
        project.frame([0., 0.4, 0.8, 1.][i as usize])
    })
    .unwrap();
    assert_eq!(files["20fps/sheet.svg"], expected.0);
    let tiny = unpack(&bundle(&pair(1), "web", Some(1)).unwrap());
    assert!(tiny["sprites.css"].contains("100% { background-position: 100% 0%; }"));
}

#[test]
fn web_isolates_clips_and_uses_only_numeric_project_metadata_in_the_page() {
    let mut source: Value = serde_json::from_str(include_str!("../../docs/layers.json")).unwrap();
    source["duration_ms"] = json!(100);
    source["delay_ms"] = json!(750);
    source["tracks"][2]["id"] = json!("../../<script>alert(1)</script>");
    let project = project::decode(&source.to_string()).unwrap();
    let files = unpack(&bundle(&project, "web", None).unwrap());
    assert_eq!(files.len(), 5);
    assert!(files.values().all(|text| !text.contains("script")));
    let manifest: Value = serde_json::from_str(&files["manifest.json"]).unwrap();
    assert_eq!(manifest["loop"], true);
    assert_eq!(manifest["delay_ms"], 750);
    for (index, fps) in [30, 60].into_iter().enumerate() {
        let variant = &manifest["variants"][index];
        assert_eq!(variant["fps"], fps);
        assert_eq!(variant["frame_count"], fps / 10 + 1);
        let sheet = &files[variant["sheet"].as_str().unwrap()];
        let doc = roxmltree::Document::parse(sheet).unwrap();
        let frames: Vec<_> = doc
            .root_element()
            .children()
            .filter(|n| n.is_element())
            .collect();
        assert_eq!(frames.len(), fps / 10 + 1);
        for (i, tile) in frames.iter().enumerate() {
            let clip = format!("f{i}-clip2");
            assert_eq!(
                tile.descendants().find_map(|n| n.attribute("id")),
                Some(clip.as_str())
            );
            let url = format!("url(#{clip})");
            assert_eq!(
                tile.descendants().find_map(|n| n.attribute("clip-path")),
                Some(url.as_str())
            );
        }
        assert!(files["index.html"].contains(&format!(r#"class="glyphtween-{fps}""#)));
        assert!(files["sprites.css"].contains(&format!(
            "glyphtween-{fps} 100ms step-end 750ms infinite both"
        )));
    }
}

#[test]
fn frame_limits_use_wide_arithmetic_and_reject_bad_defaults_before_sampling() {
    assert_eq!(frame_count(&pair(10_000), 120).unwrap(), 1201);
    assert_eq!(
        frame_count(&pair(10_001), 120).unwrap_err().code,
        "FRAME_LIMIT"
    );
    assert_eq!(
        frame_count(&pair(u32::MAX), 120).unwrap_err().code,
        "FRAME_LIMIT"
    );
    assert_eq!(
        bundle(&pair(20_001), "zip", None).unwrap_err().code,
        "FRAME_LIMIT"
    );
    for rate in [0, 121, u32::MAX] {
        assert_eq!(
            bundle(&pair(1), "web", Some(rate)).unwrap_err().code,
            "INVALID_FPS"
        );
    }
    assert_eq!(
        bundle(&pair(1), "bad", None).unwrap_err().code,
        "INVALID_FORMAT"
    );
}
