//! Browser-free inspection and raster export.
use crate::{Error, HELP, project, sampling, score, usage};
pub(crate) mod key_samples;
use key_samples::{Plan, Sampling};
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

    pub fn sampler(&self) -> Result<impl Fn(f64) -> Result<String, Error> + '_, Error> {
        let doc = match self {
            Self::Svg(s) => Some(sampling::parse(s)?),
            Self::Project(_) => None,
        };
        Ok(move |t| match &doc {
            Some(doc) => sampling::sample_doc(doc, t),
            None => self.frame(t),
        })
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
fn render_document(svg: &str) -> Result<roxmltree::Document<'_>, Error> {
    const MAX_GROUPS: usize = 64;
    // Share one XML tree between the recursion guard and the renderer.
    let doc = roxmltree::Document::parse(svg)
        .map_err(|e| Error::invalid("RENDER_ERROR", e.to_string()))?;
    if doc.descendants().len() > MAX_GROUPS
        && doc.descendants().any(|node| {
            node.has_tag_name("g")
                && node
                    .ancestors()
                    .filter(|p| p.has_tag_name("g"))
                    .nth(MAX_GROUPS)
                    .is_some()
        })
    {
        return Err(Error::unsupported(
            "RENDER_DEPTH",
            format!(
                "Flatten nested groups or parent tracks to at most {MAX_GROUPS} SVG group levels before rendering."
            ),
        ));
    }
    Ok(doc)
}

pub fn raster(svg: &str, size: u32) -> Result<(usvg::Tree, Pixmap), Error> {
    let mut raster = Raster::new(size)?;
    let tree = raster.draw(svg)?;
    Ok((tree, raster.image))
}

/// One square scratch surface per sampling pass. Keep the offline resource
/// policy and renderer options fixed while changing the SVG between frames.
pub(crate) struct Raster {
    image: Pixmap,
    options: usvg::Options<'static>,
}

impl Raster {
    pub(crate) fn new(size: u32) -> Result<Self, Error> {
        let image = Pixmap::new(size, size).ok_or_else(|| usage("Invalid pixel size."))?;
        let options = usvg::Options {
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            ..Default::default()
        };
        Ok(Self { image, options })
    }

    pub(crate) fn pixels(&self) -> &Pixmap {
        &self.image
    }

    pub(crate) fn draw(&mut self, svg: &str) -> Result<usvg::Tree, Error> {
        let doc = render_document(svg)?;
        let tree = usvg::Tree::from_xmltree(&doc, &self.options)
            .map_err(|e| Error::invalid("RENDER_ERROR", e.to_string()))?;
        drop(doc);
        let (w, h) = (tree.size().width(), tree.size().height());
        let image = &mut self.image;
        let size = image.width();
        let px = size as f32;
        let scale = (px / w).min(px / h);
        if !scale.is_finite() || scale <= 0.0 {
            return Err(Error::invalid("RENDER_ERROR", "Check the SVG viewport."));
        }
        image.data_mut().fill(0);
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
        Ok(tree)
    }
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
    #[serde(skip_serializing_if = "Option::is_none")]
    sampling: Option<Sampling>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total_findings: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    findings: Option<Vec<score::Finding>>,
}

