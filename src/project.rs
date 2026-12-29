use std::fs::File;
use std::io::{Read, Write};
use std::num::NonZeroU32;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::{Error, svg::Pair};

const SVG_LIMIT: u64 = 1024 * 1024;
// Relative commands and shorthand can grow when normalized to absolute paths.
const PROJECT_LIMIT: u64 = 16 * SVG_LIMIT;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Project {
    version: u32,
    duration_ms: NonZeroU32,
    from: String,
    to: String,
}

fn read(path: &Path, limit: u64) -> Result<String, Error> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|e| Error::file(path, e))?;
    if bytes.len() as u64 > limit {
        return Err(Error::invalid(
            "FILE_TOO_LARGE",
            format!("{} exceeds the {limit}-byte limit.", path.display()),
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| Error::invalid("INVALID_UTF8", format!("{} must be UTF-8.", path.display())))
}

pub fn svg(path: &Path) -> Result<String, Error> {
    read(path, SVG_LIMIT)
}

pub fn inputs(from: &Path, to: &Path) -> Result<Pair, Error> {
    let a = read(from, SVG_LIMIT)?;
    let b = read(to, SVG_LIMIT)?;
    Pair::parse(&a, &b).map_err(|mut err| {
        let name = match err.side {
            Some("from") => from.display().to_string(),
            Some("to") => to.display().to_string(),
            _ => format!("{} -> {}", from.display(), to.display()),
        };
        err.hint = format!("{name}: {}", err.hint);
        err
    })
}

pub fn snapshot(pair: &Pair, duration_ms: NonZeroU32) -> Result<String, Error> {
    let project = Project {
        version: 1,
        duration_ms,
        from: pair.frame(0.0),
        to: pair.frame(1.0),
    };
    let mut text = serde_json::to_string_pretty(&project)
        .map_err(|e| Error::invalid("INVALID_PROJECT", e.to_string()))?;
    text.push('\n');
    if text.len() as u64 > PROJECT_LIMIT {
        return Err(Error::invalid(
            "FILE_TOO_LARGE",
            "Project exceeds 16 MiB. Use -o for direct SVG output.",
        ));
    }
    Ok(text)
}

pub fn load(path: &Path) -> Result<(Pair, NonZeroU32), Error> {
    let data = read(path, PROJECT_LIMIT)?;
    let project: Project = serde_json::from_str(&data)
        .map_err(|e| Error::invalid("INVALID_PROJECT", format!("{}: {e}", path.display())))?;
    if project.version != 1 {
        return Err(Error::invalid(
            "PROJECT_VERSION",
            format!("Expected project version 1, got {}.", project.version),
        ));
    }
    // Project files are editable. Apply exactly the same validation as for SVG inputs.
    Ok((
        Pair::parse(&project.from, &project.to)?,
        project.duration_ms,
    ))
}

pub fn write(path: &Path, contents: &str, force: bool) -> Result<(), Error> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = NamedTempFile::new_in(dir).map_err(|e| Error::file(path, e))?;
    temp.write_all(contents.as_bytes())
        .map_err(|e| Error::file(path, e))?;
    let result = if force {
        temp.persist(path)
    } else {
        temp.persist_noclobber(path)
    };
    result.map(|_| ()).map_err(|e| Error::file(path, e.error))
}
