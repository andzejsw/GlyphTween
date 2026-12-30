//! Pack trusted, static GlyphTween frames into a row-major SVG sheet.

use crate::{Error, svg};
use roxmltree::{Document, Node};
use std::fmt::Write;

/// Keep only one sampled frame alongside the sheet, even at high frame rates.
/// Return the per-tile viewBox so CSS playback preserves the aspect ratio.
pub fn sheet(
    count: u32,
    columns: u32,
    byte_limit: usize,
    mut sample: impl FnMut(u32) -> String,
) -> Result<(String, [f64; 4]), Error> {
    if count == 0 || columns == 0 {
        return Err(Error::invalid(
            "INVALID_SHEET",
            "Provide at least one frame and one column.",
        ));
    }
    let columns = columns.min(count);
    let rows = count.div_ceil(columns);
    let mut out = String::new();
    let mut viewport = None;
    let too_large = || {
        Error::invalid(
            "SHEET_LIMIT",
            "The SVG sheet exceeds the output budget. Reduce the frame count or simplify the artwork.",
        )
    };
    for i in 0..count {
        let frame = sample(i);
        if frame.len() > byte_limit.saturating_sub(out.len()) {
            return Err(too_large());
        }
        let doc = Document::parse(&frame)
            .map_err(|e| Error::invalid("INVALID_XML", format!("Check frame {}. {e}", i + 1)))?;
        let root = doc.root_element();
        if !root.has_tag_name("svg") {
            return Err(Error::invalid(
                "INVALID_SVG",
                "Each frame needs an SVG root.",
            ));
        }
        let view = svg::view_box(root.attribute("viewBox").unwrap_or(""))?;
        let [left, top, w, h] = view;
        if let Some(first) = viewport {
            if first != view {
                return Err(Error::unsupported(
                    "VIEWBOX_MISMATCH",
                    "Use the same viewBox for all frames in a sheet.",
                ));
            }
        } else {
            viewport = Some(view);
            let width = w * f64::from(columns);
            let height = h * f64::from(rows);
            writeln!(
                out,
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#
            ).unwrap();
        }

        // A nested viewport preserves the original origin and clips overshoot
        // from strokes and transformed layers at the exact cell boundary.
        let x = w * f64::from(i % columns);
        let y = h * f64::from(i / columns);
        writeln!(
            out,
            r#"<svg x="{x}" y="{y}" width="{w}" height="{h}" viewBox="{left} {top} {w} {h}" overflow="hidden">"#
        ).unwrap();
        for child in root.children().filter(Node::is_element) {
            copy_element(&mut out, child, i);
        }
        out.push_str("</svg>\n");
    }
    out.push_str("</svg>\n");
    if out.len() > byte_limit {
        return Err(too_large());
    }
    Ok((out, viewport.unwrap()))
}

// SVG IDs are document-wide even inside nested viewports. Insert the same
// prefix at each generated definition and URL without rewriting path data.
fn copy_element(out: &mut String, node: Node<'_, '_>, index: u32) {
    let frame = node.document().input_text();
    let range = node.range();
    let mut cursor = range.start;
    for attr in node.descendants().flat_map(|n| n.attributes()) {
        let at = match attr.name() {
            "id" => attr.range_value().start,
            "clip-path" if frame[attr.range_value()].starts_with("url(#") => {
                attr.range_value().start + "url(#".len()
            }
            _ => continue,
        };
        out.push_str(&frame[cursor..at]);
        write!(out, "f{index}-").unwrap();
        cursor = at;
    }
    out.push_str(&frame[cursor..range.end]);
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;
    use resvg::{tiny_skia, usvg};

    fn sheet(frames: &[String], columns: u32) -> Result<String, Error> {
        super::sheet(frames.len() as u32, columns, usize::MAX, |i| {
            frames[i as usize].clone()
        })
        .map(|(svg, _)| svg)
    }

    fn render(svg: &str) -> tiny_skia::Pixmap {
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
        let size = tree.size().to_int_size();
        let mut pixels = tiny_skia::Pixmap::new(size.width() * 4, size.height() * 4).unwrap();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(4., 4.),
            &mut pixels.as_mut(),
        );
        pixels
    }

    #[test]
    fn layered_tiles_render_like_the_individual_frames() {
        let spec: svg::timeline::Spec =
            serde_json::from_str(include_str!("../docs/layers.json")).unwrap();
        let timeline = spec.compile().unwrap();
        let frames = [0., 0.25, 0.5].map(|t| timeline.frame(t));
        let svg = sheet(&frames, 2).unwrap();
        assert!(!svg.contains("<animate"));
        let pixels = render(&svg);
        assert_eq!((pixels.width(), pixels.height()), (192, 192));
        for (i, frame) in frames.iter().enumerate() {
            let single = render(frame);
            let x = (i % 2) as i32 * 96;
            let y = (i / 2) as i32 * 96;
            let tile = pixels
                .clone_rect(tiny_skia::IntRect::from_xywh(x, y, 96, 96).unwrap())
                .unwrap();
            let delta: usize = tile
                .data()
                .iter()
                .zip(single.data())
                .map(|(a, b)| a.abs_diff(*b) as usize)
                .sum();
            assert!(
                delta < single.data().len(),
                "tile {i} has total channel error {delta}"
            );
        }
    }

    #[test]
    fn shifted_nonsquare_viewports_isolate_clips_and_leave_unused_cells_clear() {
        let frame = |clip: &str| {
            format!(
                "<svg xmlns='http://www.w3.org/2000/svg' viewBox='-3 4 12 6'>
              <defs><clipPath id='clip0'><path d='{clip}'/></clipPath></defs>
              <g clip-path='url(#clip0)'><path d='M-50 -50 H50 V50 H-50 Z'/></g>
            </svg>"
            )
        };
        let right = frame("M3 -50 H50 V50 H3 Z");
        let left = frame("M-50 -50 H3 V50 H-50 Z");
        let svg = sheet(&[right.clone(), left, right], 2).unwrap();
        let doc = Document::parse(&svg).unwrap();
        assert_eq!(doc.root_element().attribute("viewBox"), Some("0 0 24 12"));
        let pixels = render(&svg);
        assert_eq!((pixels.width(), pixels.height()), (96, 48));
        for y in 0..48 {
            for x in 0..96 {
                let expected = (24..48).contains(&x) || (y < 24 && (48..72).contains(&x));
                assert_eq!(
                    pixels.pixel(x, y).unwrap().alpha() > 0,
                    expected,
                    "at {x},{y}"
                );
            }
        }
    }

    #[test]
    fn rejects_empty_grids_and_mismatched_frames() {
        let a = "<svg viewBox='0 0 1 1'/>".to_owned();
        let b = "<svg viewBox='0 0 2 1'/>".to_owned();
        assert!(sheet(&[], 1).is_err());
        assert!(sheet(std::slice::from_ref(&a), 0).is_err());
        assert_eq!(sheet(&[a, b], 2).unwrap_err().code, "VIEWBOX_MISMATCH");
    }

    #[test]
    fn sheet_budget_includes_the_generated_grid_and_wrappers() {
        let tile = "<svg viewBox='0 0 1 1'/>";
        let exact = super::sheet(2, 1, 4096, |_| tile.to_owned())
            .unwrap()
            .0
            .len();
        assert!(super::sheet(2, 1, exact, |_| tile.to_owned()).is_ok());
        let error = super::sheet(2, 1, exact - 1, |_| tile.to_owned()).unwrap_err();
        assert_eq!(error.code, "SHEET_LIMIT");
    }
}
