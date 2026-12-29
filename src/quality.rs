//! Browser-free inspection and raster export.
use crate::{Error, HELP, analysis, project, sampling, usage};
use lexopt::prelude::*;
use resvg::{
    tiny_skia::{Pixmap, PixmapPaint, Transform},
    usvg,
};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub enum Source {
    Project(project::Animation),
    Svg(String),
}

impl Source {
    pub fn load(path: &Path) -> Result<Self, Error> {
        let contents = project::asset(path)?;
        if contents.trim_start().starts_with('{')
            || path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        {
            Ok(Self::Project(project::decode(&contents)?))
        } else {
            Ok(Self::Svg(contents))
        }
    }

    pub fn frame(&self, t: f64) -> Result<String, Error> {
        match self {
            Self::Project(p) => Ok(p.frame(t)),
            Self::Svg(s) => sampling::sample(s, t),
        }
    }
}

// Both sampled SMIL and compiled projects can create deep group trees.
// One layer can add several groups for transforms, opacity and clipping.
fn check_render_depth(svg: &str) -> Result<(), Error> {
    const MAX_GROUPS: usize = 64;
    // Each group needs an opening tag. Skip a second parse for small icons.
    if svg.matches('<').nth(MAX_GROUPS).is_none() {
        return Ok(());
    }
    // Use our iterative roxmltree 0.21 parser here. usvg's bundled 0.20
    // descends recursively while parsing, before any render limits apply.
    let doc = roxmltree::Document::parse(svg)
        .map_err(|e| Error::invalid("RENDER_ERROR", e.to_string()))?;
    if doc.descendants().any(|node| {
        node.has_tag_name("g")
            && node
                .ancestors()
                .filter(|p| p.has_tag_name("g"))
                .nth(MAX_GROUPS)
                .is_some()
    }) {
        return Err(Error::unsupported(
            "RENDER_DEPTH",
            format!(
                "Flatten nested groups or parent tracks to at most {MAX_GROUPS} SVG group levels before rendering."
            ),
        ));
    }
    Ok(())
}

pub fn raster(svg: &str, size: u32) -> Result<(usvg::Tree, Pixmap), Error> {
    check_render_depth(svg)?;
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(svg, &options)
        .map_err(|e| Error::invalid("RENDER_ERROR", e.to_string()))?;
    let (w, h) = (tree.size().width(), tree.size().height());
    let px = size as f32;
    let scale = (px / w).min(px / h);
    if !scale.is_finite() || scale <= 0.0 {
        return Err(Error::invalid("RENDER_ERROR", "Check the SVG viewport."));
    }
    let mut image = Pixmap::new(size, size).ok_or_else(|| usage("Invalid pixel size."))?;
    let fit = Transform::from_row(
        scale,
        0.,
        0.,
        scale,
        (px - w * scale) * 0.5,
        (px - h * scale) * 0.5,
    );
    resvg::render(&tree, fit, &mut image.as_mut());
    // The pixel buffer includes square padding outside a non-square viewport.
    // Don't let off-canvas shapes bleed into that margin or hide an empty frame.
    if w != h {
        let inset = ((px - w.min(h) * scale) * 0.5).round() as usize;
        let side = size as usize;
        for (i, row) in image.data_mut().chunks_exact_mut(4 * side).enumerate() {
            if w > h && (i < inset || i >= side - inset) {
                row.fill(0);
            } else if w < h {
                row[..4 * inset].fill(0);
                row[4 * (side - inset)..].fill(0);
            }
        }
    }
    Ok((tree, image))
}

#[derive(Default, Serialize)]
pub(crate) struct Report {
    version: u8,
    ok: bool,
    pub(crate) valid: bool,
    frames: u32,
    self_intersections: usize,
    clipped_frames: u32,
    unexpected_empty_frames: u32,
    pub(crate) warnings: Vec<String>,
}

