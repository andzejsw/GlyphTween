use crate::{Error, automation, edits, exports, project, quality, svg};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::ExitCode;

use lexopt::prelude::*;
use serde_json::json;

pub(crate) const HELP: &str = "\
GlyphTween — Prepare, animate and validate SVG icons offline

Usage:
  glyphtween run [REQUEST.json|-] [--json]
  glyphtween batch [REQUESTS.json|-] [--jobs N] [--json]  Group independent files. See spec batch.
  glyphtween schema [--command NAME [--op OP]... | --project] [--json]
  glyphtween spec [COMMAND [OP ...] | short | session | assets | batch | windows | all]
  glyphtween capabilities [--json]
  glyphtween describe PROJECT.json [--track ID [--channel NAME]] [--json]
  glyphtween preflight PROJECT.json [--format FORMAT] [--fidelity] [--json]
  glyphtween mcp [--compact|--icons]   Optional stdio server (--features mcp)
  glyphtween inspect INPUT.svg [--json]
  glyphtween points INPUT.svg [--path N] [--subpath N] [--json]
  glyphtween points PROJECT.json --track ID --index N [--path N] [--subpath N]
  glyphtween measure INPUT.svg [--path N] [--subpath N] [--distance LENGTH] [--nearest X,Y] [--json]
  glyphtween measure PROJECT.json --track ID [--at FRACTION] [--path N] [--subpath N] [--distance LENGTH] [--nearest X,Y]
  glyphtween edit INPUT.svg --ops FILE.json|- (-o OUT.svg | --dry-run) [--json]
  glyphtween boolean INPUT.svg --operation union|subtract|intersect|exclude -o OUT.svg [--json]
  glyphtween outline INPUT.svg -o OUT.svg [--json]
  glyphtween timeline PROJECT.json --ops FILE.json|- (-o OUT.json | --dry-run | --suggest) [--changes] [--json]
  glyphtween score PROJECT.json|ICON.svg [--reference IMAGE.png [--at FRACTION]]
                   [--frames N] [--size PX] [--allow-empty-ends] [--summary] [--key-aware]
                   [--retries 1..4 [-o BETTER.json [--force]]] [--json]
  glyphtween normalize INPUT.svg -o OUT.svg [--view-box 'X Y W H'] [--cubic]
  glyphtween check FROM.svg TO.svg [--json]
  glyphtween animate FROM.svg TO.svg [MORE.svg ...] [--auto] [--duration MS] [-o OUT [--format FORMAT] | --project FILE]
  glyphtween morph FROM.svg TO.svg -o OUT [--format FORMAT] [--auto] [--duration MS] [--validate | --strict] [--json]
  glyphtween migrate INPUT.json -o PROJECT.json
  glyphtween import ICON.xml|ICON.svg -o PROJECT.json [--json]
  glyphtween fix FROM.svg TO.svg --output-dir DIR [--map 2,1] [--align FILE]
  glyphtween reverse INPUT.svg --path N [--subpath N] -o OUT.svg
  glyphtween shift INPUT.svg --path N [--subpath N] --points N -o OUT.svg
  glyphtween export OUT [--project FILE] [--format FORMAT] [--frames N | --fps N] [--json]
  glyphtween frame --at FRACTION -o OUT.svg [--project FILE]
  glyphtween validate INPUT [--frames N] [--json] [--strict] [--allow-empty-ends] [--key-aware]
  glyphtween preview INPUT -o sheet.png [--frames N] [--size PX] [--columns N]

