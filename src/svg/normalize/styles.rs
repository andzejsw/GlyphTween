//! Resolve local CSS once per source element, before expanding any `<use>`.
//! Keep inherited values out of the cascade so each instance inherits anew.
mod selectors;

use super::{Error, Node, Style, artwork, property};
use std::borrow::Cow;

const MAX_CSS: usize = 256 * 1024;
const MAX_DECLARATIONS: usize = 8192;
const MAX_SELECTORS: usize = 1024;

fn limit() -> Error {
    Error::unsupported(
        "STYLE_LIMIT",
        "Simplify CSS to 256 KiB, 1024 selectors and 8192 declarations. Reduce selector complexity or the number of matching elements.",
    )
}

fn invalid() -> Error {
    Error::invalid(
        "INVALID_STYLE",
        "Check CSS braces, selectors and name: value pairs in style declarations.",
    )
}

fn unsupported() -> Error {
    Error::unsupported(
        "UNSUPPORTED_STYLE",
        "Use local SVG paint rules without at-rules, escapes, conditional styles or external resources.",
    )
}

struct Declaration {
    name: String,
    value: String,
    important: bool,
}

// Inline declarations outrank any supported selector of equal importance.
type Specificity = [u16; 3];
const INLINE: Specificity = [u16::MAX, 0, 0];

struct Winner {
    index: usize,
    rank: (bool, Specificity),
}

pub(super) struct Cascade {
    pub(super) layered: bool,
    declarations: Vec<Declaration>,
    winners: Vec<Vec<Winner>>,
}

impl Cascade {
    pub(super) fn resolve(root: Node<'_, '_>, layered: bool) -> Result<Self, Error> {
        let mut result = Self {
            layered,
            declarations: Vec::new(),
            winners: Vec::new(),
        };
        let mut bytes = MAX_CSS;
        let mut selectors = MAX_SELECTORS;
        let mut work = selectors::Budget::default();
        for node in root.descendants().filter(Node::is_element) {
            let sheet = node.has_tag_name("style");
            let attr = node.attribute("style");
            if !sheet && attr.is_none() {
                continue;
            }
            if result.winners.is_empty() {
                result
                    .winners
                    .resize_with(root.document().descendants().len(), Vec::new);
            }
            if sheet {
                let css = sheet_text(node, &mut bytes)?;
                let css = comments(&css)?;
                let mut rest = css.trim_ascii();
                while !rest.is_empty() {
                    if rest.starts_with('@') {
                        return Err(unsupported());
                    }
                    let (list, body) = rest.split_once('{').ok_or_else(invalid)?;
                    let (body, next) = body.split_once('}').ok_or_else(invalid)?;
                    let declarations = result.parse_declarations(body)?;
                    for selector in list.split(',') {
                        selectors = selectors.checked_sub(1).ok_or_else(limit)?;
                        let (specificity, matched) = selectors::select(root, selector, &mut work)?;
                        for (index, yes) in matched.into_iter().enumerate() {
                            if yes {
                                work.charge(declarations.len())?;
                                result.offer(index, declarations.clone(), specificity);
                            }
                        }
                    }
                    rest = next.trim_ascii_start();
                }
            } else if let Some(css) = attr {
                bytes = bytes.checked_sub(css.len()).ok_or_else(limit)?;
                let declarations = result.parse_declarations(&comments(css)?)?;
                result.offer(node.id().get_usize(), declarations, INLINE);
            }
        }
        Ok(result)
    }

    fn parse_declarations(&mut self, body: &str) -> Result<std::ops::Range<usize>, Error> {
        let start = self.declarations.len();
        if body.contains(['{', '}']) {
            return Err(invalid());
        }
        for pair in body
            .split(';')
            .map(str::trim_ascii)
            .filter(|s| !s.is_empty())
        {
            let (name, value) = pair.split_once(':').ok_or_else(invalid)?;
            let name = name.trim_ascii();
            let (value, important) = match value.split_once('!') {
                Some((v, flag)) if flag.trim_ascii().eq_ignore_ascii_case("important") => (v, true),
                Some(_) => return Err(invalid()),
                None => (value, false),
            };
            let value = value.trim_ascii();
            if name.is_empty() || value.is_empty() {
                return Err(invalid());
            }
            if self.declarations.len() >= MAX_DECLARATIONS || name.len() > 64 || value.len() > 512 {
                return Err(limit());
            }
            let name = name.to_ascii_lowercase();
            let value = if name == "clip-path"
                && value
                    .get(..4)
                    .is_some_and(|s| s.eq_ignore_ascii_case("url("))
            {
                // Only the function name is case insensitive, not the fragment ID.
                format!("url({}", &value[4..])
            } else {
                value.to_ascii_lowercase()
            };
            // Validate even unmatched and overridden declarations. The only
            // generated attributes come from the normal SVG property parser.
            apply(
                &mut Style::new(),
                &Style::new(),
                &name,
                &value,
                self.layered,
            )?;
            self.declarations.push(Declaration {
                name,
                value,
                important,
            });
        }
        Ok(start..self.declarations.len())
    }

