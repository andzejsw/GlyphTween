//! Sample the subset of SVG/SMIL emitted by GlyphTween. Rebuild the document
//! from validated values rather than copying markup from the input.
mod animation;
#[cfg(test)]
mod tests;

use crate::{Error, svg};
use animation::Clock;
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const NS: &str = "http://www.w3.org/2000/svg";

fn invalid(hint: &str) -> Error {
    Error::invalid("INVALID_ANIMATION", hint)
}

fn unsupported(hint: &str) -> Error {
    Error::unsupported("UNSUPPORTED_ANIMATION", hint)
}

fn clip_id(id: &str) -> bool {
    id.len() <= 128
        && id.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

fn attribute(
    node: Node<'_, '_>,
    name: &str,
    value: &str,
    clips: &BTreeSet<&str>,
) -> Result<String, Error> {
    let tag = node.tag_name().name();
    let bad = || {
        unsupported(&format!(
            "Unsupported {name} on <{tag}>. Use a GlyphTween SVG export."
        ))
    };
    let drawing = matches!(tag, "svg" | "g" | "path");
    match name {
        "viewBox" if tag == "svg" => {
            let [x, y, w, h] = svg::view_box(value)?;
            Ok(format!("{x} {y} {w} {h}"))
        }
        "width" | "height" if tag == "svg" => {
            let v = animation::number(value.strip_suffix("px").unwrap_or(value))?;
            if v <= 0. || v > 1e12 {
                return Err(bad());
            }
            Ok(v.to_string())
        }
        "id" if tag == "clipPath" && clip_id(value) => Ok(value.to_owned()),
        "clip-path"
            if matches!(tag, "g" | "path")
                && !node
                    .parent_element()
                    .is_some_and(|p| p.has_tag_name("clipPath")) =>
        {
            let id = value
                .strip_prefix("url(#")
                .and_then(|v| v.strip_suffix(')'))
                .ok_or_else(bad)?;
            if !clips.contains(id) {
                return Err(invalid("Reference an existing local clipPath."));
            }
            Ok(format!("url(#{id})"))
        }
        "transform" if matches!(tag, "g" | "path") => {
            let (kind, args) = value
                .strip_suffix(')')
                .and_then(|s| s.split_once('('))
                .ok_or_else(bad)?;
            animation::interpolate("transform", Some(kind), &[args], 0, 0.)
        }
        "d" if tag == "path" => svg::sample_d(value, value, 0.),
        "pathLength" if tag == "path" && value == "1" => Ok(value.to_owned()),
        "fill" | "stroke" if drawing && matches!(value, "none" | "currentColor") => {
            Ok(value.to_owned())
        }
        "fill-rule" | "clip-rule" if drawing && matches!(value, "nonzero" | "evenodd") => {
            Ok(value.to_owned())
        }
        "stroke-linecap" if drawing && matches!(value, "round" | "square" | "butt") => {
            Ok(value.to_owned())
        }
        "stroke-linejoin" if drawing && matches!(value, "round" | "bevel" | "miter") => {
            Ok(value.to_owned())
        }
        _ if drawing && animation::property(name) => {
            animation::interpolate(name, None, &[value], 0, 0.)
        }
        _ => Err(bad()),
    }
}

fn children_allowed(parent: &str, tag: &str) -> bool {
    match parent {
        "svg" => matches!(tag, "defs" | "path" | "g"),
        "defs" => tag == "clipPath",
        "clipPath" => tag == "path",
        "g" => matches!(tag, "path" | "g"),
        _ => false,
    }
}

/// Sample one playthrough, excluding any shared start delay. At t=1 return
/// the final keyframe even if the exported animation repeats.
pub fn sample(svg: &str, t: f64) -> Result<String, Error> {
    if !(0.0..=1.0).contains(&t) {
        return Err(invalid("Sample time must be between 0 and 1."));
    }
    sample_doc(&parse(svg)?, t)
}

pub(crate) fn parse(svg: &str) -> Result<Document<'_>, Error> {
    let options = ParsingOptions {
        nodes_limit: 131072,
        ..Default::default()
    };
    Document::parse_with_options(svg, options)
        .map_err(|e| Error::invalid("INVALID_XML", format!("Check the input XML. {e}")))
}

