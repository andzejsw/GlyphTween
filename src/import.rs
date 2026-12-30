//! Import ShapeShifter or XML artwork into an editable, standalone v2 project.
mod blocks;
mod layer;
mod vector;

use crate::{
    Error, HELP, project,
    svg::timeline::{Keyframe, Spec, Track},
    usage,
};
use lexopt::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

fn bad(hint: impl Into<String>) -> Error {
    Error::invalid("INVALID_SHAPESHIFTER", hint)
}
fn unsupported(hint: impl Into<String>) -> Error {
    Error::unsupported("UNSUPPORTED_SHAPESHIFTER", hint)
}
fn id(v: &Value) -> Result<&str, Error> {
    v.as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 256)
        .ok_or_else(|| bad("Every layer and animation target needs a string id."))
}

struct Importer<'a> {
    width: f64,
    height: f64,
    duration: u32,
    hidden: BTreeSet<&'a str>,
    seen: BTreeSet<&'a str>,
    blocks: BTreeMap<&'a str, Vec<&'a Value>>,
    tracks: Vec<Track>,
    warnings: Vec<String>,
    bytes: usize,
}

fn allowed(kind: &str, property: &str) -> bool {
    let transform = matches!(
        property,
        "rotation" | "pivotX" | "pivotY" | "scaleX" | "scaleY" | "translateX" | "translateY"
    );
    match kind {
        "vector" => property == "alpha",
        "group" => transform,
        "mask" => property == "pathData",
        "path" => {
            transform
                || matches!(
                    property,
                    "pathData"
                        | "fillColor"
                        | "fillAlpha"
                        | "strokeColor"
                        | "strokeAlpha"
                        | "strokeWidth"
                        | "trimPathStart"
                        | "trimPathEnd"
                        | "trimPathOffset"
                )
        }
        _ => false,
    }
}

impl<'a> Importer<'a> {
    fn visit(
        &mut self,
        node: &'a Value,
        parent: Option<String>,
        hidden: bool,
        depth: usize,
    ) -> Result<(), Error> {
        let name = id(&node["id"])?;
        if depth > 32 || self.seen.len() >= 1024 {
            return Err(unsupported(
                "Reduce nesting below 33 levels and use at most 1024 source layers.",
            ));
        }
        if !self.seen.insert(name) {
            return Err(bad(format!("Duplicate layer id {name}.")));
        }
        let kind = node["type"]
            .as_str()
            .ok_or_else(|| bad("Provide a layer type."))?;
        let hidden = hidden || self.hidden.contains(name);
        let blocks = self.blocks.remove(name).unwrap_or_default();
        let children = match node.get("children") {
            Some(Value::Array(v)) => v.as_slice(),
            None => &[],
            _ => return Err(bad("Layer children must be an array.")),
        };
        if !children.is_empty() && !matches!(kind, "vector" | "group") {
            return Err(unsupported(
                "Only groups and the vector root may contain children.",
            ));
        }
        if hidden {
            self.warnings.push(format!("Skipped hidden layer {name}."));
            for child in children {
                self.visit(child, None, true, depth + 1)?;
            }
            return Ok(());
        }
        if !matches!(kind, "path" | "group" | "vector" | "mask")
            || (kind == "vector") != (depth == 0)
        {
            return Err(unsupported(format!("Unsupported layer {kind} ({name}).")));
        }
        for b in &blocks {
            let property = b["propertyName"]
                .as_str()
                .ok_or_else(|| bad("Missing animation propertyName."))?;
            if !allowed(kind, property) {
                return Err(unsupported(format!(
                    "Layer {name} cannot animate {property}. Bake it into supported keyframes."
                )));
            }
        }
        if self.tracks.len() >= 128 {
            return Err(unsupported("Reduce the project to 128 visible tracks."));
        }
        let mut keys = Vec::new();
        // Bound duplication of large static path strings across sampled blocks.
        if node["pathData"]
            .as_str()
            .is_some_and(|s| s.len() > 1024 * 1024)
        {
            return Err(unsupported("Simplify the source layer before import."));
        }
        let mut values = node.clone();
        if let Some(fields) = values.as_object_mut() {
            fields.remove("children");
        }
        let samples = blocks::frames(&values, &blocks, self.duration, &mut self.warnings)?;
        for (ms, layer, easing) in samples {
            let (svg, pose) = layer::key(&layer, self.width, self.height).map_err(|mut e| {
                e.hint = format!("Layer {name} at {ms} ms: {}", e.hint);
                e
            })?;
            self.bytes += svg.len();
            if self.bytes > 16 * 1024 * 1024 {
                return Err(unsupported(
                    "Expanded project exceeds 16 MiB. Reduce the number or size of keyframes.",
                ));
            }
            keys.push(Keyframe {
                at: ms / f64::from(self.duration),
                svg,
                pose,
                easing,
            });
        }
        self.tracks.push(Track {
            id: name.into(),
            parent,
            clip_svg: None,
            mask: kind == "mask",
            start_ms: 0,
            duration_ms: None,
            reverse: false,
            keyframes: keys,
        });
        let mut enclosing = Some(name.to_owned());
        for child in children {
            self.visit(child, enclosing.clone(), false, depth + 1)?;
            // A clip applies to subsequent siblings in its parent group.
            let child_id = id(&child["id"])?;
            if child["type"] == "mask" && !self.hidden.contains(child_id) {
                enclosing = Some(child_id.to_owned());
            }
        }
        Ok(())
    }
}