Options:
  -o, --output FILE   Write the command's output to a file
  --delay MS          Delay before the first interval
  --easing CURVE      linear, ease, ease-in, ease-out, ease-in-out, cubic-bezier(...),
                      bounce, anticipate, overshoot, anticipate-overshoot, accelerate,
                      decelerate, accelerate-decelerate, fast-out-slow-in, fast-out-linear-in,
                      linear-out-slow-in or an easing path
  --loop              Repeat the animation
  --reverse           Play keyframes and easing curves backwards
  --format FORMAT     svg (default), sheet, svg-frames, png-frames, vector, avd, web or zip
  --fps N             1–120 fps for sheets, frames and ZIPs (web and zip default to 30 and 60)
  --frames N          2–120 samples including endpoints (13 for score and morph, otherwise 12)
  --columns N         Columns in a preview or sprite sheet (default 4)
  --size PX           Square PNG dimensions per frame (default 128)
  --duration MS       Positive integer milliseconds (default 300)
  --project FILE      Project file (default animation.glyphtween.json)
  --at FRACTION       Sample from 0 (start) through 1 (end)
  --force             Allow replacing an existing output
  --json              Machine-readable result for supported commands
  --ops FILE          Ordered JSON edits from a file, stdin (-), or an inline array
  --strict-fidelity   Reject generated fades or timing approximations in animate, morph, export and preflight
  --dry-run           Validate edit or timeline operations without writing, return JSON
  --suggest           Preview a verified timeline recipe with missing repair options
  --changes           Include compact timeline changes in JSON
  --view-box X Y W H  Fit the icon into a quoted viewBox, keeping its aspect ratio
  --cubic             Convert line and quadratic segments to cubic curves
  Embedded CSS        import and normalize support local SVG styles and class selectors
  --auto              Align geometry across 2–256 input icons
  --align FILE        Pair subpaths or pin anchors via a JSON array, file or -
                      for two inputs with fix, morph or animate --auto
  --states FILE       Maps and pins per input for animate --auto with 3+ icons
  --map ORDER         Target path order (1-based, with fix, morph or animate --auto)
  --validate          Check the motion before writing it with morph (13 samples)
  --strict            Fail on validation findings, preserving existing morph output
  -h, --help          Show this help
  -V, --version       Show the version

For morph and animate -o, .xml selects avd, .zip selects zip, otherwise svg. --format overrides.
Without -o, animate saves a self-contained project for export and frame.";

pub(crate) fn usage(message: &str) -> Error {
    Error::invalid(
        "USAGE",
        format!("{message} Run glyphtween --help for usage."),
    )
}

