//! File-free request interface shared by the library, JSON CLI and MCP.
use crate::{
    Error, project,
    quality::{self, Source},
    sprites,
    svg::{self, Icon, Pair, timeline::Spec},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::num::NonZeroU32;

mod discovery;
mod pipeline;
mod spec;
mod targets;
pub use discovery::project_schema;
pub use spec::spec;
pub(crate) use svg::morph::Cached;

// List accepted argument names without duplicating per-command constraints.
// execute still validates the full command before doing any work.
#[cfg(feature = "mcp")]
pub(crate) fn compact_schema() -> Value {
    let mut schema = fragment(
        r#"{"type":"object","additionalProperties":false,
       "anyOf":[{"required":["command"]},{"required":["pair"]},{"required":["avd"]},{"required":["jobs"]}],
       "properties":{"fields":{"type":"array","items":{"type":"string"}},"project_id":{"type":"string"},
       "revision":{"type":"integer"},"remember":{"type":"boolean"},"image":{"type":"boolean"},"summary":{"type":"boolean"}}}"#,
    );
    let properties = &mut schema["properties"];
    properties["jobs"] =
        json!({"type":"array","minItems":1,"maxItems":3,"items":{"type":"object"}});
    for key in ["pair", "avd", "ref"] {
        properties[key] = json!({"type":"array","items":{},"minItems":2,
                                  "maxItems":if key=="ref" {2} else {4}});
    }
    let mut names = vec!["get_project", "drop_project", "store_asset", "drop_asset"];
    for key in ["asset_id", "from_id", "to_id"] {
        properties[key] = json!({"type":"string"});
    }
    for &Command(name, required, optional) in COMMANDS {
        names.push(name);
        for key in required
            .split_whitespace()
            .chain(optional.split_whitespace())
        {
            if properties.get(key).is_some() {
                continue;
            }
            let ty = match key {
                "ops" | "align" | "states" => "array",
                _ => match shape(key)["type"].as_str() {
                    Some("array") => "array",
                    Some("integer") => "integer",
                    Some("number") => "number",
                    Some("object") => "object",
                    Some("boolean") => "boolean",
                    _ => "string",
                },
            };
            properties[key]["type"] = ty.into();
            if ty == "array" {
                properties[key]["items"] = json!({});
            }
        }
    }
    properties["command"] = json!({"type":"string","enum":names});
    schema
}

// Short responses are an explicit alternative to a custom fields list.
fn summary(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "capabilities" => &["commands", "formats", "mcp"],
        "morph" => &["valid", "warnings", "repairs"],
        "animate" | "import" => &["warnings"],
        "export" => &["format", "formats"],
        "validate" => &["valid", "frames", "warnings", "total_findings"],
        "timeline" => &["edits", "tracks", "changes", "ops", "adjusted"],
        "pipeline" => &["validation", "preflight", "changes"],
        "score" => &[
            "valid",
            "score",
            "total_findings",
            "repaired",
            "attempts",
            "selected",
        ],
        _ => return None,
    })
}
pub(crate) fn expand_summary(request: &mut Value) -> Result<(), Error> {
    let Some(value) = request.as_object_mut().and_then(|o| o.remove("summary")) else {
        return Ok(());
    };
    let fields = summary(request["command"].as_str().unwrap_or_default())
        .ok_or_else(|| issue("Omit summary for this command."))?;
    if !value.is_boolean() || request.get("fields").is_some() {
        return Err(issue("Use a boolean summary or fields, never both."));
    }
    if value == true {
        request["fields"] = json!(fields);
    }
    Ok(())
}

