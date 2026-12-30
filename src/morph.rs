//! One-shot morphing with optional validation of the actual SVG before writing.
use crate::{Error, HELP, edits, exports, project, quality, svg, usage};
use lexopt::prelude::*;
use serde_json::json;
use std::num::NonZeroU32;
use std::path::PathBuf;

pub(crate) fn assess(
    svg: String,
    frames: u32,
    size: u32,
    warnings: &mut Vec<String>,
) -> Result<(String, bool), Error> {
    let source = quality::Source::Svg(svg);
    let report = quality::assess(&source, frames, size, false, false)?;
    warnings.extend(report.warnings);
    let quality::Source::Svg(svg) = source else {
        unreachable!()
    };
    Ok((svg, report.valid))
}

pub(crate) fn run(mut args: lexopt::Parser) -> Result<(), Error> {
    let mut inputs = Vec::<PathBuf>::new();
    let (mut output, mut duration, mut easing, mut map) = (None, None, None, None);
    let mut align = None;
    let mut format = None;
    let mut strict_fidelity = false;
    let (mut frames, mut size) = (None, None);
    let (mut auto, mut validate, mut strict, mut force, mut machine) =
        (false, false, false, false, false);
    while let Some(arg) = args.next()? {
        match arg {
            Value(file) if inputs.len() < 2 => inputs.push(file.into()),
            Short('o') | Long("output") if output.is_none() => {
                output = Some(PathBuf::from(args.value()?))
            }
            Long("duration") if duration.is_none() => {
                duration = Some(args.value()?.parse::<NonZeroU32>()?.get())
            }
            Long("format") if format.is_none() => {
                format = Some(exports::Format::parse(&args.value()?.string()?)?)
            }
            Long("easing") if easing.is_none() => easing = Some(args.value()?.string()?),
            Long("map") if map.is_none() => map = Some(edits::mapping(args.value()?.string()?)?),
            Long("align") if align.is_none() => align = Some(args.value()?.into()),
            Long("auto") if !auto => auto = true,
            Long("validate") if !validate => validate = true,
            Long("strict-fidelity") if !strict_fidelity => strict_fidelity = true,
            Long("strict") if !strict => strict = true,
            Long("frames") if frames.is_none() => frames = Some(args.value()?.parse::<u32>()?),
            Long("size") if size.is_none() => size = Some(args.value()?.parse::<u32>()?),
            Long("force") if !force => force = true,
            Long("json") if !machine => machine = true,
            Short('h') | Long("help") => {
                println!("{HELP}");
                return Ok(());
            }
            _ => return Err(arg.unexpected().into()),
        }
    }
    let [a, b] = inputs.as_slice() else {
        return Err(usage("Provide two SVG files."));
    };
    let output = output.ok_or_else(|| usage("Specify the output with -o."))?;
    if !(validate || strict) && (frames.is_some() || size.is_some()) {
        return Err(usage("Use --validate or --strict with --frames or --size."));
    }
    let (frames, size) = (frames.unwrap_or(13), size.unwrap_or(128));
    if !(2..=120).contains(&frames) || !(16..=1024).contains(&size) {
        return Err(usage("Choose 2–120 frames and 16–1024 pixels per tile."));
    }
    let svg::morph::Prepared {
        motion,
        mut warnings,
        repairs,
        ..
    } = svg::morph::prepare(
        &project::svg(a)?,
        &project::svg(b)?,
        map.as_deref(),
        &edits::guidance(align)?,
    )?
    .require_fidelity(strict_fidelity)?;
    let spec = motion.sequence(duration.unwrap_or(300), 0, false, false, easing);
    let timeline = spec.compile()?;
    let animation = project::Animation::Multi(timeline);
    let mut prepared_svg = None;
    let mut result = json!({"ok":true,"version":1,"repairs":repairs});
    if validate || strict {
        let (source, valid) = assess(animation.animate(), frames, size, &mut warnings)?;
        prepared_svg = Some(source);
        result["valid"] = json!(valid);
        if strict && !valid {
            return Err(Error::unsupported(
                "MORPH_VALIDATION_FAILED",
                format!(
                    "No output written. Review the animation. {}",
                    warnings.last().map(String::as_str).unwrap_or_default()
                ),
            ));
        }
    }
    exports::direct(
        &output,
        &animation,
        format,
        force,
        strict_fidelity,
        prepared_svg,
    )?;
    if machine {
        result["warnings"] = json!(warnings);
        result["output"] = json!(output.to_string_lossy());
        println!("{result}");
    } else {
        for warning in warnings {
            eprintln!("{warning}");
        }
        eprintln!("Wrote {}", output.display());
    }
    Ok(())
}
