//! A deliberately small SVG subset. Never copy untrusted XML into an export.

mod correspond;
mod geometry;
mod guidance;
pub(crate) use guidance::{Guidance, States};
pub(crate) mod morph;
mod normalize;
mod overlap;
pub(crate) mod path_ops;
pub(crate) mod pose;
mod reconcile;
mod repair;
pub(crate) use reconcile::reconcile;
pub(crate) mod retry;
mod shapes;
pub mod timeline;
pub(crate) mod trim;
pub(crate) use geometry::{edit_ops, edit_rules, edit_schema, separate_layers};
pub use normalize::Icon;
#[cfg(test)]
mod tests;

use crate::Error;
use geometry::Geometry;
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::BTreeMap;
use std::fmt::Write;

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const MAX_PATHS: usize = 1024;
pub(crate) fn sample_d(a: &str, b: &str, t: f64) -> Result<String, Error> {
    let a = Geometry::parse(a, &mut 0)?;
    let b = Geometry::parse(b, &mut 0)?;
    a.check(&b)?;
    Ok(a.sample(&b, t))
}
type Style = BTreeMap<&'static str, String>;

#[derive(Clone)]
struct Path {
    style: Style,
    data: Geometry,
}

#[derive(Clone)]
struct Tween {
    style: Style,
    from: Geometry,
    to: Geometry,
}

#[derive(Clone)]
pub struct Pair {
    view_box: [f64; 4],
    paths: Vec<Tween>,
}

/// Parsed geometry only. Timing, validation and export run on every request.
#[derive(Default)]
pub(crate) struct PairCache(std::cell::RefCell<std::collections::VecDeque<ParsedPair>>);

struct ParsedPair {
    from: String,
    to: String,
    pair: Pair,
    used: std::time::Instant,
}

impl PairCache {
    fn parse(&self, from: &str, to: &str) -> Result<Pair, Error> {
        // Bound both the source text and the expanded geometry. Larger pairs
        // use the ordinary parser without copying or retaining anything.
        if from.len() + to.len() > 8192 {
            return Pair::parse(from, to);
        }
        let now = std::time::Instant::now();
        let mut entries = self.0.borrow_mut();
        entries.retain(|p| now.duration_since(p.used).as_secs() < 900);
        if let Some(hit) = entries.iter_mut().find(|p| p.from == from && p.to == to) {
            hit.used = now;
            return Ok(hit.pair.clone());
        }
        let pair = Pair::parse(from, to)?;
        if pair.paths.len() <= 16
            && pair.paths.iter().map(|p| p.from.stats().0).sum::<usize>() <= 256
            && pair
                .paths
                .iter()
                .flat_map(|p| p.style.values())
                .map(String::len)
                .sum::<usize>()
                <= 8192
        {
            if entries.len() == 8 {
                entries.pop_front();
            }
            entries.push_back(ParsedPair {
                from: from.into(),
                to: to.into(),
                pair: pair.clone(),
                used: now,
            });
        }
        Ok(pair)
    }
}

impl Pair {
    pub fn parse(from: &str, to: &str) -> Result<Self, Error> {
        Self::parse_interval(from, to, None)
    }

    // Adjacent timeline intervals share a key. Its validated endpoint can
    // be reused directly. Holds also share their left and right geometry.
    fn parse_interval(from: &str, to: &str, previous: Option<&Self>) -> Result<Self, Error> {
        let (view_box, left) = if let Some(prev) = previous {
            (
                prev.view_box,
                prev.paths
                    .iter()
                    .map(|p| Path {
                        style: p.style.clone(),
                        data: p.to.clone(),
                    })
                    .collect(),
            )
        } else {
            parse_svg(from).map_err(|e| e.side("from"))?
        };
        let (other, right) = if to == from {
            (view_box, left.clone())
        } else {
            parse_svg(to).map_err(|e| e.side("to"))?
        };
        if view_box != other {
            return Err(Error::unsupported(
                "VIEWBOX_MISMATCH",
                format!(
                    "Use the same viewBox for both icons. Found {view_box:?} versus {other:?}."
                ),
            ));
        }
        Self::from_paths(view_box, left, right)
    }

    fn from_paths(view_box: [f64; 4], left: Vec<Path>, right: Vec<Path>) -> Result<Self, Error> {
        if left.len() != right.len() {
            return Err(Error::unsupported("PATH_COUNT_MISMATCH",
                format!("Found {} versus {} paths. Supply one target path per source path in document order.", left.len(), right.len()))
                .counts(left.len(), right.len()));
        }
        let mut paths = Vec::with_capacity(left.len());
        for (i, (a, b)) in left.into_iter().zip(right).enumerate() {
            a.data.check(&b.data).map_err(|e| e.at_path(i + 1))?;
            if let Some(key) = a
                .style
                .keys()
                .chain(b.style.keys())
                .find(|key| a.style.get(*key) != b.style.get(*key))
            {
                return Err(Error::unsupported(
                    "STYLE_MISMATCH",
                    format!(
                        "Use identical {key} values in strict mode. To animate paint changes, use morph or animate --auto."
                    ),
                )
                .at_path(i + 1));
            }
            paths.push(Tween {
                style: a.style,
                from: a.data,
                to: b.data,
            });
        }
        Ok(Self { view_box, paths })
    }