struct Command(&'static str, &'static str, &'static str);
const COMMANDS: &[Command] = &[
    Command("capabilities", "", ""),
    Command("spec", "", "topic schema"),
    Command(
        "pipeline",
        "project",
        "ops format at frames size key_aware allow_empty_ends strict_fidelity export_frames export_size fps columns",
    ),
    Command("project-schema", "", ""),
    Command("describe", "project", "track channel"),
    Command(
        "preflight",
        "project",
        "format at frames fps size columns fidelity strict_fidelity",
    ),
    Command("inspect", "svg", ""),
    Command("points", "", "svg project track index path subpath"),
    Command(
        "measure",
        "",
        "svg project track at path subpath distance nearest",
    ),
    Command("edit", "svg ops", "dry_run"),
    Command("timeline", "project ops", "dry_run suggest"),
    Command("normalize", "svg", "viewBox cubic"),
    Command("boolean", "svg operation", ""),
    Command("outline", "svg", ""),
    Command("check", "from to", ""),
    Command("fix", "from to", "map align"),
    Command(
        "morph",
        "from to",
        "duration_ms easing map align frames size strict_fidelity format formats",
    ),
    Command("reverse", "svg path", "subpath"),
    Command("shift", "svg path points", "subpath"),
    Command(
        "animate",
        "",
        "from to keyframes duration_ms delay_ms loop reverse easing auto map align states strict_fidelity format formats",
    ),
    Command("frame", "at", "project svg"),
    Command(
        "validate",
        "",
        "project svg frames size allow_empty_ends key_aware",
    ),
    Command(
        "score",
        "",
        "project svg frames size allow_empty_ends retries reference_png at key_aware",
    ),
    Command("preview", "", "project svg frames size columns"),
    Command(
        "export",
        "project",
        "format formats at frames fps size columns strict_fidelity",
    ),
    Command("migrate", "project", ""),
    Command("import", "source", ""),
];

const FORMATS: &[&str] = &[
    "svg",
    "png-frames",
    "svg-frames",
    "sheet",
    "vector",
    "avd",
    "web",
    "zip",
];
// These options need an explicit single format, in discovery and execution.
const EXPORT_OPTIONS: &[(&str, &[&str])] = &[
    ("at", &["vector"]),
    ("size", &["png-frames"]),
    ("columns", &["sheet"]),
    ("frames", &["sheet", "svg-frames", "png-frames"]),
    ("fps", &["sheet", "svg-frames", "png-frames", "web", "zip"]),
];

fn issue(msg: impl Into<String>) -> Error {
    Error::invalid("INVALID_REQUEST", msg)
}

// Keep discovery and validation aligned. Commands with a single payload
// have nothing to trim. The envelope is always present.
fn selectable(name: &str) -> &'static [&'static str] {
    match name {
        "capabilities" => &[
            "package_version",
            "project_versions",
            "commands",
            "formats",
            "properties",
            "timeline_ops",
            "edit_ops",
            "mcp",
            "limits",
        ],
        "describe" => &[
            "project_version",
            "generated_fades",
            "opacity",
            "duration_ms",
            "delay_ms",
            "loop",
            "tracks",
        ],
        "inspect" => &["viewBox", "paths", "subpaths", "commands"],
        "measure" => &[
            "path", "subpath", "closed", "segments", "length", "bounds", "winding", "point",
            "nearest",
        ],
        "points" => &[
            "viewBox", "paths", "path", "subpaths", "subpath", "closed", "segments", "anchors",
        ],
        "edit" => &["svg", "edits", "paths", "warnings"],
        "timeline" => &["project", "edits", "tracks", "changes", "ops", "adjusted"],
        "pipeline" => &[
            "project",
            "changes",
            "validation",
            "preflight",
            "svg",
            "xml",
            "frames",
            "zip_base64",
            "valid",
            "compatible",
        ],
        "fix" => &["from", "to", "warnings"],
        "animate" => &[
            "project",
            "svg",
            "xml",
            "frames",
            "zip_base64",
            "outputs",
            "warnings",
        ],
        "morph" => &[
            "project",
            "svg",
            "xml",
            "frames",
            "zip_base64",
            "outputs",
            "warnings",
            "repairs",
            "valid",
        ],
        "export" => &[
            "format",
            "formats",
            "svg",
            "xml",
            "frames",
            "zip_base64",
            "outputs",
        ],
        "import" => &["project", "warnings"],
        "score" => &[
            "sampling",
            "score",
            "valid",
            "frames",
            "clipped_frames",
            "unexpected_empty_frames",
            "self_intersections",
            "total_findings",
            "findings",
            "reference_error",
            "reference_at",
            "original_score",
            "attempts",
            "selected",
            "repaired",
            "project",
        ],
        "validate" => &[
            "sampling",
            "findings",
            "total_findings",
            "valid",
            "frames",
            "clipped_frames",
            "self_intersections",
            "unexpected_empty_frames",
            "warnings",
        ],
        _ => &[],
    }
}

// Keep constant schema fragments as data. This avoids generating separate
// allocator and map-building code for every single property.
fn fragment(data: &str) -> Value {
    serde_json::from_str(data).expect("valid built-in schema")
}

fn shape(name: &str) -> Value {
    fragment(match name {
        "project" => r#"{"type":"object"}"#,
        "topic" => r#"{"type":"string","maxLength":512}"#,
        "ops" => return svg::edit_schema(),
        "align" => r##"{"$ref":"#/$defs/align"}"##,
        "easing" => r#"{"type":"string","maxLength":65536}"#,
        "cubic" | "auto" | "loop" | "reverse" | "allow_empty_ends" | "key_aware" | "fidelity"
        | "dry_run" | "suggest" | "strict_fidelity" => r#"{"type":"boolean"}"#,
        "track" => r#"{"type":"string","minLength":1}"#,
        "channel" => return json!({"enum":svg::timeline::channel::PROPERTIES}),
        "distance" => r#"{"type":"number","minimum":0}"#,
        "nearest" => {
            r#"{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":-1e12,"maximum":1e12}}"#
        }
        "viewBox" => r#"{"type":"array","items":{"type":"number"},"minItems":4,"maxItems":4}"#,
        "map" => {
            r#"{"type":"array","minItems":1,"uniqueItems":true,"items":{"type":"integer","minimum":1}}"#
        }
        "keyframes" => r#"{"type":"array","items":{"type":"string"},"minItems":2,"maxItems":256}"#,
        "at" => r#"{"type":"number","minimum":0,"maximum":1}"#,
        "duration_ms" => r#"{"type":"integer","minimum":1,"maximum":4294967295}"#,
        "delay_ms" => r#"{"type":"integer","minimum":0,"maximum":4294967295}"#,
        "path" | "subpath" | "index" => r#"{"type":"integer","minimum":1}"#,
        "points" => r#"{"type":"integer","minimum":0}"#,
        "schema" => r#"{"type":"boolean"}"#,
        "frames" | "export_frames" => r#"{"type":"integer","minimum":2,"maximum":120}"#,
        "retries" => r#"{"type":"integer","minimum":0,"maximum":4}"#,
        "reference_png" => {
            r#"{"type":"string","contentEncoding":"base64","contentMediaType":"image/png","maxLength":11184812}"#
        }
        "size" | "export_size" => r#"{"type":"integer","minimum":16,"maximum":1024}"#,
        "columns" => r#"{"type":"integer","minimum":1,"maximum":120}"#,
        "fps" => r#"{"type":"integer","minimum":1,"maximum":120}"#,
        "operation" => r#"{"enum":["union","subtract","intersect","exclude"]}"#,
        "format" => return json!({"enum":FORMATS}),
        "formats" => {
            return json!({"type":"array","minItems":1,"maxItems":FORMATS.len(),"uniqueItems":true,"items":shape("format")});
        }
        _ => r#"{"type":"string"}"#,
    })
}

