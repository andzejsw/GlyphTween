use crate::{
    Error, HELP, project,
    svg::{Guidance, Icon, Pair},
    usage,
};
use lexopt::prelude::*;
use serde_json::json;
use std::path::{Path, PathBuf};

type Fields = &'static str;
type Actions = &'static [(Fields, Fields, Fields)];

// Geometry and timeline recipes use the same operation table for discovery
// and validation. Geometry accepts a path selector on every operation.
pub(crate) struct Recipe {
    pub actions: Actions,
    pub geometry: bool,
}

// Patch operations need at least one update. Selectors elsewhere can be omitted.
fn is_patch(op: &str) -> bool {
    matches!(op, "set_key" | "set_timing" | "set_channel_key")
}

impl Recipe {
    pub fn operation(&self, data: &serde_json::Value) -> Result<(Fields, Fields), Error> {
        let code = if self.geometry {
            "INVALID_EDIT"
        } else {
            "INVALID_TIMELINE_EDIT"
        };
        let Some(&(op, required, optional)) = self.actions.iter().find(|a| data["op"] == a.0)
        else {
            let command = if self.geometry { "edit" } else { "timeline" };
            return Err(Error::invalid(
                code,
                format!("Choose an op from glyphtween schema --command {command}."),
            ));
        };
        let fields = data.as_object().unwrap();
        for k in required.split_ascii_whitespace() {
            if !fields.contains_key(k) {
                return Err(Error::invalid(code, format!("Missing {k} for {op}.")));
            }
        }
        for k in fields.keys() {
            if k != "op"
                && !(self.geometry && k == "path")
                && !required
                    .split_ascii_whitespace()
                    .chain(optional.split_ascii_whitespace())
                    .any(|name| name == k)
            {
                return Err(Error::invalid(code, format!("Unknown field {k} for {op}.")));
            }
        }
        if is_patch(op)
            && !optional
                .split_ascii_whitespace()
                .any(|k| fields.contains_key(k))
        {
            return Err(Error::invalid(
                code,
                "Provide at least one field to change.",
            ));
        }
        Ok((op, optional))
    }

    pub fn variants(&self) -> serde_json::Value {
        let mut variants = Vec::new();
        for &(op, required, optional) in self.actions {
            let needed: Vec<_> = required.split_ascii_whitespace().collect();
            let mut allowed = vec!["op"];
            if self.geometry {
                allowed.push("path");
            }
            allowed.extend_from_slice(&needed);
            allowed.extend(optional.split_ascii_whitespace());
            let mut rule =
                json!({"properties":{"op":{"const":op}},"propertyNames":{"enum":allowed}});
            if !needed.is_empty() {
                rule["required"] = json!(needed);
            }
            if !self.geometry {
                if needed.contains(&"track") {
                    rule["properties"]["track"] = if op == "add_track" {
                        json!({"type":"object","required":["id","keyframes"]})
                    } else {
                        json!({"type":"string","minLength":1})
                    };
                }
                if is_patch(op) {
                    rule["minProperties"] = (needed.len() + 2).into();
                }
            }
            variants.push(rule);
        }
        serde_json::Value::Array(variants)
    }
}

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

pub(crate) fn array(input: &Path) -> Result<serde_json::Value, Error> {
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
    let mut dry_run = false;
    let mut suggest = false;
    let mut changes = false;
    let mut track = None;
    let mut index = None;
    let indexed = matches!(cmd, "points" | "shift" | "reverse");
    let recipe = matches!(cmd, "edit" | "timeline");
    while let Some(arg) = args.next()? {
        match arg {
            Value(f) => files.push(f.into()),
            Long("force") if cmd != "points" && !force => force = true,
            Long("json") if (cmd == "points" || recipe) && !machine => machine = true,
            Long("dry-run") if recipe && !dry_run => dry_run = true,
            Long("suggest") if cmd == "timeline" && !suggest => suggest = true,
            Long("changes") if cmd == "timeline" && !changes => changes = true,
            Long("track") if cmd == "points" && track.is_none() => {
                track = Some(args.value()?.string()?)
            }
            Long("index") if cmd == "points" && index.is_none() => {
                index = Some(args.value()?.parse::<usize>()?)
            }
            Long("ops") if recipe && ops.is_none() => ops = Some(PathBuf::from(args.value()?)),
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
            return Err(usage("Provide one input file."));
        };
        if cmd == "points" {
            let mut request =
                json!({"command":"points","path":path.unwrap_or(1),"subpath":subpath.unwrap_or(1)});
            match (track, index) {
                (Some(id), Some(i)) => {
                    request["project"] = crate::automation::read(file)?;
                    request["track"] = id.into();
                    request["index"] = i.into();
                }
                (None, None) => request["svg"] = project::svg(file)?.into(),
                _ => {
                    return Err(usage(
                        "Use --track and --index together for project points.",
                    ));
                }
            }
            let result = crate::execute(request)?;
            println!("{result}");
            return Ok(());
        }
        if recipe {
            dry_run |= suggest;
            if output.is_none() && !dry_run {
                return Err(usage("Provide --output or --dry-run."));
            }
            let ops = ops.ok_or_else(|| usage("Missing --ops."))?;
            let mut request = json!({"command":cmd});
            request["ops"] = array(&ops)?;
            let timeline = cmd == "timeline";
            if suggest {
                request["suggest"] = true.into();
            }
            if dry_run {
                request["dry_run"] = true.into();
            } else if changes {
                request["fields"] = json!(["project", "edits", "tracks", "changes"]);
            }
            let key = if timeline { "project" } else { "svg" };
            request[key] = if timeline {
                crate::automation::read(file)?
            } else {
                project::svg(file)?.into()
            };
            let mut result = crate::execute(request)?;
            if dry_run {
                println!("{result}");
                return Ok(());
            }
            let destination = output.ok_or_else(|| usage("Missing --output."))?;
            let output = result[key].take();
            if timeline {
                project::write(&destination, &project::encode(&output)?, force)?;
            } else {
                project::write(&destination, output.as_str().unwrap(), force)?;
            }
            if machine || changes {
                result.as_object_mut().unwrap().remove(key);
                result["output"] = json!(destination.to_string_lossy());
                println!("{result}");
            } else {
                for note in result["warnings"].as_array().into_iter().flatten() {
                    eprintln!("{}", note.as_str().unwrap());
                }
                eprintln!("Wrote {}", destination.display());
            }
            return Ok(());
        }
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
