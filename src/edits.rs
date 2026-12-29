use crate::{
    Error, HELP, project,
    svg::{Icon, Pair},
    usage,
};
use lexopt::prelude::*;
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

pub fn repair(from: &Path, to: &Path, map: Option<&[usize]>) -> Result<Pair, Error> {
    let (pair, notes) = Pair::repair(&project::svg(from)?, &project::svg(to)?, map)?;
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
    while let Some(arg) = args.next()? {
        match arg {
            Value(f) => files.push(f.into()),
            Long("force") if !force => force = true,
            Long("map") if cmd == "fix" && map.is_none() => {
                map = Some(mapping(args.value()?.string()?)?)
            }
            Long("output-dir") if cmd == "fix" && output.is_none() => {
                output = Some(PathBuf::from(args.value()?))
            }
            Short('o') | Long("output") if cmd != "fix" && output.is_none() => {
                output = Some(PathBuf::from(args.value()?))
            }
            Long("path") if cmd != "fix" && path.is_none() => {
                path = Some(args.value()?.parse::<usize>()?)
            }
            Long("subpath") if cmd != "fix" && subpath.is_none() => {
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
        let pair = repair(a, b, map.as_deref())?;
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
        let destination = output.ok_or_else(|| usage("Missing --output."))?;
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