fn payload(key: &str, data: Value) -> Value {
    let mut response = Value::Null;
    response[key] = data;
    response
}

/// JSON Schema for one in-memory operation. All SVG inputs contain XML, not paths.
pub fn schema() -> Value {
    describe(None)
}

/// Return the request schema for just one command, for small agent contexts.
pub fn command_schema(command: &str) -> Result<Value, Error> {
    if !COMMANDS.iter().any(|c| c.0 == command) {
        return Err(issue(
            "Unknown command. Use schema --json to list all commands.",
        ));
    }
    Ok(describe(Some(command)))
}

/// Limit the request schema to selected operations without weakening their constraints.
pub fn operation_schema(command: &str, operations: &[&str]) -> Result<Value, Error> {
    let mut schema = command_schema(command)?;
    if operations.is_empty() {
        return Ok(schema);
    }
    let item = &mut schema["oneOf"][0]["properties"]["ops"]["items"];
    let Value::Array(mut rules) = item["oneOf"].take() else {
        return Err(issue("Select operations on edit, timeline or pipeline."));
    };
    for op in operations {
        if !rules.iter().any(|r| r["properties"]["op"]["const"] == *op) {
            return Err(issue(format!(
                "Unknown operation {op}. See spec {command}."
            )));
        }
    }
    rules.retain(|r| operations.contains(&r["properties"]["op"]["const"].as_str().unwrap()));
    item["properties"]
        .as_object_mut()
        .unwrap()
        .retain(|key, _| {
            rules.iter().any(|r| {
                r["propertyNames"]["enum"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == key)
            })
        });
    item["oneOf"] = Value::Array(rules);
    Ok(schema)
}

