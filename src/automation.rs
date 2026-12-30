//! JSON transport for single requests and ordered, bounded batches.
use crate::{Error, error_report, execute, schema};
use lexopt::prelude::*;
use serde_json::Value as Json;
use std::io::{self, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;

pub(crate) const INPUT_LIMIT: usize = 16 * 1024 * 1024;
pub(crate) const OUTPUT_LIMIT: usize = 64 * 1024 * 1024;
const MAX_ITEMS: usize = 256;

fn request(mut reader: impl Read, path: &Path) -> Result<Json, Error> {
    let mut bytes = Vec::new();
    reader
        .by_ref()
        .take(INPUT_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| Error::file(path, e))?;
    if bytes.len() > INPUT_LIMIT {
        return Err(Error::invalid(
            "FILE_TOO_LARGE",
            "Limit JSON input to 16 MiB.",
        ));
    }
    parse(&bytes)
}

// Use the same UTF-8 decoder for the CLI and MCP transports. PowerShell
// can prepend a byte order mark.
pub(crate) fn parse(bytes: &[u8]) -> Result<Json, Error> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let data = std::str::from_utf8(bytes)
        .map_err(|_| Error::invalid("INVALID_JSON", "Use UTF-8 for JSON input."))?;
    serde_json::from_str(data)
        .map_err(|e| Error::invalid("INVALID_JSON", format!("Check the JSON input. {e}")))
}

pub(crate) fn read(path: &Path) -> Result<Json, Error> {
    if path == Path::new("-") {
        request(io::stdin().lock(), Path::new("stdin"))
    } else {
        request(
            std::fs::File::open(path).map_err(|e| Error::file(path, e))?,
            path,
        )
    }
}

#[derive(Debug, PartialEq)]
enum SchemaTarget {
    Project,
    Command(String, Vec<String>),
}

fn options(
    cmd: &str,
    mut args: lexopt::Parser,
) -> Result<(PathBuf, usize, Option<SchemaTarget>), Error> {
    let mut input = None;
    let mut jobs = None;
    let mut command = None;
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Value(s) if cmd != "schema" && input.is_none() => input = Some(PathBuf::from(s)),
            // run, batch and schema always emit JSON. Accept the common CLI flag.
            Long("json") if !json => json = true,
            Long("project") if cmd == "schema" && command.is_none() => {
                command = Some(SchemaTarget::Project);
            }
            Long("command") if cmd == "schema" && command.is_none() => {
                command = Some(SchemaTarget::Command(args.value()?.string()?, Vec::new()));
            }
            Long("op") if cmd == "schema" => {
                let Some(SchemaTarget::Command(_, ops)) = &mut command else {
                    return Err(Error::invalid("USAGE", "Use --command before --op."));
                };
                ops.push(args.value()?.string()?);
            }
            Long("jobs") if cmd == "batch" && jobs.is_none() => {
                let n = args.value()?.parse::<usize>()?;
                if !(1..=16).contains(&n) {
                    return Err(Error::invalid("USAGE", "Use --jobs 1 through 16."));
                }
                jobs = Some(n);
            }
            _ => return Err(arg.unexpected().into()),
        }
    }
    Ok((
        input.unwrap_or_else(|| PathBuf::from("-")),
        jobs.unwrap_or(1),
        command,
    ))
}

fn object(value: Json) -> Result<Json, Error> {
    if !value.is_object() {
        return Err(Error::invalid(
            "INVALID_REQUEST",
            "Supply a JSON request object.",
        ));
    }
    Ok(value)
}

// Keep one copy of each serialized result, indexed by input position. Nothing
// reaches stdout until the entire batch has fit within the response budget.
struct Batch {
    ok: bool,
    bytes: Vec<u8>,
    ranges: Vec<Range<usize>>,
    limit: usize,
}

// CLI batches index rows for parallel workers. MCP can write them in order.
pub(crate) struct BoundedWriter<'a> {
    pub bytes: &'a mut Vec<u8>,
    pub limit: usize,
}

