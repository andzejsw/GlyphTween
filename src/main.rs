mod error;
mod project;
mod svg;

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::ExitCode;

use error::Error;
use lexopt::prelude::*;
use serde_json::json;

const HELP: &str = "\
GlyphTween — Animate compatible SVG icons offline

Usage:
  glyphtween check FROM.svg TO.svg [--json]
  glyphtween animate FROM.svg TO.svg [--duration MS] [-o OUT.svg | --project FILE]
  glyphtween export OUT.svg [--project FILE]
  glyphtween frame --at FRACTION -o OUT.svg [--project FILE]

Options:
  -o, --output FILE   Write an SVG directly
  --duration MS       Positive integer milliseconds (default 300)
  --project FILE      Project file (default animation.glyphtween.json)
  --at FRACTION       Sample from 0 (start) through 1 (end)
  --force             Allow replacing an existing output
  --json              Write a machine-readable check result to stdout
  -h, --help          Show this help
  -V, --version       Show the version

Without -o, animate saves a self-contained project for export and frame.";

fn usage(message: &str) -> Error {
    Error::invalid(
        "USAGE",
        format!("{message} Run glyphtween --help for usage."),
    )
}

fn run() -> Result<(), Error> {
    let mut args = lexopt::Parser::from_env();
    let command = match args.next()? {
        Some(Value(s)) => s.string()?,
        Some(Long("version") | Short('V')) => {
            println!("glyphtween {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        None | Some(Long("help") | Short('h')) => {
            println!("{HELP}");
            return Ok(());
        }
        Some(other) => return Err(other.unexpected().into()),
    };
    let command = command.as_str();
    if !matches!(command, "check" | "animate" | "export" | "frame") {
        return Err(usage("Unknown command."));
    }

    let mut files = Vec::<PathBuf>::new();
    let mut project = None;
    let mut out = None;
    let mut duration = None;
    let mut at = None;
    let mut force = false;
    let mut json_flag = false;

    while let Some(arg) = args.next()? {
        match arg {
            Value(file) => files.push(file.into()),
            Long("json") if command == "check" && !json_flag => json_flag = true,
            Long("force") if command != "check" && !force => force = true,
            Long("project") if command != "check" && project.is_none() => {
                project = Some(PathBuf::from(args.value()?));
            }
            Long("duration") if command == "animate" && duration.is_none() => {
                duration =
                    Some(args.value()?.parse::<NonZeroU32>().map_err(|_| {
                        usage("Duration must be a positive integer in milliseconds.")
                    })?);
            }
            Long("at") if command == "frame" && at.is_none() => {
                let t = args.value()?.parse::<f64>()?;
                if !(0.0..=1.0).contains(&t) {
                    return Err(usage("The frame fraction must be between 0 and 1."));
                }
                at = Some(t);
            }
            Short('o') | Long("output")
                if matches!(command, "animate" | "frame") && out.is_none() =>
            {
                out = Some(PathBuf::from(args.value()?));
            }
            Long("help") | Short('h') => {
                println!("{HELP}");
                return Ok(());
            }
            _ => return Err(arg.unexpected().into()),
        }
    }

    if command == "animate" && project.is_some() && out.is_some() {
        return Err(usage("Choose either --project or --output."));
    }
    let project = project.unwrap_or_else(|| PathBuf::from("animation.glyphtween.json"));
    let (path, data) = match (command, files.as_slice()) {
        ("check", [a, b]) => {
            let paths = project::inputs(a, b)?.path_count();
            if json_flag {
                println!("{}", json!({"version": 1, "ok": true, "paths": paths}));
            } else {
                eprintln!(
                    "Compatible · {} matching path{}",
                    paths,
                    if paths == 1 { "" } else { "s" }
                );
            }
            return Ok(());
        }
        ("animate", [a, b]) => {
            let pair = project::inputs(a, b)?;
            let duration = duration.unwrap_or(NonZeroU32::new(300).unwrap());
            match out {
                Some(file) => (file, pair.animate(duration.get())),
                None => (project, project::snapshot(&pair, duration)?),
            }
        }
        ("export", [file]) => {
            let (pair, duration) = project::load(&project)?;
            (file.clone(), pair.animate(duration.get()))
        }
        ("frame", []) => {
            let file = out.ok_or_else(|| usage("Missing --output."))?;
            let t = at.ok_or_else(|| usage("Missing --at."))?;
            (file, project::load(&project)?.0.frame(t))
        }
        _ => return Err(usage("Wrong number of input or output files.")),
    };
    project::write(&path, &data, force)?;
    eprintln!("Wrote {}", path.display());
    Ok(())
}

fn main() -> ExitCode {
    // Even argument and file failures must honor check --json.
    let mut args = std::env::args_os().skip(1);
    let machine = args.next().is_some_and(|s| s == "check")
        && args.take_while(|s| s != "--").any(|s| s == "--json");
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if machine {
                let mut report = json!(err);
                report["version"] = json!(1);
                report["ok"] = json!(false);
                println!("{report}");
            } else {
                let mut location = String::new();
                if let Some(path) = err.path {
                    location.push_str(&format!(" at path {path}"));
                }
                if let Some(command) = err.command {
                    location.push_str(&format!(", command {command}"));
                }
                eprintln!("{}{location}: {}", err.code, err.hint);
            }
            ExitCode::from(err.exit)
        }
    }
}