fn describe(command: Option<&str>) -> Value {
    let mut variants = Vec::new();
    for &Command(name, required, optional) in COMMANDS {
        if command.is_some_and(|target| target != name) {
            continue;
        }
        let mut properties = json!({"command":{"const":name}});
        let selectable = selectable(name);
        if !selectable.is_empty() {
            properties["fields"] = json!({"type":"array","minItems":1,
                "uniqueItems":true,"maxItems":selectable.len(),"items":{"enum":selectable}});
        }
        for key in required
            .split_whitespace()
            .chain(optional.split_whitespace())
        {
            properties[key] = if key == "ops" && command.is_none() {
                if name == "edit" {
                    fragment(r##"{"$ref":"#/$defs/geometryOps"}"##)
                } else {
                    fragment(r##"{"$ref":"#/$defs/timelineOps"}"##)
                }
            } else if matches!(name, "timeline" | "pipeline") && key == "ops" {
                crate::timeline_edit::schema()
            } else if key == "states" {
                svg::States::schema()
            } else {
                shape(key)
            };
        }
        let fields: Vec<_> = std::iter::once("command")
            .chain(required.split_whitespace())
            .collect();
        let mut variant = json!({"required":fields,"additionalProperties":false});
        if summary(name).is_some() {
            properties["summary"] = fragment(r#"{"type":"boolean"}"#);
            variant["not"] = fragment(r#"{"required":["fields","summary"]}"#);
        }
        variant["properties"] = properties;
        if name == "pipeline" {
            variant["allOf"] = fragment(r#"[{"not":{"required":["export_frames","fps"]}}]"#);
            for &(option, formats) in EXPORT_OPTIONS {
                let key = match option {
                    "frames" => "export_frames",
                    "size" => "export_size",
                    k => k,
                };
                variant["dependentSchemas"][key] =
                    json!({"required":["format"],"properties":{"format":{"enum":formats}}});
            }
            variant["if"] =
                fragment(r#"{"required":["format"],"properties":{"format":{"const":"vector"}}}"#);
            variant["then"] = fragment(r#"{"required":["at"]}"#);
            variant["else"] = fragment(r#"{"not":{"required":["at"]}}"#);
        }
        if matches!(name, "validate" | "preview" | "frame" | "score") {
            variant["oneOf"] = fragment(r#"[{"required":["project"]},{"required":["svg"]}]"#);
        }
        if name == "describe" {
            variant["dependentRequired"] = fragment(r#"{"channel":["track"]}"#);
        }
        if name == "points" {
            variant["oneOf"] = fragment(
                r#"[
                {"required":["svg"],"not":{"anyOf":[{"required":["track"]},{"required":["project"]},{"required":["index"]}]}},
                {"required":["project","track","index"],"not":{"required":["svg"]},"properties":{"project":{"required":["version"],"properties":{"version":{"const":2}}}}}
            ]"#,
            );
        }
        if name == "measure" {
            variant["oneOf"] = fragment(
                r#"[
                {"required":["svg"],"not":{"anyOf":[{"required":["track"]},{"required":["project"]},{"required":["at"]}]}},
                {"required":["project","track"],"not":{"required":["svg"]},"properties":{"project":{"required":["version"],"properties":{"version":{"const":2}}}}}
            ]"#,
            );
        }
        if matches!(name, "validate" | "score" | "pipeline") {
            variant["dependentSchemas"]["key_aware"] = fragment(
                r#"{
                "if":{"properties":{"key_aware":{"const":true}}},
                "then":{"required":["project"],"properties":{"project":{"required":["version"],"properties":{"version":{"const":2}}}}}
            }"#,
            );
        }
        if name == "score" {
            variant["dependentRequired"] = fragment(r#"{"at":["reference_png"]}"#);
            variant["if"] = fragment(
                r#"{"anyOf":[{"properties":{"retries":{"minimum":1}},"required":["retries"]},
                             {"properties":{"fields":{"contains":{"const":"project"}}},"required":["fields"]}]}"#,
            );
            variant["then"] = fragment(r#"{"required":["project"]}"#);
        }
        if name == "animate" {
            variant["dependentSchemas"]["states"] = fragment(
                r#"{"required":["auto","keyframes"],"properties":{"auto":{"const":true},"keyframes":{"minItems":3}}}"#,
            );
            variant["oneOf"] = fragment(
                r#"[{"required":["from","to"],"not":{"required":["keyframes"]}},
                {"required":["keyframes"],"not":{"anyOf":[{"required":["from"]},{"required":["to"]}]}}]"#,
            );
            variant["if"] = fragment(r#"{"anyOf":[{"required":["map"]},{"required":["align"]}]}"#);
            variant["then"] = fragment(
                r#"{"required":["auto"],"properties":{"auto":{"const":true},"keyframes":{"maxItems":2}}}"#,
            );
        }
        if matches!(name, "animate" | "morph" | "export") {
            variant["allOf"] = fragment(r#"[{"not":{"required":["format","formats"]}}]"#);
        }
        if matches!(name, "export" | "preflight") {
            if name == "export" {
                variant["allOf"]
                    .as_array_mut()
                    .unwrap()
                    .push(fragment(r#"{"not":{"required":["frames","fps"]}}"#));
            } else {
                variant["not"] = fragment(r#"{"required":["frames","fps"]}"#);
            }
            for &(option, formats) in EXPORT_OPTIONS {
                variant["dependentSchemas"][option] = json!({
                    "required":["format"],"properties":{"format":{"enum":formats}}
                });
            }
        }
        variants.push(variant);
    }
    let mut schema = json!({"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object",
        "title":"GlyphTween request"});
    schema["oneOf"] = Value::Array(variants);
    if command.is_none() {
        let mut timeline = crate::timeline_edit::schema();
        schema["$defs"]["geometryOps"] = std::mem::replace(
            &mut timeline["items"]["properties"]["ops"],
            fragment(r##"{"$ref":"#/$defs/geometryOps"}"##),
        );
        schema["$defs"]["timelineOps"] = timeline;
    }
    if matches!(command, None | Some("animate" | "fix" | "morph")) {
        schema["$defs"]["align"] = svg::Guidance::schema();
    }
    schema
}

struct Request(Value);
impl Request {
    fn has(&self, k: &str) -> bool {
        self.0.get(k).is_some()
    }
    fn opt<T: DeserializeOwned>(&self, k: &str) -> Result<Option<T>, Error> {
        self.0
            .get(k)
            .map(|v| T::deserialize(v).map_err(|e| issue(format!("Invalid {k}: {e}"))))
            .transpose()
    }
    fn get<T: DeserializeOwned>(&self, k: &str) -> Result<T, Error> {
        self.opt(k)?.ok_or_else(|| issue(format!("Provide {k}.")))
    }
    fn text(&self, k: &str) -> Result<&str, Error> {
        self.0[k]
            .as_str()
            .ok_or_else(|| issue(format!("Provide {k} as a string.")))
    }
    fn flag(&self, k: &str) -> Result<bool, Error> {
        Ok(self.opt(k)?.unwrap_or(false))
    }
    fn at(&self) -> Result<f64, Error> {
        let t = self.opt::<f64>("at")?.unwrap_or(0.);
        if !(0.0..=1.0).contains(&t) {
            return Err(issue("Use a fraction from 0 to 1."));
        }
        Ok(t)
    }
    fn project(&self) -> Result<project::Animation, Error> {
        let text = serde_json::to_string(&self.0["project"]).map_err(|e| issue(e.to_string()))?;
        project::decode(&text)
    }
    fn source(&self) -> Result<Source, Error> {
        match (self.has("project"), self.has("svg")) {
            (true, false) => Ok(Source::Project(self.project()?)),
            (false, true) => Ok(Source::Svg(self.text("svg")?.to_owned())),
            _ => Err(issue("Provide exactly one of project or svg.")),
        }
    }
    fn resolution(&self) -> Result<(u32, u32, u32), Error> {
        let count = self.opt("frames")?.unwrap_or(12u32);
        let size = self.opt("size")?.unwrap_or(128u32);
        let columns = self.opt("columns")?.unwrap_or(count.min(4));
        if !(2..=120).contains(&count)
            || !(16..=1024).contains(&size)
            || !(1..=120).contains(&columns)
        {
            return Err(issue("Use 2–120 frames, 16–1024 pixels and 1–120 columns."));
        }
        Ok((count, size, columns))
    }

    fn animate(&self, include: impl Fn(&str) -> bool, cached: Cached<'_>) -> Result<Value, Error> {
        let duration = self
            .opt::<NonZeroU32>("duration_ms")?
            .unwrap_or(NonZeroU32::new(300).unwrap());
        let strict = self.flag("strict_fidelity")?;
        let mut warnings = Vec::new();
        let auto = self.flag("auto")?;
        let frames = if self.has("keyframes") {
            if self.has("from") || self.has("to") {
                return Err(issue("Use keyframes or from/to."));
            }
            self.get::<Vec<String>>("keyframes")?
        } else {
            vec![self.text("from")?.to_owned(), self.text("to")?.to_owned()]
        };
        if !(2..=256).contains(&frames.len()) {
            return Err(issue("Supply 2–256 keyframes."));
        }
        if (self.has("map") || self.has("align")) && (!auto || frames.len() != 2) {
            return Err(issue("map and align require auto with two inputs."));
        }
        if self.has("states") && (!auto || frames.len() < 3) {
            return Err(issue("states requires auto with three or more keyframes."));
        }
        let delay = self.opt("delay_ms")?.unwrap_or(0);
        let repeat = self.flag("loop")?;
        let reverse = self.flag("reverse")?;
        let easing = self.opt("easing")?;
        let spec = if auto {
            let prepared = if frames.len() == 2 {
                let map = self.opt::<Vec<usize>>("map")?;
                svg::morph::prepare_cached(
                    &frames[0],
                    &frames[1],
                    map.as_deref(),
                    &svg::Guidance::parse(self.0.get("align"))?,
                    cached,
                )?
            } else {
                let states = svg::States::parse(self.0.get("states"), frames.len())?;
                svg::morph::many(frames, states)?
            };
            let prepared = prepared.require_fidelity(strict)?;
            warnings = prepared.warnings;
            prepared
                .motion
                .sequence(duration.get(), delay, repeat, reverse, easing)
        } else {
            Spec::sequence(frames, duration.get(), delay, repeat, reverse, easing)
        };
        // Even a warnings-only request must check the complete timeline.
        let timeline = spec.compile_cached(cached.pairs)?;
        let mut result = json!({"warnings":warnings});
        let explicit = self.has("format") || self.has("formats");
        if (!explicit || self.has("fields")) && include("project") {
            result["project"] = json!(spec);
        }
        self.created(
            &project::Animation::Multi(timeline),
            None,
            include,
            &mut result,
        )?;
        Ok(result)
    }

    fn morph(&self, include: impl Fn(&str) -> bool, cached: Cached<'_>) -> Result<Value, Error> {
        let duration = self
            .opt::<NonZeroU32>("duration_ms")?
            .map_or(300, NonZeroU32::get);
        let (frames, size, _) = self.resolution()?;
        let frames = if self.has("frames") { frames } else { 13 };
        let map = self.opt::<Vec<usize>>("map")?;
        let strict = self.flag("strict_fidelity")?;
        let svg::morph::Prepared {
            motion,
            mut warnings,
            repairs,
            ..
        } = svg::morph::prepare_cached(
            self.text("from")?,
            self.text("to")?,
            map.as_deref(),
            &svg::Guidance::parse(self.0.get("align"))?,
            cached,
        )?
        .require_fidelity(strict)?;
        let spec = motion.sequence(duration, 0, false, false, self.opt("easing")?);
        let timeline = spec.compile()?;
        let (svg, valid) = crate::morph::assess(timeline.animate(), frames, size, &mut warnings)?;
        let mut result = json!({"warnings":warnings,"repairs":repairs,"valid":valid});
        self.created(
            &project::Animation::Multi(timeline),
            Some(svg),
            &include,
            &mut result,
        )?;
        if self.has("fields") && include("project") {
            result["project"] = json!(spec);
        }
        Ok(result)
    }

    fn export(&self, project: &project::Animation, probe: bool) -> Result<Value, Error> {
        let (mut count, size, mut columns) = self.resolution()?;
        let format = self
            .0
            .get("format")
            .map(|_| self.text("format"))
            .transpose()?
            .unwrap_or("svg");
        if EXPORT_OPTIONS
            .iter()
            .any(|(option, allowed)| self.has(option) && !allowed.contains(&format))
        {
            return Err(issue("An export option does not apply to this format."));
        }
        project.require_fidelity(self.flag("strict_fidelity")?, format)?;
        let fps = self.opt::<u32>("fps")?;
        if let Some(rate) = fps {
            if self.has("frames") {
                return Err(issue("Choose either frames or fps."));
            }
            count = crate::web::frame_count(project, rate)?;
            if !self.has("columns") {
                columns = count.min(4);
            }
        }
        let frame = |i| crate::exports::frame(project, fps, i, count);
        match format {
            "svg" => Ok(payload("svg", project.animate().into())),
            "web" | "zip" => {
                let bytes = crate::web::bundle(project, format, fps)?;
                if probe {
                    return Ok(Value::Null);
                }
                Ok(payload("zip_base64", STANDARD.encode(bytes).into()))
            }
            "avd" => Ok(payload("xml", project.android(None)?.into())),
            "vector" => Ok(payload("xml", project.android(Some(self.at()?))?.into())),
            "sheet" => Ok(payload(
                "svg",
                sprites::sheet(count, columns, 32 * 1024 * 1024, frame)?
                    .0
                    .into(),
            )),
            "svg-frames" | "png-frames" => {
                let mut data = Vec::with_capacity(if probe { 0 } else { count as usize });
                let mut bytes = 0;
                for i in 0..count {
                    let frame = frame(i);
                    let value = if format == "png-frames" {
                        STANDARD.encode(quality::png(quality::raster(&frame, size)?.1)?)
                    } else {
                        frame
                    };
                    bytes += value.len();
                    if bytes > 32 * 1024 * 1024 {
                        return Err(issue(
                            "Reduce frame count or size, or export directly to files.",
                        ));
                    }
                    if !probe {
                        data.push(value);
                    }
                }
                let mut result = json!({"format":format});
                result["frames"] = Value::from(data);
                Ok(result)
            }
            _ => Err(issue("Unknown export format.")),
        }
    }
}

/// Perform a single operation without filesystem access. See [schema] for valid requests.
pub fn execute(request: Value) -> Result<Value, Error> {
    execute_cached(request, Cached::default())
}

pub(crate) fn execute_cached(mut request: Value, cached: Cached<'_>) -> Result<Value, Error> {
    expand_summary(&mut request)?;
    // Keep the presence of fields visible, but own its value separately so
    // a pipeline can consume its project without cloning the request.
    let requested = request.get_mut("fields").map(Value::take);
    // Move the editable input out before borrowing the field selection.
    // Keep the key so the usual required/unknown-field checks still apply.
    let edited = if request.get("command").and_then(Value::as_str) == Some("timeline") {
        request.get_mut("project").map(Value::take)
    } else {
        None
    };
    let r = Request(request);
    let name = r.text("command")?;
    let fields =
        r.0.as_object()
            .ok_or_else(|| issue("Supply a JSON object."))?;
    let Some(&Command(_, required, optional)) = COMMANDS.iter().find(|c| c.0 == name) else {
        return Err(issue("Unknown command."));
    };
    let selection = if let Some(value) = &requested {
        let allowed = selectable(name);
        if allowed.is_empty() {
            return Err(issue(format!("Omit fields for the {name} command.")));
        }
        let items = value
            .as_array()
            .filter(|v| !v.is_empty() && v.len() <= allowed.len())
            .ok_or_else(|| {
                issue(format!(
                    "Expected a nonempty fields array for {name}. Available fields: {allowed:?}."
                ))
            })?;
        for (i, item) in items.iter().enumerate() {
            if !item.as_str().is_some_and(|k| allowed.contains(&k)) || items[..i].contains(item) {
                return Err(issue(format!(
                    "Choose unique fields for {name} from {allowed:?}."
                )));
            }
        }
        Some(items)
    } else {
        None
    };
    let include = |key: &str| selection.is_none_or(|keys| keys.iter().any(|k| k == key));
    for k in required.split_whitespace() {
        if !r.has(k) {
            return Err(issue(format!("Missing {k}.")));
        }
    }
    for k in fields.keys() {
        if k != "command"
            && k != "fields"
            && !required
                .split_whitespace()
                .chain(optional.split_whitespace())
                .any(|x| x == k)
        {
            return Err(issue(format!("Unknown field {k} for {name}.")));
        }
    }
    if r.has("formats") {
        let formats = r.0["formats"]
            .as_array()
            .filter(|f| !f.is_empty() && f.len() <= FORMATS.len() && !r.has("format"))
            .ok_or_else(|| issue("Choose format or a nonempty list of formats."))?;
        for (i, format) in formats.iter().enumerate() {
            if !format.as_str().is_some_and(|name| FORMATS.contains(&name))
                || formats[..i].contains(format)
            {
                return Err(issue("Use distinct supported export formats."));
            }
        }
    }
    // A single request can apply the same curve to 255 intervals or 128
    // layers. Bound its copies by the project size budget before cloning it.
    if r.has("easing") && r.text("easing")?.len() > 64 * 1024 {
        return Err(issue("Simplify the easing text to 64 KiB or less."));
    }
    let suggest = r.flag("suggest")?;
    let dry_run = r.flag("dry_run")? || suggest;
    let mut result = match name {
        "spec" => {
            let topic = if r.has("topic") { r.text("topic")? } else { "" };
            if r.flag("schema")? {
                if topic.chars().count() > 512 {
                    return Err(issue("Use at most 512 characters of spec topics."));
                }
                let mut words = topic.split_whitespace();
                let cmd = words
                    .next()
                    .ok_or_else(|| issue("Give a command topic for a schema."))?;
                payload("schema", operation_schema(cmd, &words.collect::<Vec<_>>())?)
            } else {
                payload("text", spec(topic)?.into())
            }
        }
        "pipeline" => pipeline::run(r.0, include)?,
        "project-schema" => payload("schema", project_schema()),
        "capabilities" => discovery::capabilities(),
        "describe" => discovery::describe(&r)?,
        "preflight" => discovery::preflight(&r, r.project()?)?,
        "inspect" => Icon::normalize(r.text("svg")?, None, false)?.inspect(),
        "boolean" => payload(
            "svg",
            svg::path_ops::boolean(r.text("svg")?, r.text("operation")?)?.into(),
        ),
        "outline" => payload("svg", svg::path_ops::outline(r.text("svg")?)?.into()),
        "points" => discovery::points(&r)?,
        "measure" => {
            let (icon, matrix) = match (r.has("svg"), r.has("project")) {
                (true, false) if !r.has("at") && !r.has("track") => (
                    match cached.svg {
                        Some(icon) => icon.clone(),
                        None => Icon::normalize(r.text("svg")?, None, true)?,
                    },
                    kurbo::Affine::IDENTITY,
                ),
                (false, true) => {
                    let project::Animation::Multi(timeline) = r.project()? else {
                        return Err(issue("Migrate version 1 before measuring a track."));
                    };
                    timeline.locate(&fields["project"], r.text("track")?, r.at()?)?
                }
                _ => {
                    return Err(issue(
                        "Provide svg alone or a version 2 project with track and optional at.",
                    ));
                }
            };
            icon.measure(
                r.opt("path")?.unwrap_or(1),
                r.opt("subpath")?.unwrap_or(1),
                r.opt("distance")?,
                r.opt("nearest")?,
                matrix,
            )?
        }
        "edit" => match cached.svg {
            Some(icon) => icon.clone(),
            None => Icon::normalize(r.text("svg")?, None, true)?,
        }
        .apply_edits(&fields["ops"], !dry_run && include("svg"))?,
        "timeline" if suggest => crate::timeline_edit::suggest::suggest(
            edited.as_ref().ok_or_else(|| issue("Missing project."))?,
            &fields["ops"],
        )?,
        "timeline" => {
            let mut project = edited.ok_or_else(|| issue("Missing project."))?;
            let original =
                ((dry_run || selection.is_some()) && include("changes")).then(|| project.clone());
            let report = project::edit(&mut project, &fields["ops"])?;
            let mut response =
                json!({"edits":report,"tracks":project["tracks"].as_array().unwrap().len()});
            if let Some(before) = original {
                response["changes"] = crate::timeline_edit::changes::summarize(&before, &project);
            }
            if !dry_run && include("project") {
                response["project"] = project;
            }
            response
        }
        "normalize" => {
            let target = r
                .opt::<[f64; 4]>("viewBox")?
                .map(|v| svg::view_box(&format!("{} {} {} {}", v[0], v[1], v[2], v[3])))
                .transpose()?;
            payload(
                "svg",
                Icon::normalize(r.text("svg")?, target, r.flag("cubic")?)?
                    .render()
                    .into(),
            )
        }
        "check" => json!({"paths":Pair::parse(r.text("from")?,r.text("to")?)?.path_count()}),
        "fix" => {
            let map = r.opt::<Vec<usize>>("map")?;
            let (pair, notes) = Pair::repair_cached(
                r.text("from")?,
                r.text("to")?,
                map.as_deref(),
                &svg::Guidance::parse(fields.get("align"))?,
                cached,
            )?;
            let mut result = json!({"warnings":notes});
            for (key, at) in [("from", 0.), ("to", 1.)] {
                if include(key) {
                    result[key] = Value::String(pair.frame(at));
                }
            }
            result
        }
        "reverse" | "shift" => {
            let mut icon = Icon::normalize(r.text("svg")?, None, true)?;
            icon.edit(
                r.get("path")?,
                r.opt("subpath")?.unwrap_or(1),
                name == "reverse",
                r.opt("points")?.unwrap_or(0),
            )?;
            payload("svg", icon.render().into())
        }
        "animate" => r.animate(include, cached)?,
        "morph" => r.morph(include, cached)?,
        "frame" => payload("svg", r.source()?.frame(r.at()?)?.into()),
        "export" => r.export_selected(&r.project()?, include)?,
        "score" => {
            let (n, size, _) = r.resolution()?;
            if r.has("at") && !r.has("reference_png") {
                return Err(issue("Use at with reference_png."));
            }
            let reference = if r.has("reference_png") {
                Some(crate::review::reference(r.text("reference_png")?)?)
            } else {
                None
            };
            let settings = crate::review::Settings {
                key_aware: r.flag("key_aware")?,
                frames: if r.has("frames") { n } else { 13 },
                size: if r.has("size") {
                    size
                } else {
                    reference.as_ref().map_or(size, |p| p.width())
                },
                allow_empty_ends: r.flag("allow_empty_ends")?,
                at: if r.has("at") { r.at()? } else { 0.5 },
                retries: r.opt("retries")?.unwrap_or(0),
                reference,
            };
            settings.run(
                &r.source()?,
                fields.get("project"),
                selection.is_some() && include("project"),
            )?
        }
        "validate" => {
            let (frames, size, _) = r.resolution()?;
            json!(quality::assess_project(
                &r.source()?,
                frames,
                size,
                false,
                r.flag("allow_empty_ends")?,
                r.flag("key_aware")?,
                fields.get("project")
            )?)
        }
        "preview" => {
            let (frames, size, columns) = r.resolution()?;
            payload(
                "png_base64",
                STANDARD
                    .encode(quality::preview(&r.source()?, frames, size, columns)?)
                    .into(),
            )
        }
        "import" => {
            let (project, warnings) = crate::import::convert(r.text("source")?)?;
            let mut result = json!({"warnings":warnings});
            if include("project") {
                result["project"] = json!(project);
            }
            result
        }
        "migrate" => payload(
            "project",
            serde_json::from_str(&r.project()?.migrate()?).map_err(|e| issue(e.to_string()))?,
        ),
        _ => return Err(issue("Unsupported request.")),
    };
    if selection.is_some()
        && result.get("stage").is_none()
        && let Some(data) = result.as_object_mut()
    {
        data.retain(|key, _| key == "valid" || key == "compatible" || include(key));
    }
    result["version"] = json!(1);
    result["ok"] = json!(true);
    if dry_run {
        result["dry_run"] = true.into();
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICON: &str = "<svg viewBox='0 0 8 8'><path fill='#123456' d='M1 1L7 4L1 7Z'/></svg>";

    fn variant(name: &str) -> Value {
        schema()["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["properties"]["command"]["const"] == name)
            .unwrap()
            .clone()
    }

    #[test]
    fn only_explicit_mapping_requires_an_automatic_pair() {
        let spec = variant("animate");
        assert_eq!(spec["then"]["required"], json!(["auto"]));
        assert_eq!(spec["then"]["properties"]["auto"]["const"], true);
        assert_eq!(spec["then"]["properties"]["keyframes"]["maxItems"], 2);
        assert_eq!(
            spec["if"]["anyOf"],
            json!([{"required":["map"]},{"required":["align"]}])
        );
        assert_eq!(spec["properties"]["map"]["uniqueItems"], true);
        assert_eq!(spec["properties"]["map"]["minItems"], 1);

        let mut req = json!({"command":"animate","keyframes":[ICON,ICON],"map":[1]});
        assert!(execute(req.clone()).is_err());
        req["auto"] = json!(false);
        assert!(execute(req.clone()).is_err());
        req["auto"] = json!(true);
        execute(req.clone()).unwrap();
        req["keyframes"] = json!([ICON, ICON, ICON]);
        assert!(execute(req).is_err());
    }

    #[test]
    fn millisecond_limits_follow_the_timeline_integer_type() {
        let spec = variant("animate");
        for (field, min) in [("duration_ms", 1), ("delay_ms", 0)] {
            assert_eq!(spec["properties"][field]["minimum"], min);
            assert_eq!(spec["properties"][field]["maximum"], u32::MAX);
            let mut req = json!({"command":"animate","from":ICON,"to":ICON});
            req[field] = json!(u32::MAX);
            execute(req.clone()).unwrap();
            req[field] = json!(u64::from(u32::MAX) + 1);
            assert_eq!(execute(req).unwrap_err().code, "INVALID_REQUEST");
        }
    }

    #[test]
    fn export_options_require_the_advertised_format() {
        let spec = variant("export");
        let project = json!({"version":1,"duration_ms":100,"from":ICON,"to":ICON});
        for (key, value, formats) in [
            ("at", 1, json!(["vector"])),
            ("size", 16, json!(["png-frames"])),
            ("columns", 1, json!(["sheet"])),
            ("frames", 2, json!(["sheet", "svg-frames", "png-frames"])),
            (
                "fps",
                30,
                json!(["sheet", "svg-frames", "png-frames", "web", "zip"]),
            ),
        ] {
            let rule = &spec["dependentSchemas"][key];
            assert_eq!(rule["required"], json!(["format"]));
            assert_eq!(rule["properties"]["format"]["enum"], formats);
            let mut req = json!({"command":"export","project":project});
            req[key] = json!(value);
            assert_eq!(execute(req.clone()).unwrap_err().code, "INVALID_REQUEST");
            for format in spec["properties"]["format"]["enum"].as_array().unwrap() {
                req["format"] = format.clone();
                let expected = formats.as_array().unwrap().contains(format);
                assert_eq!(
                    execute(req.clone()).is_ok(),
                    expected,
                    "{format} with {key}"
                );
            }
        }
    }
}