    pub fn path_count(&self) -> usize {
        self.paths.len()
    }

    pub fn frame(&self, t: f64) -> String {
        self.render(t, None)
    }

    pub fn animate(&self, duration_ms: u32) -> String {
        self.render(0.0, Some(duration_ms))
    }

    fn render(&self, t: f64, duration_ms: Option<u32>) -> String {
        let mut out = header(self.view_box);
        for path in &self.paths {
            let d = path.from.sample(&path.to, t);
            write_path(&mut out, &d, &path.style);
            if let Some(ms) = duration_ms {
                let to = path.from.sample(&path.to, 1.0);
                writeln!(out, ">\n    <animate attributeName=\"d\" from=\"{d}\" to=\"{to}\" dur=\"{ms}ms\" calcMode=\"linear\" fill=\"freeze\"/>\n  </path>").unwrap();
            } else {
                out.push_str("/>\n");
            }
        }
        out.push_str("</svg>\n");
        out
    }
}

fn header(viewport: [f64; 4]) -> String {
    let mut out = String::with_capacity(256);
    write!(out, "<svg xmlns=\"{SVG_NS}\" viewBox=\"").unwrap();
    for (i, &v) in viewport.iter().enumerate() {
        if i != 0 {
            out.push(' ');
        }
        number(&mut out, v);
    }
    out.push_str("\">\n");
    out
}

fn write_path(out: &mut String, d: &str, style: &Style) {
    write!(out, "  <path d=\"{d}\"").unwrap();
    for (key, value) in style {
        write!(out, " {key}=\"{value}\"").unwrap();
    }
}

fn valid_number(value: f64) -> bool {
    value.abs() <= 1e12
}

fn number(out: &mut String, value: f64) {
    if value == 0.0 {
        out.push('0');
    } else if valid_number(value) && (value as i64) as f64 == value {
        // Integer coordinates have identical decimal spelling throughout the
        // accepted range. Skip floating-point formatting for these common values.
        write!(out, "{}", value as i64).unwrap();
    } else if value.abs() < 1e-6 {
        write!(out, "{value:e}").unwrap();
    } else {
        write!(out, "{value}").unwrap();
    }
}

pub fn view_box(value: &str) -> Result<[f64; 4], Error> {
    let invalid = || {
        Error::invalid(
            "INVALID_VIEWBOX",
            "Provide a viewBox with four finite numbers, positive width and height, and magnitudes up to 1e12.",
        )
    };
    let mut box_values = [0.0; 4];
    let mut slots = box_values.iter_mut();
    for group in value.split(',') {
        if group.trim().is_empty() {
            return Err(invalid());
        }
        for token in group.split_ascii_whitespace() {
            let n = token.parse().map_err(|_| invalid())?;
            if !valid_number(n) {
                return Err(invalid());
            }
            *slots.next().ok_or_else(invalid)? = n;
        }
    }
    if slots.len() != 0 || box_values[2] <= 0.0 || box_values[3] <= 0.0 {
        return Err(invalid());
    }
    Ok(box_values)
}

pub(crate) fn xml(svg: &str) -> Result<Document<'_>, Error> {
    let options = ParsingOptions {
        nodes_limit: 8192,
        ..Default::default()
    };
    Document::parse_with_options(svg, options)
        .map_err(|e| Error::invalid("INVALID_XML", format!("Check the input XML. {e}")))
}

fn document(svg: &str) -> Result<Document<'_>, Error> {
    let doc = xml(svg)?;
    let root = doc.root_element();
    if !root.has_tag_name("svg") || !matches!(root.tag_name().namespace(), None | Some(SVG_NS)) {
        return Err(Error::invalid(
            "INVALID_SVG",
            "Provide a document rooted at <svg>.",
        ));
    }
    Ok(doc)
}