impl Write for BoundedWriter<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > self.limit - self.bytes.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        // Avoid doubling a nearly full buffer beyond the batch budget.
        if self.bytes.len() + data.len() > self.bytes.capacity() {
            if self.bytes.capacity() > self.limit / 2 {
                self.bytes.try_reserve_exact(self.limit - self.bytes.len())
            } else {
                self.bytes.try_reserve(data.len())
            }
            .map_err(|_| io::ErrorKind::OutOfMemory)?;
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Batch {
    fn add(&mut self, index: usize, item: Result<Json, Error>) -> Result<(), Error> {
        let response = item.unwrap_or_else(|e| {
            self.ok = false;
            error_report(&e)
        });
        let start = self.bytes.len();
        let writer = BoundedWriter {
            bytes: &mut self.bytes,
            limit: self.limit,
        };
        serde_json::to_writer(writer, &response).map_err(|_| {
            Error::invalid(
                "BATCH_TOO_LARGE",
                "Split the batch into smaller runs. The combined response exceeds 64 MiB.",
            )
        })?;
        self.ranges[index] = start..self.bytes.len();
        Ok(())
    }

    fn emit(&self, out: &mut impl Write) -> io::Result<()> {
        write!(out, "{{\"version\":1,\"ok\":{},\"results\":[", self.ok)?;
        for (i, range) in self.ranges.iter().enumerate() {
            if i > 0 {
                out.write_all(b",")?;
            }
            out.write_all(&self.bytes[range.clone()])?;
        }
        out.write_all(b"]}\n")
    }
}

fn batch(
    input: Json,
    jobs: usize,
    execute: impl Fn(Json) -> Result<Json, Error> + Sync,
) -> Result<Batch, Error> {
    let bad_batch = || {
        Error::invalid(
            "INVALID_BATCH",
            "Supply an array of 1 to 256 JSON request objects.",
        )
    };
    let Json::Array(items) = input else {
        return Err(bad_batch());
    };
    let count = items.len();
    if !(1..=MAX_ITEMS).contains(&count) {
        return Err(bad_batch());
    }

    let queue = Mutex::new(items.into_iter().enumerate());
    let results = Mutex::new(Batch {
        ok: true,
        bytes: Vec::new(),
        ranges: vec![0..0; count],
        // Reserve the JSON envelope, separators and trailing newline.
        limit: OUTPUT_LIMIT - 64 - count,
    });
    let worker = || loop {
        let next = queue.lock().unwrap().next();
        let Some((index, item)) = next else {
            return Ok::<(), Error>(());
        };
        let result = object(item).and_then(&execute);
        results.lock().unwrap().add(index, result)?;
    };
    thread::scope(|scope| {
        // The caller handles one job slot, including the default serial case.
        let mut handles = Vec::new();
        for _ in 1..jobs.min(count) {
            handles.push(
                thread::Builder::new()
                    .spawn_scoped(scope, worker)
                    .map_err(|e| {
                        Error::invalid("WORKER_ERROR", format!("Could not start worker. {e}"))
                    })?,
            );
        }
        worker()?;
        for handle in handles {
            handle.join().unwrap()?;
        }
        Ok::<(), Error>(())
    })?;
    Ok(results.into_inner().unwrap())
}

pub(super) fn probe(cmd: &str, mut args: lexopt::Parser) -> Result<(), Error> {
    let mut req = serde_json::json!({"command":cmd});
    let mut file = None;
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Value(path) if cmd != "capabilities" && file.is_none() => {
                file = Some(PathBuf::from(path))
            }
            Long("json") if !json => json = true,
            Long(key @ ("track" | "channel" | "format"))
                if req.get(key).is_none()
                    && matches!(
                        (cmd, key),
                        ("describe", "track" | "channel")
                            | ("preflight", "format")
                            | ("measure", "track")
                    ) =>
            {
                let name = key.to_owned();
                req[&name] = args.value()?.string()?.into()
            }
            Long("strict-fidelity")
                if cmd == "preflight" && req.get("strict_fidelity").is_none() =>
            {
                req["strict_fidelity"] = true.into()
            }
            Long("fidelity") if cmd == "preflight" && req.get("fidelity").is_none() => {
                req["fidelity"] = true.into();
            }
            Long("nearest") if cmd == "measure" && req.get("nearest").is_none() => {
                let arg = args.value()?.string()?;
                let bad = || crate::usage("Provide --nearest X,Y with two finite coordinates.");
                let (x, y) = arg.split_once(',').ok_or_else(bad)?;
                let coord = |v: &str| {
                    v.trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .ok_or_else(bad)
                };
                req["nearest"] = serde_json::json!([coord(x)?, coord(y)?]);
            }
            Long(key)
                if req.get(key).is_none()
                    && matches!(
                        (cmd, key),
                        ("preflight", "at" | "size" | "fps" | "frames" | "columns")
                            | ("measure", "path" | "subpath" | "distance" | "at")
                    ) =>
            {
                let name = key.to_owned();
                let num = args.value()?.string()?;
                req[&name] = serde_json::from_str::<serde_json::Number>(&num)
                    .map_err(|_| crate::usage("Expected a numeric option."))?
                    .into();
            }
            _ => return Err(arg.unexpected().into()),
        }
    }
    if cmd == "measure" && req.get("track").is_none() {
        req["svg"] =
            crate::project::svg(&file.ok_or_else(|| crate::usage("Provide an SVG file."))?)?.into();
    } else if cmd != "capabilities" {
        req["project"] = read(
            &file.ok_or_else(|| crate::usage("Provide a native project file or - for stdin."))?,
        )?;
    }
    writeln!(io::stdout().lock(), "{}", execute(req)?)
        .map_err(|e| Error::file(Path::new("stdout"), e))
}

