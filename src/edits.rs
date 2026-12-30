use crate::{
    Error, HELP, project,
    svg::{Guidance, Icon, Pair},
    usage,
};
use lexopt::prelude::*;
use serde_json::json;
use std::path::{Path, PathBuf};

pub fn mapping(value: String) -> Result<Vec<usize>, Error> {
    value
        .split(',')
        .map(|s| {
            s.trim()
                .parse::<usize>()
                .map_err(|_| usage("Provide comma-separated path numbers."))
        })
        .collect()
}

fn array(input: &Path) -> Result<serde_json::Value, Error> {
    match input.to_str() {
        Some(s) if s.trim_start().starts_with('[') => serde_json::from_str(s)
            .map_err(|e| Error::invalid("INVALID_JSON", format!("Check the inline array. {e}"))),
        _ => crate::automation::read(input),
    }
}

pub fn guidance(input: Option<PathBuf>) -> Result<Guidance, Error> {
    Guidance::parse(input.as_deref().map(array).transpose()?.as_ref())
}

pub fn repair(
    from: &Path,
    to: &Path,
    map: Option<&[usize]>,
    guide: &Guidance,
) -> Result<Pair, Error> {
    let (pair, notes) = Pair::repair(&project::svg(from)?, &project::svg(to)?, map, guide)?;
    for note in notes {
        eprintln!("{note}");
    }
    Ok(pair)
}

pub fn run(cmd: &str, mut args: lexopt::Parser) -> Result<(), Error> {
    let mut files = Vec::<PathBuf>::new();
    let mut output = None;
    let mut force = false;
    let mut path = None;
    let mut subpath = None;
    let mut shift = None;
    let mut map = None;
    let mut align = None;
    let mut ops = None;
    let mut machine = false;
    let indexed = matches!(cmd, "points" | "shift" | "reverse");
    while let Some(arg) = args.next()? {
        match arg {
            Value(f) => files.push(f.into()),
            Long("force") if cmd != "points" && !force => force = true,
            Long("json") if matches!(cmd, "points" | "edit") && !machine => machine = true,
            Long("ops") if cmd == "edit" && ops.is_none() => {
                ops = Some(PathBuf::from(args.value()?))
            }
            Long("align") if cmd == "fix" && align.is_none() => {
                align = Some(PathBuf::from(args.value()?))
            }
            Long("map") if cmd == "fix" && map.is_none() => {
                map = Some(mapping(args.value()?.string()?)?)
            }
            Long("output-dir") if cmd == "fix" && output.is_none() => {
                output = Some(PathBuf::from(args.value()?))
            }
            Short('o') | Long("output") if !matches!(cmd, "fix" | "points") && output.is_none() => {
                output = Some(PathBuf::from(args.value()?))
            }
            Long("path") if indexed && path.is_none() => {
                path = Some(args.value()?.parse::<usize>()?)
            }
            Long("subpath") if indexed && subpath.is_none() => {
                subpath = Some(args.value()?.parse::<usize>()?)
            }
            Long("points") if cmd == "shift" && shift.is_none() => {
                shift = Some(args.value()?.parse::<usize>()?)
            }
            Short('h') | Long("help") => {
                println!("{HELP}");
                return Ok(());
            }
            _ => return Err(arg.unexpected().into()),
        }
    }

    if cmd == "fix" {
        let [a, b] = files.as_slice() else {
            return Err(usage("Provide two input SVGs."));
        };
        let dir = output.ok_or_else(|| usage("Missing --output-dir."))?;
        let pair = repair(a, b, map.as_deref(), &guidance(align)?)?;
        let left = dir.join("from.svg");
        let right = dir.join("to.svg");
        std::fs::create_dir_all(&dir).map_err(|e| Error::file(&dir, e))?;
        for file in [&left, &right] {
            if file.is_dir() || (!force && file.symlink_metadata().is_ok()) {
                return Err(Error::file(file, std::io::ErrorKind::AlreadyExists.into()));
            }
        }
        project::write(&left, &pair.frame(0.), force)?;
        project::write(&right, &pair.frame(1.), force)?;
        eprintln!("Wrote {} and {}", left.display(), right.display());
    } else {
        let [file] = files.as_slice() else {
            return Err(usage("Provide one input SVG."));
        };
        if cmd == "points" {
            let result = crate::execute(json!({"command":"points","svg":project::svg(file)?,
                "path":path.unwrap_or(1),"subpath":subpath.unwrap_or(1)}))?;
            println!("{result}");
            return Ok(());
        }
        let destination = output.ok_or_else(|| usage("Missing --output."))?;
        if cmd == "edit" {
            let ops = ops.ok_or_else(|| usage("Missing --ops."))?;
            let array = array(&ops)?;
            let mut result =
                crate::execute(json!({"command":"edit","svg":project::svg(file)?,"ops":array}))?;
            project::write(&destination, result["svg"].as_str().unwrap(), force)?;
            if machine {
                result.as_object_mut().unwrap().remove("svg");
                result["output"] = json!(destination.to_string_lossy());
                println!("{result}");
            } else {
                for note in result["warnings"].as_array().unwrap() {
                    eprintln!("{}", note.as_str().unwrap());
                }
                eprintln!("Wrote {}", destination.display());
            }
            return Ok(());
        }
        let path = path.ok_or_else(|| usage("Missing --path."))?;
        let points = if cmd == "shift" {
            shift.ok_or_else(|| usage("Missing --points."))?
        } else {
            0
        };
        let mut icon = Icon::normalize(&project::svg(file)?, None, true)?;
        icon.edit(path, subpath.unwrap_or(1), cmd == "reverse", points)?;
        project::write(&destination, &icon.render(), force)?;
        eprintln!("Wrote {}", destination.display());
    }
    Ok(())
}