fn validate(
    source: &Source,
    frames: u32,
    size: u32,
    json: bool,
    strict: bool,
    allow_empty_ends: bool,
) -> Result<(), Error> {
    let report = assess(source, frames, size, strict, allow_empty_ends)?;
    if json {
        println!("{}", serde_json::to_string(&report).unwrap());
    } else {
        for warning in &report.warnings {
            eprintln!("{warning}");
        }
        eprintln!(
            "{frames} frames checked, {} with findings.",
            report.warnings.len()
        );
    }
    if !report.ok {
        return Err(Error::unsupported(
            "QUALITY_WARNINGS",
            "Review the reported frames.",
        ));
    }
    Ok(())
}
pub fn assess(
    source: &Source,
    frames: u32,
    size: u32,
    strict: bool,
    allow_empty_ends: bool,
) -> Result<Report, Error> {
    let mut report = Report {
        version: 1,
        ok: true,
        frames,
        ..Default::default()
    };
    for i in 0..frames {
        let t = f64::from(i) / f64::from(frames - 1);
        let (tree, pixmap) = raster(&source.frame(t)?, size)?;
        let stats = analysis::analyze(&tree, &pixmap)?;
        report.clipped_frames += u32::from(stats.clipped);
        let empty = stats.empty && !(allow_empty_ends && (i == 0 || i + 1 == frames));
        report.unexpected_empty_frames += u32::from(empty);
        report.self_intersections += stats.intersections;
        if stats.clipped || empty || stats.intersections != 0 {
            report.warnings.push(format!(
                "Sample {} at {t:.4}: {} crossings, clipped={}, empty={}",
                i + 1,
                stats.intersections,
                stats.clipped,
                stats.empty
            ));
        }
    }
    report.valid = report.warnings.is_empty();
    report.ok = report.valid || !strict;
    Ok(report)
}

pub fn png(image: &Pixmap) -> Result<Vec<u8>, Error> {
    image
        .encode_png()
        .map_err(|e| Error::invalid("RENDER_ERROR", e.to_string()))
}

pub fn preview(source: &Source, frames: u32, size: u32, columns: u32) -> Result<Vec<u8>, Error> {
    let rows = frames.div_ceil(columns);
    let (width, height) = (size * columns, size * rows);
    if u64::from(width) * u64::from(height) > 16_777_216 {
        return Err(usage(
            "Use a smaller tile size or fewer frames. The sheet exceeds 16 megapixels.",
        ));
    }
    let mut image =
        Pixmap::new(width, height).ok_or_else(|| usage("Invalid preview dimensions."))?;
    image.fill(resvg::tiny_skia::Color::from_rgba8(247, 248, 252, 255));
    for i in 0..frames {
        let t = f64::from(i) / f64::from(frames - 1);
        let (_, tile) = raster(&source.frame(t)?, size)?;
        image.draw_pixmap(
            ((i % columns) * size) as i32,
            ((i / columns) * size) as i32,
            tile.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    png(&image)
}

pub fn run(cmd: &str, mut args: lexopt::Parser) -> Result<(), Error> {
    let validation = cmd == "validate";
    let mut frames = None;
    let mut columns = None;
    let mut size = None;
    let mut input = None;
    let mut output = None;
    let (mut strict, mut force, mut json) = (false, false, false);
    let mut allow_empty_ends = false;
    while let Some(arg) = args.next()? {
        match arg {
            Value(f) if input.is_none() => input = Some(PathBuf::from(f)),
            Long("json") if validation && !json => json = true,
            Long("strict") if validation && !strict => strict = true,
            Long("allow-empty-ends") if validation && !allow_empty_ends => allow_empty_ends = true,
            Long("frames") if frames.is_none() => frames = Some(args.value()?.parse::<u32>()?),
            Long("size") if size.is_none() => size = Some(args.value()?.parse::<u32>()?),
            Long("columns") if !validation && columns.is_none() => {
                columns = Some(args.value()?.parse::<u32>()?)
            }
            Long("force") if !validation && !force => force = true,
            Short('o') | Long("output") if !validation && output.is_none() => {
                output = Some(PathBuf::from(args.value()?))
            }
            Short('h') | Long("help") => {
                println!("{HELP}");
                return Ok(());
            }
            _ => return Err(arg.unexpected().into()),
        }
    }
    let frames = frames.unwrap_or(12);
    let columns = columns.unwrap_or(frames.min(4));
    let size = size.unwrap_or(128);
    if !(2..=120).contains(&frames) || !(1..=120).contains(&columns) || !(16..=1024).contains(&size)
    {
        return Err(usage(
            "Choose 2–120 frames, 1–120 columns and a tile size of 16–1024 pixels.",
        ));
    }
    let source =
        Source::load(&input.ok_or_else(|| usage("Provide an SVG export or JSON project."))?)?;
    if validation {
        validate(&source, frames, size, json, strict, allow_empty_ends)
    } else {
        let path = output.ok_or_else(|| usage("Missing --output."))?;
        let bytes = preview(&source, frames, size, columns)?;
        project::write_bytes(&path, &bytes, force)?;
        eprintln!("Wrote {}", path.display());
        Ok(())
    }
}
