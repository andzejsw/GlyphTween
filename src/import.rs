//! Import SVG and Android VectorDrawable XML into native v2 projects.
mod layer;
mod vector;

use crate::{Error, HELP, project, svg::timeline::Spec, usage};
use lexopt::prelude::*;
use serde_json::json;
use std::path::PathBuf;

pub(crate) fn convert(xml: &str) -> Result<(Spec, Vec<String>), Error> {
    if xml.trim_start().starts_with(['{', '[']) {
        return Err(Error::invalid(
            "INVALID_IMPORT",
            "Import a static SVG or Android VectorDrawable XML document. Open native projects directly with --project.",
        ));
    }
    let parsed = crate::svg::xml(xml)?;
    if parsed.root_element().has_tag_name("svg") {
        return crate::svg::Icon::import_svg(parsed.root_element()).map(|s| (s, Vec::new()));
    }
    vector::convert(&parsed)
}

pub(crate) fn run(mut args: lexopt::Parser) -> Result<(), Error> {
    let mut input = None;
    let mut dest = None;
    let mut json = false;
    let mut force = false;
    while let Some(arg) = args.next()? {
        match arg {
            Value(f) if input.is_none() => input = Some(PathBuf::from(f)),
            Short('o') | Long("output") if dest.is_none() => {
                dest = Some(PathBuf::from(args.value()?))
            }
            Long("json") if !json => json = true,
            Long("force") if !force => force = true,
            Short('h') | Long("help") => {
                println!("{HELP}");
                return Ok(());
            }
            _ => return Err(arg.unexpected().into()),
        }
    }
    let input = input.ok_or_else(|| usage("Provide a VectorDrawable XML or SVG file."))?;
    let dest = dest.ok_or_else(|| usage("Provide an output file with -o."))?;
    let data = project::asset(&input)?;
    let (spec, warnings) = convert(&data)?;
    project::write(&dest, &project::encode(&spec)?, force)?;
    if json {
        println!(
            "{}",
            json!({"version":1,"ok":true,"tracks":spec.tracks.len(),"warnings":warnings})
        );
    } else {
        for message in warnings {
            eprintln!("{message}");
        }
        eprintln!("Wrote {} tracks to {}", spec.tracks.len(), dest.display());
    }
    Ok(())
}