pub(crate) fn convert(doc: &Value) -> Result<(Spec, Vec<String>), Error> {
    if let Some(xml) = doc.as_str() {
        let parsed = crate::svg::xml(xml)?;
        if parsed.root_element().has_tag_name("svg") {
            return crate::svg::Icon::import_svg(parsed.root_element()).map(|s| (s, Vec::new()));
        }
        return vector::convert(&parsed);
    }
    // All versions use the same structure. ShapeShifter raises the version
    // when it writes custom curves (2) or transforms on paths (3).
    match doc.get("version") {
        None if doc.is_object() => {} // Legacy, unversioned v1.
        Some(v) if matches!(v.as_u64(), Some(1..=3)) => {}
        Some(v) if v.is_number() => {
            return Err(unsupported(
                "Export a ShapeShifter version 1, 2 or 3 document.",
            ));
        }
        _ => {
            return Err(bad(
                "Supply a ShapeShifter project with an integer version.",
            ));
        }
    }
    let root = &doc["layers"]["vectorLayer"];
    let dimension = |k: &str| {
        root[k]
            .as_f64()
            .filter(|&v| v > 0. && v <= 1e12)
            .ok_or_else(|| bad("Provide positive vectorLayer width and height."))
    };
    let animation = &doc["timeline"]["animation"];
    let duration = animation["duration"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0)
        .ok_or_else(|| bad("Provide a positive animation duration in whole milliseconds."))?;
    let mut hidden = BTreeSet::new();
    if let Some(list) = doc["layers"].get("hiddenLayerIds") {
        for v in list
            .as_array()
            .ok_or_else(|| bad("hiddenLayerIds must be an array."))?
        {
            hidden.insert(id(v)?);
        }
    }
    let mut blocks = BTreeMap::<&str, Vec<&Value>>::new();
    let source = animation["blocks"]
        .as_array()
        .ok_or_else(|| bad("Provide an array of animation blocks."))?;
    if source.len() > 4096 {
        return Err(unsupported(
            "Split projects with more than 4096 animation blocks.",
        ));
    }
    for b in source {
        blocks.entry(id(&b["layerId"])?).or_default().push(b);
    }
    let mut model = Importer {
        width: dimension("width")?,
        height: dimension("height")?,
        duration,
        hidden,
        blocks,
        seen: BTreeSet::new(),
        tracks: vec![],
        warnings: vec![],
        bytes: 0,
    };
    model.visit(root, None, false, 0)?;
    if let Some(name) = model.blocks.keys().next() {
        return Err(bad(format!("Animation targets missing layer {name}.")));
    }
    let spec = Spec {
        version: 2,
        duration_ms: duration,
        delay_ms: 0,
        repeat: false,
        tracks: model.tracks,
    };
    spec.compile()?;
    Ok((spec, model.warnings))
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
    let input =
        input.ok_or_else(|| usage("Provide a ShapeShifter project, VectorDrawable or SVG."))?;
    let dest = dest.ok_or_else(|| usage("Provide an output file with -o."))?;
    let data = project::asset(&input)?;
    let doc: Value = if data.trim_start().starts_with('<') {
        Value::String(data)
    } else {
        serde_json::from_str(&data).map_err(|e| bad(e.to_string()))?
    };
    let (spec, warnings) = convert(&doc)?;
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
