//! Convert a static Android VectorDrawable into editable timeline layers.
use crate::{
    Error,
    svg::timeline::{Keyframe, Spec, Track},
};
use roxmltree::{Document, Node};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const ANDROID: &str = "http://schemas.android.com/apk/res/android";

pub(super) fn invalid(hint: impl Into<String>) -> Error {
    Error::invalid("INVALID_VECTOR", hint)
}

pub(super) fn unsupported(hint: impl Into<String>) -> Error {
    Error::unsupported("UNSUPPORTED_VECTOR", hint)
}

fn number(key: &str, value: &str) -> Result<f64, Error> {
    value
        .parse()
        .ok()
        .filter(|n: &f64| n.abs() <= 1e12)
        .ok_or_else(|| {
            invalid(format!(
                "Use a finite number between -1e12 and 1e12 for android:{key}."
            ))
        })
}

fn dimension(key: &str, value: &str) -> Result<(f64, &'static str), Error> {
    let (raw, unit) = ["dp", "dip", "px", "sp", "pt", "in", "mm"]
        .into_iter()
        .find_map(|unit| value.strip_suffix(unit).map(|raw| (raw, unit)))
        .ok_or_else(|| invalid(format!("Give android:{key} a dimension such as 24dp.")))?;
    let size = number(key, raw)?;
    if size <= 0. {
        return Err(invalid(format!("Use a positive android:{key}.")));
    }
    Ok((size, if unit == "dip" { "dp" } else { unit }))
}

// VectorDrawable trims the geometry before painting. Timeline trims are
// stroke dashes, so they cannot reproduce a partially filled contour.
fn normalize_trim(layer: &mut Value) -> Result<(), Error> {
    let start = layer["trimPathStart"].as_f64().unwrap_or(0.);
    let end = layer["trimPathEnd"].as_f64().unwrap_or(1.);
    if start == 0. && end == 1. && layer["trimPathOffset"].as_f64().unwrap_or(0.) == 0. {
        return Ok(());
    }
    if !(0.0..=1.0).contains(&start) || !(0.0..=1.0).contains(&end) {
        return Err(invalid(
            "Keep trimPathStart and trimPathEnd between 0 and 1.",
        ));
    }
    if start > end {
        // A static wrapped span has the same length and origin as a
        // zero-based span with its offset advanced by the original start.
        let offset = layer["trimPathOffset"].as_f64().unwrap_or(0.);
        layer["trimPathStart"] = 0.into();
        layer["trimPathEnd"] = (1. - start + end).into();
        layer["trimPathOffset"] = (start + offset).rem_euclid(1.).into();
    }
    let filled = layer["fillColor"]
        .as_str()
        .is_some_and(|s| super::layer::argb(s).is_ok_and(|argb| argb[0] != 0))
        && layer["fillAlpha"].as_f64() != Some(0.);
    if filled || layer["strokeColor"].is_null() {
        return Err(unsupported(
            "Use trimPath only on a single stroked contour without a visible fill.",
        ));
    }
    Ok(())
}

fn layer(
    node: Node<'_, '_>,
    ids: &mut BTreeSet<String>,
    depth: usize,
    stretched: bool,
    warnings: &mut Vec<String>,
) -> Result<Value, Error> {
    if depth > 32 {
        return Err(unsupported("Reduce vector nesting to 32 levels."));
    }
    let tag = node.tag_name().name();
    let kind = if tag == "clip-path" { "mask" } else { tag };
    let id = match node.attribute((ANDROID, "name")) {
        Some(name) => name.to_owned(),
        None => (1..)
            .map(|i| format!("{kind}{i}"))
            .find(|s| ids.insert(s.clone()))
            .unwrap(),
    };
    let mut out = json!({"type":kind, "id":id});
    let (mut width, mut height) = (None, None);
    for attr in node.attributes() {
        let key = attr.name();
        let value = attr.value().trim();
        if attr.namespace() != Some(ANDROID) {
            return Err(unsupported(format!(
                "Use the Android namespace for {key} on <{tag}>."
            )));
        }
        if value.starts_with(['@', '?']) {
            return Err(unsupported(format!(
                "Replace the resource or theme reference in android:{key} with a literal value."
            )));
        }
        match (kind, key) {
            (_, "name") => (),
            ("vector", "autoMirrored") if value == "false" => (),
            ("vector", "width") => width = Some(dimension(key, value)?),
            ("vector", "height") => height = Some(dimension(key, value)?),
            ("vector", "viewportWidth") => out["width"] = number(key, value)?.into(),
            ("vector", "viewportHeight") => out["height"] = number(key, value)?.into(),
            ("vector", "alpha")
            | (
                "group",
                "rotation" | "scaleX" | "scaleY" | "translateX" | "translateY" | "pivotX"
                | "pivotY",
            )
            | (
                "path",
                "fillAlpha" | "strokeAlpha" | "strokeWidth" | "strokeMiterLimit" | "trimPathStart"
                | "trimPathEnd" | "trimPathOffset",
            ) => out[key] = number(key, value)?.into(),
            ("path", "strokeLineCap") => out["strokeLinecap"] = value.into(),
            ("path", "strokeLineJoin") => out["strokeLinejoin"] = value.into(),
            ("path" | "mask", "pathData" | "fillType") => out[key] = value.into(),
            ("path", "fillColor" | "strokeColor") => {
                if !value.starts_with('#') {
                    return Err(invalid(format!(
                        "Use an Android hex color for android:{key}."
                    )));
                }
                out[key] = value.into();
            }
            _ => {
                return Err(unsupported(format!(
                    "Remove or flatten android:{key} on <{tag}>."
                )));
            }
        }
    }
    if kind == "vector" {
        let w = out["width"].as_f64().unwrap_or(0.);
        let h = out["height"].as_f64().unwrap_or(0.);
        if w <= 0. || h <= 0. {
            return Err(invalid(
                "Provide positive android:viewportWidth and android:viewportHeight.",
            ));
        }
        if let (Some((x, ux)), Some((y, uy))) = (width, height)
            && (ux != uy || (x * h - y * w).abs() > 1e-6 * x * h)
        {
            warnings.push("The project uses the viewport aspect ratio. Check the drawable's intrinsic width and height when displaying it.".into());
        }
    }
    if kind == "path" {
        normalize_trim(&mut out)?;
        if stretched && !out["strokeColor"].is_null() {
            warnings.push(format!("Nonuniform group scale can change stroke width on {id}. Outline the stroke for consistent rendering."));
        }
    }
    let stretched = stretched
        || out["scaleX"].as_f64().unwrap_or(1.).abs() != out["scaleY"].as_f64().unwrap_or(1.).abs();
    let mut children = Vec::new();
    for child in node.children().filter(Node::is_element) {
        if !matches!(kind, "vector" | "group") {
            return Err(unsupported(format!("Remove nested content from <{tag}>.")));
        }
        children.push(layer(child, ids, depth + 1, stretched, warnings)?);
    }
    if !children.is_empty() {
        out["children"] = Value::Array(children);
    }
    Ok(out)
}