fn parse_svg(svg: &str) -> Result<([f64; 4], Vec<Path>), Error> {
    let doc = document(svg)?;
    let root = doc.root_element();
    if doc
        .descendants()
        .any(|n| n.is_pi() || (n.is_text() && !n.text().unwrap_or("").trim().is_empty()))
    {
        return Err(Error::unsupported(
            "UNSUPPORTED_CONTENT",
            "Remove text and XML processing instructions.",
        ));
    }
    let viewport = view_box(root.attribute("viewBox").unwrap_or(""))?;
    let inherited = style(root, Style::new())?;
    let mut paths = Vec::new();
    let mut count = 0;
    for child in root.children().filter(Node::is_element) {
        let index = paths.len() + 1;
        if !child.has_tag_name("path")
            || child.tag_name().namespace() != root.tag_name().namespace()
        {
            return Err(Error::unsupported(
                "UNSUPPORTED_ELEMENT",
                format!(
                    "Replace <{}> with direct <path> children of <svg>.",
                    child.tag_name().name()
                ),
            ));
        }
        if index > MAX_PATHS {
            return Err(Error::unsupported(
                "TOO_MANY_PATHS",
                format!("Use at most {MAX_PATHS} paths per icon."),
            ));
        }
        if child.children().any(|n| n.is_element()) {
            return Err(Error::unsupported(
                "UNSUPPORTED_ELEMENT",
                "Remove nested elements inside <path>.",
            )
            .at_path(index));
        }
        let style = style(child, inherited.clone()).map_err(|e| e.at_path(index))?;
        let data = Geometry::parse(child.attribute("d").unwrap_or(""), &mut count)
            .map_err(|e| e.at_path(index))?;
        paths.push(Path { style, data });
    }
    if paths.is_empty() {
        return Err(Error::invalid(
            "NO_PATHS",
            "Add at least one path to the SVG.",
        ));
    }
    Ok((viewport, paths))
}

// Only retain validated presentation attributes that differ from SVG defaults.
fn style(node: Node<'_, '_>, mut style: Style) -> Result<Style, Error> {
    let root = node.has_tag_name("svg");
    for attr in node.attributes() {
        let name = attr.name();
        let value = attr.value().trim();
        let unsupported = || {
            Error::unsupported(
                "UNSUPPORTED_ATTRIBUTE",
                format!(
                    "Remove or flatten the {name} attribute on <{}>.",
                    node.tag_name().name()
                ),
            )
        };
        if attr.namespace().is_some() {
            return Err(unsupported());
        }

        if matches!(name, "id")
            || (root && matches!(name, "viewBox" | "width" | "height"))
            || (!root && name == "d")
        {
            continue;
        }
        property(&mut style, node.tag_name().name(), name, value)?;
    }
    Ok(style)
}

fn property(style: &mut Style, tag: &str, name: &str, value: &str) -> Result<(), Error> {
    let unsupported = || {
        Error::unsupported(
            "UNSUPPORTED_ATTRIBUTE",
            format!("Remove or simplify the {name} property on <{tag}>."),
        )
    };
    let (key, default, canonical) = match name {
        "opacity" | "stroke-opacity" | "fill-opacity" => {
            let key = match name {
                "stroke-opacity" => "stroke-opacity",
                "fill-opacity" => "fill-opacity",
                _ if tag != "svg" && tag != "g" => "opacity",
                _ if value == "1" => return Ok(()),
                _ => return Err(unsupported()),
            };
            let n = value.parse::<f64>().map_err(|_| unsupported())?;
            if !(0.0..=1.0).contains(&n) {
                return Err(unsupported());
            }
            (key, "1", n.to_string())
        }
        "fill" => ("fill", "#000000", paint(value).ok_or_else(unsupported)?),
        "stroke" => ("stroke", "none", paint(value).ok_or_else(unsupported)?),
        "stroke-width" => {
            let width = value
                .strip_suffix("px")
                .unwrap_or(value)
                .parse::<f64>()
                .map_err(|_| unsupported())?;
            if !valid_number(width) || width < 0.0 {
                return Err(unsupported());
            }
            let mut normalized = String::new();
            number(&mut normalized, width);
            ("stroke-width", "1", normalized)
        }
        "stroke-miterlimit" => {
            let m = value.parse::<f64>().map_err(|_| unsupported())?;
            if !valid_number(m) || m < 1. {
                return Err(unsupported());
            }
            ("stroke-miterlimit", "4", m.to_string())
        }
        "stroke-linecap" if matches!(value, "butt" | "round" | "square") => {
            ("stroke-linecap", "butt", value.to_owned())
        }
        "stroke-linejoin" if matches!(value, "miter" | "round" | "bevel") => {
            ("stroke-linejoin", "miter", value.to_owned())
        }
        "fill-rule" if matches!(value, "nonzero" | "evenodd") => {
            ("fill-rule", "nonzero", value.to_owned())
        }
        _ => return Err(unsupported()),
    };
    if canonical == default {
        style.remove(key);
    } else {
        style.insert(key, canonical);
    }
    Ok(())
}

fn paint(value: &str) -> Option<String> {
    if value.eq_ignore_ascii_case("none") {
        return Some("none".to_owned());
    }
    if value.eq_ignore_ascii_case("currentColor") {
        return Some("currentColor".to_owned());
    }
    if !value.starts_with('#')
        && !value.starts_with("rgb(")
        && !value.starts_with("rgba(")
        && !value.bytes().all(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    let c = value.parse::<svgtypes::Color>().ok()?;
    let mut hex = format!("#{:02x}{:02x}{:02x}", c.red, c.green, c.blue);
    if c.alpha != 255 {
        write!(hex, "{:02x}", c.alpha).unwrap();
    }
    Some(hex)
}
