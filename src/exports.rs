//! File and directory exporters share a single source of sampled frames.
use crate::{Error, HELP, android, project, quality, sprites, usage};
use lexopt::prelude::*;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Svg,
    Sheet,
    SvgFrames,
    PngFrames,
    Vector,
    Avd,
}

impl Format {
    fn parse(name: &str) -> Result<Self, Error> {
        match name {
            "svg" => Ok(Self::Svg),
            "sheet" => Ok(Self::Sheet),
            "svg-frames" => Ok(Self::SvgFrames),
            "png-frames" => Ok(Self::PngFrames),
            "vector" => Ok(Self::Vector),
            "avd" => Ok(Self::Avd),
            _ => Err(usage("Unknown --format.")),
        }
    }
}

#[derive(Default)]
struct Options {
    format: Option<Format>,
    size: Option<u32>,
    frames: Option<u32>,
    columns: Option<u32>,
    at: Option<f64>,
    force: bool,
}

impl Options {
    fn validate(&self) -> Result<Format, Error> {
        let f = self.format.unwrap_or(Format::Svg);
        if self
            .size
            .is_some_and(|x| f != Format::PngFrames || !(16..=1024).contains(&x))
        {
            return Err(usage("--size is 16–1024 pixels for png-frames."));
        }
        if self
            .at
            .is_some_and(|t| f != Format::Vector || !(0.0..=1.0).contains(&t))
        {
            return Err(usage("--at is a fraction from 0 to 1 for vector export."));
        }
        if self.frames.is_some_and(|n| {
            !matches!(f, Format::Sheet | Format::SvgFrames | Format::PngFrames)
                || !(2..=120).contains(&n)
        }) {
            return Err(usage("--frames is 2–120 for sheets and frame sequences."));
        }
        if self
            .columns
            .is_some_and(|n| f != Format::Sheet || !(1..=120).contains(&n))
        {
            return Err(usage("--columns is 1–120 for sheet export."));
        }
        Ok(f)
    }
}
pub fn run(mut args: lexopt::Parser) -> Result<(), Error> {
    let mut out = None;
    let mut file = None;
    let mut opts = Options::default();
    while let Some(arg) = args.next()? {
        match arg {
            Value(value) if out.is_none() => out = Some(PathBuf::from(value)),
            Long("project") if file.is_none() => file = Some(PathBuf::from(args.value()?)),
            Long("format") if opts.format.is_none() => {
                opts.format = Some(Format::parse(&args.value()?.string()?)?)
            }
            Long("frames") if opts.frames.is_none() => opts.frames = Some(args.value()?.parse()?),
            Long("columns") if opts.columns.is_none() => {
                opts.columns = Some(args.value()?.parse()?)
            }
            Long("size") if opts.size.is_none() => opts.size = Some(args.value()?.parse()?),
            Long("at") if opts.at.is_none() => opts.at = Some(args.value()?.parse()?),
            Long("force") if !opts.force => opts.force = true,
            Short('h') | Long("help") => {
                println!("{HELP}");
                return Ok(());
            }
            _ => return Err(arg.unexpected().into()),
        }
    }
    let destination = out.ok_or_else(|| usage("Provide the destination file or folder."))?;
    let format = opts.validate()?;
    let input = file.unwrap_or_else(|| PathBuf::from("animation.glyphtween.json"));
    let project = project::load(&input)?;
    let count = opts.frames.unwrap_or(12);
    let data = match format {
        Format::Svg => project.animate(),
        Format::Vector => android::export(&project.frame(opts.at.unwrap_or(0.)), false)?,
        Format::Avd => android::export(&project.animate(), true)?,
        Format::Sheet => {
            let mut frames = Vec::new();
            let mut bytes = 0;
            for i in 0..count {
                let frame = project.frame(fraction(i, count));
                bytes += frame.len();
                if bytes > 64 * 1024 * 1024 {
                    return Err(Error::invalid(
                        "SHEET_LIMIT",
                        "The combined SVG frames exceed 64 MiB. Reduce --frames or simplify the artwork.",
                    ));
                }
                frames.push(frame);
            }
            sprites::sheet(&frames, opts.columns.unwrap_or(count.min(4)))?
        }
        Format::SvgFrames | Format::PngFrames => {
            sequence(
                &project,
                &destination,
                count,
                format == Format::PngFrames,
                &opts,
            )?;
            eprintln!("Wrote {count} frames in {}", destination.display());
            return Ok(());
        }
    };
    project::write(&destination, &data, opts.force)?;
    eprintln!("Wrote {}", destination.display());
    Ok(())
}

fn fraction(i: u32, count: u32) -> f64 {
    f64::from(i) / f64::from(count - 1)
}

fn sequence(
    project: &project::Animation,
    dir: &Path,
    count: u32,
    png: bool,
    opts: &Options,
) -> Result<(), Error> {
    let ext = if png { "png" } else { "svg" };
    let paths: Vec<_> = (0..count)
        .map(|i| dir.join(format!("frame-{i:03}.{ext}")))
        .collect();
    // Check every destination before writing, including collisions late in a sequence.
    for path in &paths {
        if let Ok(meta) = path.symlink_metadata()
            && (!opts.force || !meta.is_file())
        {
            return Err(Error::file(path, std::io::ErrorKind::AlreadyExists.into()));
        }
    }
    std::fs::create_dir_all(dir).map_err(|e| Error::file(dir, e))?;
    // Stage on the destination volume. Large frame sets don't have to live in RAM.
    let mut staged = Vec::new();
    for i in 0..count {
        let frame = project.frame(fraction(i, count));
        let data = if png {
            let (_, image) = quality::raster(&frame, opts.size.unwrap_or(128))?;
            quality::png(&image)?
        } else {
            frame.into_bytes()
        };
        let file = project::stage(&paths[i as usize], &data)?;
        staged.push(file);
    }
    for (file, path) in staged.into_iter().zip(paths) {
        project::persist(file, &path, opts.force)?;
    }
    Ok(())
}