pub(super) fn convert(doc: &Document<'_>) -> Result<(Spec, Vec<String>), Error> {
    let root = doc.root_element();
    if !root.has_tag_name("vector") {
        return Err(unsupported(
            "Provide a static <vector> drawable. Animated drawables and other resources cannot be imported.",
        ));
    }
    // Reserve all explicit names before generating any IDs. A named path
    // later in the file must never collide with an earlier anonymous path.
    let mut ids = BTreeSet::new();
    let mut count = 0;
    let mut has_path = false;
    for node in doc.descendants() {
        if node.is_pi() || (node.is_text() && !node.text().unwrap_or("").trim().is_empty()) {
            return Err(unsupported("Remove text and XML processing instructions."));
        }
        if !node.is_element() {
            continue;
        }
        count += 1;
        if count > 128 {
            return Err(unsupported(
                "Use at most 128 tracks including the vector root, groups and clips.",
            ));
        }
        let tag = node.tag_name().name();
        if node.tag_name().namespace().is_some()
            || (node != root && !matches!(tag, "path" | "group" | "clip-path"))
        {
            return Err(unsupported(format!(
                "Flatten <{tag}> into vector groups, paths and clip paths."
            )));
        }
        has_path |= tag == "path";
        if let Some(name) = node.attribute((ANDROID, "name")) {
            if name.trim().is_empty() || name.len() > 256 {
                return Err(invalid(
                    "Use nonempty android:name values of at most 256 bytes.",
                ));
            }
            if !ids.insert(name.to_owned()) {
                return Err(invalid(format!("Duplicate android:name {name}.")));
            }
        }
    }
    let mut warnings = Vec::new();
    let vector = layer(root, &mut ids, 0, false, &mut warnings)?;
    if !has_path {
        return Err(invalid("Add at least one drawing <path> to the vector."));
    }
    let mut tracks = Vec::with_capacity(count);
    let viewport = [
        vector["width"].as_f64().unwrap(),
        vector["height"].as_f64().unwrap(),
    ];
    add_tracks(&vector, None, viewport, &mut tracks, &mut 0)?;
    let spec = Spec {
        generated_fades: false,
        opacity: None,
        version: 2,
        duration_ms: 1000,
        delay_ms: 0,
        repeat: false,
        tracks,
    };
    spec.compile()?;
    Ok((spec, warnings))
}

// The XML traversal has already checked ids, element types and depth.
// Each static layer is a native track with identical endpoint poses.
fn add_tracks(
    node: &Value,
    parent: Option<String>,
    viewport: [f64; 2],
    tracks: &mut Vec<Track>,
    bytes: &mut usize,
) -> Result<(), Error> {
    let id = node["id"].as_str().unwrap();
    if node["pathData"]
        .as_str()
        .is_some_and(|s| s.len() > 1024 * 1024)
    {
        return Err(unsupported("Simplify the source layer before import."));
    }
    let (svg, pose) = super::layer::key(node, viewport[0], viewport[1]).map_err(|mut e| {
        e.hint = format!("Layer {id}. {}", e.hint);
        e
    })?;
    *bytes += 2 * svg.len();
    if *bytes > 16 * 1024 * 1024 {
        return Err(unsupported(
            "Expanded project exceeds 16 MiB. Reduce the size of the artwork.",
        ));
    }
    tracks.push(Track {
        channels: Default::default(),
        hidden: false,
        id: id.to_owned(),
        parent,
        clip_svg: None,
        mask: node["type"] == "mask",
        start_ms: 0,
        duration_ms: None,
        reverse: false,
        keyframes: vec![
            Keyframe {
                at: 0.,
                svg: svg.clone(),
                pose: pose.clone(),
                easing: None,
            },
            Keyframe {
                at: 1.,
                svg,
                pose,
                easing: None,
            },
        ],
    });
    // A clip scopes only the subsequent siblings in its own group.
    let mut enclosing = id;
    for child in node["children"].as_array().into_iter().flatten() {
        add_tracks(child, Some(enclosing.to_owned()), viewport, tracks, bytes)?;
        if child["type"] == "mask" {
            enclosing = child["id"].as_str().unwrap();
        }
    }
    Ok(())
}