pub fn run(cmd: &str, args: lexopt::Parser) -> Result<(), Error> {
    let (path, jobs, command) = options(cmd, args)?;
    let io_error = |e| Error::file(Path::new("stdout"), e);
    if cmd == "batch" {
        let results = batch(read(&path)?, jobs, execute)?;
        results.emit(&mut io::stdout().lock()).map_err(io_error)?;
        if !results.ok {
            return Err(Error::unsupported(
                "BATCH_FAILURE",
                "One or more requests failed. Inspect the results array.",
            ));
        }
    } else {
        let response = if cmd == "schema" {
            match command {
                Some(SchemaTarget::Project) => crate::project_schema(),
                Some(SchemaTarget::Command(name, ops)) => crate::operation_schema(
                    &name,
                    &ops.iter().map(String::as_str).collect::<Vec<_>>(),
                )?,
                None => schema(),
            }
        } else {
            execute(object(read(&path)?)?)?
        };
        writeln!(io::stdout().lock(), "{response}").map_err(io_error)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stdin_defaults_and_worker_limits_are_explicit() {
        let parse = |cmd, args: &[&str]| options(cmd, lexopt::Parser::from_args(args));
        assert_eq!(parse("run", &[]).unwrap(), (PathBuf::from("-"), 1, None));
        assert_eq!(parse("batch", &["--jobs", "16", "-"]).unwrap().1, 16);
        for n in ["0", "17", "-1", "1.1"] {
            assert!(parse("batch", &["--jobs", n]).is_err());
        }
        for cmd in ["run", "batch", "schema"] {
            assert!(parse(cmd, &["--json"]).is_ok());
            assert!(parse(cmd, &["--json", "--json"]).is_err());
        }
        assert!(parse("schema", &["request.json"]).is_err());
        assert!(parse("run", &["--jobs", "2"]).is_err());
    }

    #[test]
    fn input_is_bounded_and_accepts_a_utf8_bom() {
        let path = Path::new("stdin");
        let bom = b"\xef\xbb\xbf{}\n";
        assert_eq!(request(bom.as_slice(), path).unwrap(), json!({}));
        assert_eq!(
            request(b"{}{}".as_slice(), path).unwrap_err().code,
            "INVALID_JSON"
        );
        assert_eq!(
            request(io::repeat(b' '), path).unwrap_err().code,
            "FILE_TOO_LARGE"
        );
    }

    #[test]
    fn mixed_batches_are_ordered_and_deterministic_at_maximum_size() {
        let mut items: Vec<_> = (0..MAX_ITEMS).map(|id| json!({"id":id})).collect();
        items[2] = Json::Null;
        let run = |jobs| {
            let result = batch(Json::Array(items.clone()), jobs, |item| {
                if item["id"] == 1 {
                    return Err(Error::invalid("BAD_ITEM", "Invalid test input."));
                }
                Ok(json!({"ok":true,"version":1,"id":item["id"],"svg":"<svg>\n</svg>"}))
            })
            .unwrap();
            let mut line = Vec::new();
            result.emit(&mut line).unwrap();
            line
        };
        let parallel = run(4);
        assert_eq!(parallel, run(1));
        assert_eq!(parallel.iter().filter(|&&b| b == b'\n').count(), 1);
        let json: Json = serde_json::from_slice(&parallel).unwrap();
        assert_eq!(json["ok"], false);
        assert_eq!(json["results"][1]["code"], "BAD_ITEM");
        assert_eq!(json["results"][2]["code"], "INVALID_REQUEST");
        assert_eq!(json["results"][255]["id"], 255);
    }

    #[test]
    fn bounds_apply_to_both_batch_shape_and_serialized_bytes() {
        for input in [
            json!({}),
            json!([]),
            Json::Array(vec![json!({}); MAX_ITEMS + 1]),
        ] {
            assert!(batch(input, 1, Ok).is_err());
        }
        let mut result = Batch {
            ok: true,
            bytes: Vec::new(),
            ranges: vec![0..0; 2],
            limit: 8,
        };
        result.add(1, Ok(json!("abcd"))).unwrap();
        assert_eq!(
            result.add(0, Ok(json!("x"))).unwrap_err().code,
            "BATCH_TOO_LARGE"
        );
        assert!(result.bytes.len() <= 8);
    }
}