fn validate(
    source: &Source,
    plan: &Plan,
    size: u32,
    json: bool,
    strict: bool,
    allow_empty_ends: bool,
) -> Result<(), Error> {
    let report = inspect(source, plan, size, strict, allow_empty_ends)?;
    if json {
        println!("{}", serde_json::to_string(&report).unwrap());
    } else {
        for warning in &report.warnings {
            eprintln!("{warning}");
        }
        eprintln!(
            "{} frames checked, {} with findings.",
            report.frames,
            report.warnings.len()
        );
        if plan.skipped_neighbors > 0 {
            eprintln!(
                "{} optional neighbor probes skipped.",
                plan.skipped_neighbors
            );
        }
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
    inspect(
        source,
        &Plan::uniform(frames),
        size,
        strict,
        allow_empty_ends,
    )
}

pub fn assess_project(
    source: &Source,
    frames: u32,
    size: u32,
    strict: bool,
    allow_empty_ends: bool,
    key_aware: bool,
    project: Option<&serde_json::Value>,
) -> Result<Report, Error> {
    if !key_aware {
        return assess(source, frames, size, strict, allow_empty_ends);
    }
    let plan = Plan::keys(frames, size, &key_samples::spec(project)?)?;
    inspect(source, &plan, size, strict, allow_empty_ends)
}

fn inspect(
    source: &Source,
    plan: &Plan,
    size: u32,
    strict: bool,
    allow_empty_ends: bool,
) -> Result<Report, Error> {
    let mut warnings = Vec::new();
    let report = score::inspect(
        source,
        plan,
        size,
        allow_empty_ends,
        None,
        Some(&mut warnings),
    )?;
    let details = report.sampling.is_some();
    Ok(Report {
        version: 1,
        ok: report.valid || !strict,
        valid: report.valid,
        frames: report.frames,
        self_intersections: report.self_intersections,
        clipped_frames: report.clipped_frames,
        unexpected_empty_frames: report.unexpected_empty_frames,
        warnings,
        sampling: report.sampling,
        total_findings: details.then_some(report.total_findings),
        findings: details.then_some(report.findings),
    })
}

pub fn png(mut image: Pixmap) -> Result<Vec<u8>, Error> {
    // The encoder needs straight alpha. Convert only translucent pixels
    // and consume the owned buffer instead of copying a complete sheet.
    for pixel in image.data_mut().as_chunks_mut::<4>().0 {
        if pixel[3] != 255 && pixel[3] != 0 {
            let c = resvg::tiny_skia::PremultipliedColorU8::from_rgba(
                pixel[0], pixel[1], pixel[2], pixel[3],
            )
            .ok_or_else(|| Error::invalid("RENDER_ERROR", "Invalid premultiplied pixel."))?
            .demultiply();
            pixel.copy_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
    }
    encode_rgba(&image)
}

fn encode_rgba(image: &Pixmap) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(image.data()))
        .map_err(|e| Error::invalid("RENDER_ERROR", e.to_string()))?;
    Ok(bytes)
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
    let render = source.sampler()?;
    let mut tile = Raster::new(size)?;
    for i in 0..frames {
        let t = f64::from(i) / f64::from(frames - 1);
        tile.draw(&render(t)?)?;
        image.draw_pixmap(
            ((i % columns) * size) as i32,
            ((i / columns) * size) as i32,
            tile.pixels().as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    // Source-over on an opaque background stays opaque. No unpremultiply pass.
    encode_rgba(&image)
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
    let mut key_aware = false;
    while let Some(arg) = args.next()? {
        match arg {
            Value(f) if input.is_none() => input = Some(PathBuf::from(f)),
            Long("json") if validation && !json => json = true,
            Long("strict") if validation && !strict => strict = true,
            Long("allow-empty-ends") if validation && !allow_empty_ends => allow_empty_ends = true,
            Long("key-aware") if validation && !key_aware => key_aware = true,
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
    let path = input.ok_or_else(|| usage("Provide an SVG export or JSON project."))?;
    if key_aware {
        let data = project::asset(&path)?;
        if !data.trim_start().starts_with('{') {
            return Err(key_samples::native_only());
        }
        let source = Source::Project(project::decode(&data)?);
        let spec = serde_json::from_str(&data).map_err(|_| key_samples::native_only())?;
        let plan = Plan::keys(frames, size, &spec)?;
        return validate(&source, &plan, size, json, strict, allow_empty_ends);
    }
    let source = Source::load(&path)?;
    if validation {
        validate(
            &source,
            &Plan::uniform(frames),
            size,
            json,
            strict,
            allow_empty_ends,
        )
    } else {
        let path = output.ok_or_else(|| usage("Missing --output."))?;
        let bytes = preview(&source, frames, size, columns)?;
        project::write_bytes(&path, &bytes, force)?;
        eprintln!("Wrote {}", path.display());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successive_frames_do_not_retain_paint_or_padding() {
        let mut raster = Raster::new(37).unwrap();
        let full = "<svg viewBox='0 0 8 8'><rect width='8' height='8'/></svg>";
        let narrow = "<svg viewBox='0 0 4 8'><circle cx='2' cy='4' r='2'/></svg>";
        let empty = "<svg viewBox='0 0 8 4'/>";
        for svg in [full, narrow, empty, full] {
            raster.draw(svg).unwrap();
            let fresh = super::raster(svg, 37).unwrap().1;
            assert_eq!(raster.pixels().data(), fresh.data());
        }
    }

    #[test]
    fn opaque_sheet_encoding_matches_the_general_encoder() {
        let mut sheet = Pixmap::new(32, 32).unwrap();
        sheet.fill(resvg::tiny_skia::Color::from_rgba8(247, 248, 252, 255));
        let svg = "<svg viewBox='0 0 8 8'><circle cx='4' cy='4' r='3' opacity='.45'/></svg>";
        let (_, tile) = raster(svg, 32).unwrap();
        sheet.draw_pixmap(
            0,
            0,
            tile.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        assert!(sheet.pixels().iter().all(|p| p.alpha() == 255));
        assert_eq!(encode_rgba(&sheet).unwrap(), png(sheet).unwrap());
    }
}
