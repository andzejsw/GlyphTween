//! File and directory exporters share a single source of sampled frames.
use crate::{Error, HELP, project, quality, sprites, usage, web};
use lexopt::prelude::*;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Svg,
    Sheet,
    SvgFrames,
    PngFrames,
    Vector,
    Avd,
    Web,
    Zip,
}

impl Format {
    pub(crate) fn parse(name: &str) -> Result<Self, Error> {
        match name {
            "svg" => Ok(Self::Svg),
            "sheet" => Ok(Self::Sheet),
            "svg-frames" => Ok(Self::SvgFrames),
            "png-frames" => Ok(Self::PngFrames),
            "vector" => Ok(Self::Vector),
            "avd" => Ok(Self::Avd),
            "web" => Ok(Self::Web),
            "zip" => Ok(Self::Zip),
            _ => Err(usage("Unknown --format.")),
        }
    }
    pub(crate) fn infer(path: &Path) -> Self {
        match path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("xml") => Self::Avd,
            Some("zip") => Self::Zip,
            _ => Self::Svg,
        }
    }

    pub(crate) fn fidelity(self) -> &'static str {
        match self {
            Self::Svg => "svg",
            Self::Avd => "avd",
            _ => "",
        }
    }
}

#[derive(Default)]
struct Options {
    strict_fidelity: bool,
    format: Option<Format>,
    size: Option<u32>,
    frames: Option<u32>,
    fps: Option<u32>,
    columns: Option<u32>,
    at: Option<f64>,
    force: bool,
    json: bool,
}

impl Options {
    fn validate(&self) -> Result<Format, Error> {
        let f = self.format.unwrap_or(Format::Svg);
        if self.fps.is_some()
            && (self.frames.is_some()
                || !matches!(
                    f,
                    Format::Sheet
                        | Format::SvgFrames
                        | Format::PngFrames
                        | Format::Web
                        | Format::Zip
                ))
        {
            return Err(usage(
                "Use --fps without --frames for sheets, frame sequences or bundles.",
            ));
        }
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
            Long("fps") if opts.fps.is_none() => opts.fps = Some(args.value()?.parse()?),
            Long("strict-fidelity") if !opts.strict_fidelity => opts.strict_fidelity = true,
            Long("json") if !opts.json => opts.json = true,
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
    match write(&destination, &project, format, &opts, None)? {
        Written::Frames(count) => {
            if opts.json {
                println!(
                    "{}",
                    serde_json::json!({"ok":true,"version":1,"output":destination.to_string_lossy(),"frames":count})
                );
            } else {
                eprintln!("Wrote {count} frames in {}", destination.display());
            }
        }
        Written::Bytes(bytes) => {
            if opts.json {
                println!(
                    "{}",
                    serde_json::json!({"ok":true,"version":1,"output":destination.to_string_lossy(),"bytes":bytes})
                );
            } else {
                eprintln!("Wrote {}", destination.display());
            }
        }
    }
    Ok(())
}

pub(crate) fn direct(
    destination: &Path,
    animation: &project::Animation,
    format: Option<Format>,
    force: bool,
    strict_fidelity: bool,
    svg: Option<String>,
) -> Result<(), Error> {
    let format = format.unwrap_or_else(|| Format::infer(destination));
    let opts = Options {
        force,
        strict_fidelity,
        ..Options::default()
    };
    write(destination, animation, format, &opts, svg).map(|_| ())
}

enum Written {
    Bytes(usize),
    Frames(u32),
}

fn write(
    destination: &Path,
    project: &project::Animation,
    format: Format,
    opts: &Options,
    prepared_svg: Option<String>,
) -> Result<Written, Error> {
    project.require_fidelity(opts.strict_fidelity, format.fidelity())?;
    let count = match opts.fps {
        Some(rate) => web::frame_count(project, rate)?,
        None => opts.frames.unwrap_or(12),
    };
    let data = match format {
        Format::Svg => match prepared_svg {
            Some(svg) => svg.into_bytes(),
            None => project.animate().into_bytes(),
        },
        Format::Vector => project.android(Some(opts.at.unwrap_or(0.)))?.into_bytes(),
        Format::Avd => project.android(None)?.into_bytes(),
        Format::Web | Format::Zip => web::bundle(
            project,
            if format == Format::Web { "web" } else { "zip" },
            opts.fps,
        )?,
        Format::Sheet => sprites::sheet(
            count,
            opts.columns.unwrap_or(count.min(4)),
            64 * 1024 * 1024,
            |i| frame(project, opts.fps, i, count),
        )?
        .0
        .into_bytes(),
        Format::SvgFrames | Format::PngFrames => {
            sequence(
                project,
                destination,
                count,
                format == Format::PngFrames,
                opts,
            )?;
            return Ok(Written::Frames(count));
        }
    };
    project::write_bytes(destination, &data, opts.force)?;
    Ok(Written::Bytes(data.len()))
}

pub(crate) fn frame(project: &project::Animation, fps: Option<u32>, i: u32, count: u32) -> String {
    project.frame(match fps {
        Some(rate) => web::at(project, rate, i),
        None => f64::from(i) / f64::from(count - 1),
    })
}

fn sequence(
    project: &project::Animation,
    dir: &Path,
    count: u32,
    png: bool,
    opts: &Options,
) -> Result<(), Error> {
    let ext = if png { "png" } else { "svg" };
    let width = if count > 1000 { 4 } else { 3 };
    let paths: Vec<_> = (0..count)
        .map(|i| dir.join(format!("frame-{i:0width$}.{ext}")))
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
        let frame = frame(project, opts.fps, i, count);
        let data = if png {
            let (_, image) = quality::raster(&frame, opts.size.unwrap_or(128))?;
            quality::png(image)?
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
