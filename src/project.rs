use std::fs::File;
use std::io::{Read, Write};
use std::num::NonZeroU32;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::{
    Error,
    svg::{
        Pair,
        timeline::{Spec, Timeline},
    },
};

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
    if bytes.starts_with(b"\xef\xbb\xbf") {
        bytes.drain(..3);
    }
    String::from_utf8(bytes)
        .map_err(|_| Error::invalid("INVALID_UTF8", format!("{} must be UTF-8.", path.display())))
}

pub fn svg(path: &Path) -> Result<String, Error> {
    read(path, SVG_LIMIT)
}

pub fn asset(path: &Path) -> Result<String, Error> {
    read(path, PROJECT_LIMIT)
}

pub fn frames(files: &[std::path::PathBuf]) -> Result<Vec<String>, Error> {
    let mut remaining = PROJECT_LIMIT;
    files
        .iter()
        .map(|file| {
            let frame = read(file, SVG_LIMIT.min(remaining))?;
            remaining -= frame.len() as u64;
            Ok(frame)
        })
        .collect()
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
    encode(&project)
}

pub fn encode(project: &impl Serialize) -> Result<String, Error> {
    // Whitespace counts against the same 16 MiB limit as the artwork.
    let mut text = serde_json::to_string(project)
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

pub enum Animation {
    Simple(Pair, NonZeroU32),
    Multi(Timeline),
}

impl Animation {
    pub(crate) fn require_fidelity(&self, strict: bool, format: &str) -> Result<(), Error> {
        match self {
            Self::Simple(..) => Ok(()),
            Self::Multi(t) => t.require_fidelity(strict, format),
        }
    }
    pub(crate) fn timing(&self) -> (u32, u32, bool) {
        match self {
            Self::Simple(_, duration) => (duration.get(), 0, false),
            Self::Multi(timeline) => timeline.timing(),
        }
    }

    pub fn android(&self, at: Option<f64>) -> Result<String, Error> {
        let xml = match self {
            Self::Multi(timeline) => timeline.for_android(at),
            Self::Simple(..) => match at {
                Some(time) => self.frame(time),
                None => self.animate(),
            },
        };
        crate::android::export(&xml, at.is_none())
    }

    pub fn frame(&self, t: f64) -> String {
        match self {
            Self::Simple(pair, _) => pair.frame(t),
            Self::Multi(m) => m.frame(t),
        }
    }
    pub fn animate(&self) -> String {
        match self {
            Self::Simple(pair, duration) => pair.animate(duration.get()),
            Self::Multi(m) => m.animate(),
        }
    }
    pub fn migrate(&self) -> Result<String, Error> {
        match self {
            Self::Simple(pair, duration) => encode(&Spec::sequence(
                vec![pair.frame(0.), pair.frame(1.)],
                duration.get(),
                0,
                false,
                false,
                None,
            )),
            _ => Err(Error::invalid(
                "PROJECT_VERSION",
                "Migration requires a version 1 input.",
            )),
        }
    }
}

pub fn load(path: &Path) -> Result<Animation, Error> {
    let data = read(path, PROJECT_LIMIT)?;
    decode(&data)
}

// Always validate both ends of a recipe, even for a summary-only request.
pub fn edit(project: &mut serde_json::Value, ops: &serde_json::Value) -> Result<usize, Error> {
    let validate = |v: &serde_json::Value| -> Result<(), Error> {
        // Check the persisted byte limit even on summary-only requests and
        // reuse the same decoder as the file, frame and export commands.
        let spec: Spec = serde_json::from_str(&encode(v)?)
            .map_err(|e| Error::invalid("INVALID_PROJECT", e.to_string()))?;
        spec.compile()?;
        Ok(())
    };
    validate(project)?;
    let count = crate::timeline_edit::apply(project, ops)?;
    validate(project).map_err(|e| e.at_command(count))?;
    Ok(count)
}

pub fn decode(data: &str) -> Result<Animation, Error> {
    #[derive(Deserialize)]
    struct Header {
        version: u32,
    }
    let invalid = |e: serde_json::Error| Error::invalid("INVALID_PROJECT", e.to_string());
    if serde_json::from_str::<Header>(data)
        .map_err(invalid)?
        .version
        == 2
    {
        let tracks: Spec = serde_json::from_str(data).map_err(invalid)?;
        return tracks.compile().map(Animation::Multi);
    }
    let project: Project = serde_json::from_str(data).map_err(invalid)?;
    if project.version != 1 {
        return Err(Error::invalid(
            "PROJECT_VERSION",
            format!("Expected project version 1, got {}.", project.version),
        ));
    }
    // Project files are editable. Apply exactly the same validation as for SVG inputs.
    Ok(Animation::Simple(
        Pair::parse(&project.from, &project.to)?,
        project.duration_ms,
    ))
}

pub fn write(path: &Path, contents: &str, force: bool) -> Result<(), Error> {
    write_bytes(path, contents.as_bytes(), force)
}

pub fn write_bytes(path: &Path, contents: &[u8], force: bool) -> Result<(), Error> {
    persist(stage(path, contents)?, path, force)
}

pub fn stage(path: &Path, contents: &[u8]) -> Result<NamedTempFile, Error> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = NamedTempFile::new_in(dir).map_err(|e| Error::file(path, e))?;
    temp.write_all(contents).map_err(|e| Error::file(path, e))?;
    Ok(temp)
}

pub fn persist(temp: NamedTempFile, path: &Path, force: bool) -> Result<(), Error> {
    let result = if force {
        temp.persist(path)
    } else {
        temp.persist_noclobber(path)
    };
    result.map(|_| ()).map_err(|e| Error::file(path, e.error))
}