pub(crate) fn sample_doc(doc: &Document<'_>, t: f64) -> Result<String, Error> {
    if !(0.0..=1.0).contains(&t) {
        return Err(invalid("Sample time must be between 0 and 1."));
    }
    let root = doc.root_element();
    let ns = root.tag_name().namespace();
    if !root.has_tag_name("svg") || !matches!(ns, None | Some(NS)) || !root.has_attribute("viewBox")
    {
        return Err(invalid("Supply an SVG document with a viewBox."));
    }
    let mut clips = BTreeSet::new();
    for n in doc.descendants() {
        if n.is_pi() || (n.is_text() && !n.text().unwrap_or("").trim().is_empty()) {
            return Err(unsupported("Remove text and XML processing instructions."));
        }
        if !n.is_element() {
            continue;
        }
        if n.tag_name().namespace() != ns || n.attributes().any(|a| a.namespace().is_some()) {
            return Err(unsupported(
                "Remove foreign namespaces and external references.",
            ));
        }
        if n.has_tag_name("clipPath") {
            let id = n.attribute("id").unwrap_or("");
            if !clip_id(id) || !clips.insert(id) {
                return Err(invalid("Give each clipPath a unique local identifier."));
            }
        }
    }

    let mut clock: Option<Clock> = None;
    let mut out = String::new();
    // Close groups iteratively so nested track hierarchies don't consume the stack.
    let mut stack: Vec<Node> = Vec::new();
    let mut drawn = false;
    for node in root.descendants().filter(Node::is_element) {
        let tag = node.tag_name().name();
        if matches!(tag, "animate" | "animateTransform") {
            // Animation children are processed together with their target.
            if !node
                .parent_element()
                .is_some_and(|p| matches!(p.tag_name().name(), "path" | "g"))
            {
                return Err(unsupported("Place animations directly on paths or groups."));
            }
            continue;
        }
        let parent = node.parent_element();
        if let Some(p) = parent
            && !children_allowed(p.tag_name().name(), tag)
        {
            return Err(unsupported(&format!(
                "Unsupported <{tag}>. Sample a GlyphTween SVG export."
            )));
        }
        while stack.last().copied() != parent {
            let prev = stack.pop().ok_or_else(|| invalid("Invalid SVG nesting."))?;
            writeln!(out, "</{}>", prev.tag_name().name()).unwrap();
        }
        let mut attrs = BTreeMap::new();
        for attr in node.attributes() {
            attrs.insert(
                attr.name(),
                attribute(node, attr.name(), attr.value(), &clips)?,
            );
        }
        let mut animated = BTreeSet::new();
        for child in node
            .children()
            .filter(|n| n.has_tag_name("animate") || n.has_tag_name("animateTransform"))
        {
            let key = child.attribute("attributeName").unwrap_or("");
            if !animated.insert(key) || (tag != "path" && key == "d") {
                return Err(unsupported(
                    "Use at most one animation per supported attribute.",
                ));
            }
            attrs.insert(key, animation::sample(child, t, &mut clock)?);
        }
        if tag == "path" {
            if !attrs.contains_key("d") {
                return Err(invalid("Each path needs path data."));
            }
            drawn |= !parent.is_some_and(|p| p.has_tag_name("clipPath"));
            if attrs.remove("pathLength").is_some() {
                let length = svg::trim::measure(&attrs["d"])?;
                if length == 0. {
                    attrs.insert("stroke", "none".into());
                    attrs.remove("stroke-dasharray");
                    attrs.remove("stroke-dashoffset");
                } else {
                    for key in ["stroke-dasharray", "stroke-dashoffset"] {
                        if let Some(value) = attrs.get_mut(key) {
                            *value = value
                                .split_ascii_whitespace()
                                .map(|n| {
                                    let v = n
                                        .parse::<f64>()
                                        .map_err(|_| invalid("Invalid normalized dash."))?
                                        * length;
                                    if v.abs() > 1e30 {
                                        return Err(invalid(
                                            "Normalized dash exceeds length limits.",
                                        ));
                                    }
                                    Ok(v.to_string())
                                })
                                .collect::<Result<Vec<_>, _>>()?
                                .join(" ");
                        }
                    }
                }
            }
            if attrs
                .get("stroke-dasharray")
                .is_some_and(|v| v.starts_with("0 "))
            {
                attrs.insert("stroke", "none".into());
            }
        }
        write!(out, "<{tag}").unwrap();
        if node == root {
            write!(out, " xmlns=\"{NS}\"").unwrap();
        }
        for (key, value) in attrs {
            write!(out, " {key}=\"{value}\"").unwrap();
        }
        if tag == "path" {
            out.push_str("/>\n");
        } else {
            // A timeline can nest 128 tracks, each with up to 11 groups
            // for opacity, translation, pivot, rotation, scale and clipping.
            if stack.len() >= 1536 {
                return Err(unsupported("Flatten SVG groups deeper than 1536 levels."));
            }
            out.push_str(">\n");
            stack.push(node);
        }
    }
    for node in stack.into_iter().rev() {
        writeln!(out, "</{}>", node.tag_name().name()).unwrap();
    }
    if !drawn {
        return Err(invalid(
            "Supply at least one visible path outside clip definitions.",
        ));
    }
    Ok(out)
}