    fn offer(
        &mut self,
        node: usize,
        declarations: std::ops::Range<usize>,
        specificity: Specificity,
    ) {
        let winners = &mut self.winners[node];
        for index in declarations {
            let declaration = &self.declarations[index];
            let rank = (declaration.important, specificity);
            // Equal ranks are resolved by source order, including repeated
            // declarations within the same block.
            if let Some(old) = winners
                .iter_mut()
                .find(|w| self.declarations[w.index].name == declaration.name)
            {
                if rank >= old.rank {
                    *old = Winner { index, rank };
                }
            } else {
                winners.push(Winner { index, rank });
            }
        }
    }

    fn declarations(&self, node: Node<'_, '_>) -> impl Iterator<Item = &Declaration> {
        self.winners
            .get(node.id().get_usize())
            .into_iter()
            .flatten()
            .map(|w| &self.declarations[w.index])
    }

    pub(super) fn apply_winners(
        &self,
        node: Node<'_, '_>,
        style: &mut Style,
        parent: &Style,
    ) -> Result<(), Error> {
        for declaration in self.declarations(node) {
            apply(
                style,
                parent,
                &declaration.name,
                &declaration.value,
                self.layered,
            )?;
        }
        Ok(())
    }

    // Clip geometry inherits only clip-rule from the definition's ancestors.
    // The paint and clipping at the reference site do not affect the rule.
    pub(super) fn clip_inherited(&self, clip: Node<'_, '_>) -> Style {
        for node in clip.ancestors().skip(1).filter(Node::is_element) {
            let rule = self
                .declarations(node)
                .find(|d| d.name == "clip-rule")
                .map(|d| d.value.as_str())
                .or_else(|| node.attribute("clip-rule").map(str::trim));
            match rule {
                Some("evenodd") => return Style::from([("clip-rule", "evenodd".to_owned())]),
                Some("nonzero" | "initial") => break,
                _ => {}
            }
        }
        Style::new()
    }
}

fn sheet_text(node: Node<'_, '_>, bytes: &mut usize) -> Result<String, Error> {
    if node.tag_name().namespace() != node.document().root_element().tag_name().namespace()
        || node.children().any(|n| n.is_element())
    {
        return Err(unsupported());
    }
    for attr in node.attributes() {
        let value = attr.value().trim_ascii();
        if attr.namespace().is_some()
            || !match attr.name() {
                "id" | "class" => true,
                "type" => value.eq_ignore_ascii_case("text/css"),
                "media" => value.eq_ignore_ascii_case("all"),
                _ => false,
            }
        {
            return Err(unsupported());
        }
    }
    let mut css = String::new();
    for text in node
        .children()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
    {
        *bytes = bytes.checked_sub(text.len()).ok_or_else(limit)?;
        css.push_str(text);
    }
    Ok(css)
}

fn comments(css: &str) -> Result<Cow<'_, str>, Error> {
    if css.contains('\\') {
        return Err(unsupported());
    }
    if !css.contains("/*") {
        return Ok(Cow::Borrowed(css));
    }
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some((before, comment)) = rest.split_once("/*") {
        out.push_str(before);
        let (_, after) = comment.split_once("*/").ok_or_else(invalid)?;
        // A comment separates tokens without introducing a descendant
        // combinator. Reject ambiguous splits inside names and values.
        if out.ends_with(|c: char| !c.is_ascii_whitespace() && !"{:;,>!".contains(c))
            && after.starts_with(|c: char| !c.is_ascii_whitespace() && !".#{:;,>}!".contains(c))
        {
            return Err(unsupported());
        }
        rest = after;
    }
    out.push_str(rest);
    Ok(Cow::Owned(out))
}

pub(super) fn apply(
    style: &mut Style,
    parent: &Style,
    key: &str,
    value: &str,
    layered: bool,
) -> Result<(), Error> {
    if matches!(value, "inherit" | "initial" | "unset") {
        const PAINT: &[&str] = &[
            "color",
            "fill",
            "fill-opacity",
            "fill-rule",
            "stroke",
            "stroke-width",
            "stroke-miterlimit",
            "stroke-opacity",
            "stroke-linecap",
            "stroke-linejoin",
        ];
        let inherited_key = PAINT
            .iter()
            .copied()
            .find(|&k| k == key)
            .or_else(|| (layered && key == "clip-rule").then_some("clip-rule"));
        if let Some(name) = inherited_key {
            style.remove(name);
            if value == "initial" && name == "color" {
                style.insert(name, "#000000".into());
            } else if value != "initial"
                && let Some(v) = parent.get(name)
            {
                style.insert(name, v.clone());
            }
            return Ok(());
        }
        if value != "inherit" && (key == "opacity" || (layered && key == "clip-path")) {
            style.remove(key);
            return Ok(());
        }
    }
    match key {
        "clip-path" if layered => {
            if value != "none" {
                artwork::clip_id(value)?;
            }
            style.insert("clip-path", value.into());
        }
        "clip-rule" if layered && matches!(value, "evenodd" | "nonzero") => {
            style.insert("clip-rule", value.into());
        }
        "color" => {
            let color = super::super::paint(value)
                .filter(|v| v != "none")
                .ok_or_else(|| {
                    Error::unsupported("UNSUPPORTED_ATTRIBUTE", "Use a solid SVG color.")
                })?;
            if color == "currentColor" {
                style.remove("color");
                if let Some(v) = parent.get("color") {
                    style.insert("color", v.clone());
                }
            } else {
                style.insert("color", color);
            }
        }
        _ => return property(style, "path", key, value),
    }
    Ok(())
}