fn prepare(command: &str, mut args: lexopt::Parser) -> Result<(), Error> {
    let inspect = command == "inspect";
    let mut operation = None;
    let mut input = None;
    let mut out = None;
    let mut json = false;
    let mut force = false;
    let mut cubic = false;
    let mut target = None;
    while let Some(arg) = args.next()? {
        match arg {
            Value(s) if input.is_none() => input = Some(PathBuf::from(s)),
            Long("json") if command != "normalize" && !json => json = true,
            Long("operation") if command == "boolean" && operation.is_none() => {
                operation = Some(args.value()?.string()?);
            }
            Long("cubic") if command == "normalize" && !cubic => cubic = true,
            Long("view-box") if command == "normalize" && target.is_none() => {
                target = Some(svg::view_box(&args.value()?.string()?)?)
            }
            Long("force") if !inspect && !force => force = true,
            Short('o') | Long("output") if !inspect && out.is_none() => {
                out = Some(PathBuf::from(args.value()?))
            }
            Short('h') | Long("help") => {
                println!("{HELP}");
                return Ok(());
            }
            _ => return Err(arg.unexpected().into()),
        }
    }
    let file = input.ok_or_else(|| usage("Missing SVG input."))?;
    let source = project::svg(&file)?;
    if inspect {
        let report = svg::Icon::normalize(&source, None, false)?.inspect();
        if json {
            println!("{report}");
        } else {
            println!(
                "{} paths, {} subpaths, {} commands, viewBox {}",
                report["paths"], report["subpaths"], report["commands"], report["viewBox"]
            );
        }
    } else {
        let output = out.ok_or_else(|| usage("Missing --output."))?;
        let data = match command {
            "boolean" => svg::path_ops::boolean(
                &source,
                operation
                    .as_deref()
                    .ok_or_else(|| usage("Provide --operation."))?,
            )?,
            "outline" => svg::path_ops::outline(&source)?,
            _ => svg::Icon::normalize(&source, target, cubic)?.render(),
        };
        project::write(&output, &data, force)?;
        if json {
            println!(
                "{}",
                json!({"ok":true,"version":1,"output":output.to_string_lossy()})
            );
        } else {
            eprintln!("Wrote {}", output.display());
        }
    }
    Ok(())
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
    if command == "spec" {
        let mut topics = Vec::new();
        while let Some(arg) = args.next()? {
            match arg {
                Value(s) => topics.push(s.string()?),
                other => return Err(other.unexpected().into()),
            }
        }
        println!("{}", crate::spec(&topics.join(" "))?.trim_end());
        return Ok(());
    }
    if command == "score" {
        return crate::review::run(args);
    }
    if command == "morph" {
        return crate::morph::run(args);
    }
    if command == "import" {
        return crate::import::run(args);
    }
    if matches!(
        command,
        "capabilities" | "describe" | "preflight" | "measure"
    ) {
        return automation::probe(command, args);
    }
    if matches!(command, "run" | "schema" | "batch") {
        return automation::run(command, args);
    }
    if command == "mcp" {
        #[cfg(feature = "mcp")]
        return match args.next()? {
            None => crate::mcp::serve(crate::mcp::Mode::Full),
            Some(Long(mode @ ("compact" | "icons"))) => {
                let icons = mode == "icons";
                if args.next()?.is_some() {
                    return Err(usage("Choose one MCP mode."));
                }
                crate::mcp::serve(if icons {
                    crate::mcp::Mode::Icons
                } else {
                    crate::mcp::Mode::Compact
                })
            }
            _ => Err(usage("Use mcp, mcp --compact or mcp --icons.")),
        };
        #[cfg(not(feature = "mcp"))]
        return Err(usage(
            "Build with --features mcp to enable the stdio server.",
        ));
    }
    if command == "export" {
        return exports::run(args);
    }
    if matches!(command, "validate" | "preview") {
        return quality::run(command, args);
    }
    if matches!(command, "inspect" | "normalize" | "boolean" | "outline") {
        return prepare(command, args);
    }
    if matches!(
        command,
        "fix" | "reverse" | "shift" | "points" | "edit" | "timeline"
    ) {
        return edits::run(command, args);
    }
    if !matches!(command, "check" | "animate" | "frame" | "migrate") {
        return Err(usage("Unknown command."));
    }

    let mut files = Vec::<PathBuf>::new();
    let mut project = None;
    let mut out = None;
    let mut duration = None;
    let mut at = None;
    let mut force = false;
    let mut json_flag = false;
    let mut auto = false;
    let mut strict_fidelity = false;
    let mut repeat = false;
    let mut reverse = false;
    let mut easing = None;
    let mut delay = None;
    let mut map = None;
    let mut align = None;
    let mut states = None;
    let mut format = None;

    while let Some(arg) = args.next()? {
        match arg {
            Value(file) => files.push(file.into()),
            Long("format") if command == "animate" && format.is_none() => {
                format = Some(exports::Format::parse(&args.value()?.string()?)?)
            }
            Long("loop") if command == "animate" && !repeat => repeat = true,
            Long("reverse") if command == "animate" && !reverse => reverse = true,
            Long("delay") if command == "animate" && delay.is_none() => {
                delay = Some(args.value()?.parse::<u32>()?)
            }
            Long("easing") if command == "animate" && easing.is_none() => {
                easing = Some(args.value()?.string()?)
            }
            Long("strict-fidelity") if command == "animate" && !strict_fidelity => {
                strict_fidelity = true
            }
            Long("auto") if command == "animate" && !auto => auto = true,
            Long("align") if command == "animate" && align.is_none() => {
                align = Some(PathBuf::from(args.value()?))
            }
            Long("states") if command == "animate" && states.is_none() => {
                states = Some(PathBuf::from(args.value()?))
            }
            Long("map") if command == "animate" && map.is_none() => {
                map = Some(edits::mapping(args.value()?.string()?)?)
            }
            Long("json") if command == "check" && !json_flag => json_flag = true,
            Long("force") if command != "check" && !force => force = true,
            Long("project") if !matches!(command, "check" | "migrate") && project.is_none() => {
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
                if matches!(command, "animate" | "frame" | "migrate") && out.is_none() =>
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

    if format.is_some() && out.is_none() {
        return Err(usage("Use --format with --output."));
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
        ("animate", [_, _, ..]) => {
            if files.len() > 256 {
                return Err(usage("Use at most 256 keyframes."));
            }
            if (map.is_some() || align.is_some()) && (!auto || files.len() != 2) {
                return Err(usage("--map and --align require --auto with two inputs."));
            }
            if states.is_some() && (!auto || files.len() < 3) {
                return Err(usage("--states requires --auto with three or more inputs."));
            }
            let duration = duration.unwrap_or(NonZeroU32::new(300).unwrap());
            use svg::morph::Motion;
            let motion = match files.as_slice() {
                [a, b] if auto => {
                    let prepared = svg::morph::prepare(
                        &project::svg(a)?,
                        &project::svg(b)?,
                        map.as_deref(),
                        &edits::guidance(align)?,
                    )?;
                    let prepared = prepared.require_fidelity(strict_fidelity)?;
                    for message in prepared.warnings {
                        eprintln!("{message}");
                    }
                    Some(prepared.motion)
                }
                [a, b] => Some(Motion::Pair(project::inputs(a, b)?)),
                _ if auto => {
                    let rules = states.as_deref().map(edits::array).transpose()?;
                    let constraints = svg::States::parse(rules.as_ref(), files.len())?;
                    let prepared = svg::morph::many(project::frames(&files)?, constraints)?;
                    let prepared = prepared.require_fidelity(strict_fidelity)?;
                    for message in prepared.warnings {
                        eprintln!("{message}");
                    }
                    Some(prepared.motion)
                }
                _ => None,
            };
            let write_direct = |file: PathBuf, animation| {
                exports::direct(&file, &animation, format, force, strict_fidelity, None)?;
                eprintln!("Wrote {}", file.display());
                Ok(())
            };
            if !repeat
                && !reverse
                && easing.is_none()
                && delay.is_none()
                && let Some(Motion::Pair(pair)) = motion
            {
                match out {
                    Some(file) => {
                        return write_direct(file, project::Animation::Simple(pair, duration));
                    }
                    None => (project, project::snapshot(&pair, duration)?),
                }
            } else {
                let spec = match motion {
                    Some(m) => {
                        m.sequence(duration.get(), delay.unwrap_or(0), repeat, reverse, easing)
                    }
                    None => svg::timeline::Spec::sequence(
                        project::frames(&files)?,
                        duration.get(),
                        delay.unwrap_or(0),
                        repeat,
                        reverse,
                        easing,
                    ),
                };
                let motion = spec.compile()?;
                if let Some(file) = out {
                    return write_direct(file, project::Animation::Multi(motion));
                }
                motion.require_fidelity(strict_fidelity, "svg")?;
                (project, project::encode(&spec)?)
            }
        }
        ("migrate", [file]) => (
            out.ok_or_else(|| usage("Missing --output."))?,
            project::load(file)?.migrate()?,
        ),
        ("frame", []) => {
            let file = out.ok_or_else(|| usage("Missing --output."))?;
            let t = at.ok_or_else(|| usage("Missing --at."))?;
            (file, project::load(&project)?.frame(t))
        }
        _ => return Err(usage("Wrong number of input or output files.")),
    };
    project::write(&path, &data, force)?;
    eprintln!("Wrote {}", path.display());
    Ok(())
}

pub fn run_cli() -> ExitCode {
    // Even argument and file failures must honor check --json.
    let mut args = std::env::args_os().skip(1);
    let cmd = args.next().unwrap_or_default();
    let machine = cmd == "run"
        || cmd == "score"
        || cmd == "batch"
        || cmd == "schema"
        || cmd == "capabilities"
        || cmd == "describe"
        || cmd == "preflight"
        || cmd == "points"
        || cmd == "measure"
        || ((cmd == "check"
            || cmd == "boolean"
            || cmd == "outline"
            || cmd == "export"
            || cmd == "edit"
            || cmd == "timeline"
            || cmd == "inspect"
            || cmd == "validate"
            || cmd == "import"
            || cmd == "morph")
            && args.take_while(|s| s != "--").any(|s| {
                s == "--json"
                    || ((cmd == "edit" || cmd == "timeline") && s == "--dry-run")
                    || (cmd == "timeline" && (s == "--changes" || s == "--suggest"))
            }));
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if matches!(err.code, "QUALITY_WARNINGS" | "BATCH_FAILURE") {
                // Validation already emitted its complete structured report.
                return ExitCode::from(err.exit);
            }
            if machine {
                println!("{}", crate::error_report(&err));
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
