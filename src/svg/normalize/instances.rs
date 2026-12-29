//! Resolve same-document references without copying XML or loading resources.
use super::{Error, Style, presentation};
use roxmltree::Node;
use std::collections::BTreeMap;

pub(super) const XLINK: &str = "http://www.w3.org/1999/xlink";

pub(super) struct Instances<'a, 'input> {
    targets: Vec<Option<Node<'a, 'input>>>,
    visits: usize,
    bytes: usize,
}

impl<'a, 'input> Instances<'a, 'input> {
    pub(super) fn resolve(root: Node<'a, 'input>) -> Result<Self, Error> {
        let mut ids = BTreeMap::new();
        let elements = root.descendants().filter(Node::is_element);
        for node in elements.clone() {
            if let Some(id) = node.attribute("id")
                && ids.insert(id, node).is_some()
            {
                return Err(Error::invalid(
                    "DUPLICATE_ID",
                    "Give each SVG element a unique id.",
                ));
            }
        }
        let mut targets = vec![None; root.document().descendants().len()];
        for node in elements.clone() {
            if !node.has_tag_name("use") {
                continue;
            }
            // roxmltree's attribute("href") matches any namespace.
            let mut links = node
                .attributes()
                .filter(|a| a.name() == "href" && matches!(a.namespace(), None | Some(XLINK)));
            let href = match (links.next(), links.next()) {
                (Some(a), None) => a.value().trim(),
                _ => {
                    return Err(Error::invalid(
                        "INVALID_USE",
                        "Supply exactly one href or xlink:href on each <use>.",
                    ));
                }
            };
            let id = href
                .strip_prefix('#')
                .filter(|s| {
                    !s.is_empty() && !s.contains(['#', '%']) && !s.contains(char::is_whitespace)
                })
                .ok_or_else(|| {
                    Error::unsupported("UNSUPPORTED_REFERENCE", "Use a plain local #id reference.")
                })?;
            let target = *ids.get(id).ok_or_else(|| {
                Error::invalid(
                    "UNKNOWN_REFERENCE",
                    "Reference an existing SVG element by id.",
                )
            })?;
            if matches!(target.tag_name().name(), "svg" | "defs" | "title" | "desc") {
                return Err(Error::unsupported(
                    "UNSUPPORTED_REFERENCE",
                    "Reference a shape, group or another local <use>.",
                ));
            }
            targets[node.id().get_usize()] = Some(target);
        }

        // Check every definition, including unused ones. A defs subtree is not
        // part of its parent's drawing, so start a separate walk for each one.
        let mut marks = vec![Mark::New; targets.len()];
        for node in elements.filter(|n| *n == root || n.has_tag_name("defs")) {
            check(node, &targets, &mut marks, 0, node != root)?;
        }
        Ok(Self {
            targets,
            visits: 0,
            bytes: 0,
        })
    }

    pub(super) fn target(
        &mut self,
        node: Node<'a, 'input>,
    ) -> Result<Option<Node<'a, 'input>>, Error> {
        // Empty groups consume no path or command budget. Charge visits too,
        // and bound repeated parsing of long transforms, styles and path data.
        self.visits += 1;
        let target = self.targets[node.id().get_usize()];
        if let Some(t) = target {
            self.bytes += t.range().len();
        }
        if self.visits > 16_384 || self.bytes > 16 * 1024 * 1024 {
            return Err(Error::unsupported(
                "USE_EXPANSION_LIMIT",
                "Reduce repeated elements to at most 16384 nodes and 16 MiB of referenced SVG.",
            ));
        }
        Ok(target)
    }
}

#[derive(Clone, Copy)]
enum Mark {
    New,
    Active,
    Done,
}

pub(super) fn check_depth(depth: usize) -> Result<(), Error> {
    if depth > 64 {
        return Err(Error::unsupported(
            "GROUP_DEPTH",
            "Flatten nested groups and references to at most 64 levels.",
        ));
    }
    Ok(())
}

fn check<'a, 'input>(
    node: Node<'a, 'input>,
    targets: &[Option<Node<'a, 'input>>],
    marks: &mut [Mark],
    depth: usize,
    hidden: bool,
) -> Result<(), Error> {
    let index = node.id().get_usize();
    match marks[index] {
        Mark::Done => return Ok(()),
        Mark::Active => {
            return Err(Error::invalid(
                "CYCLIC_REFERENCE",
                "Break the circular <use> reference.",
            ));
        }
        Mark::New => marks[index] = Mark::Active,
    }
    check_depth(depth)?;
    let tag = node.tag_name().name();
    if node != node.document().root_element()
        && !matches!(
            tag,
            "defs"
                | "g"
                | "title"
                | "desc"
                | "use"
                | "path"
                | "rect"
                | "circle"
                | "ellipse"
                | "line"
                | "polygon"
                | "polyline"
        )
    {
        return Err(Error::unsupported(
            "UNSUPPORTED_ELEMENT",
            format!("Convert <{tag}> to paths or basic SVG shapes."),
        ));
    }
    // Visible nodes will be validated with their actual inherited style.
    if hidden || matches!(tag, "title" | "desc") {
        presentation(node, &Style::new())?;
    }
    for child in node.children().filter(Node::is_element) {
        if !matches!(tag, "svg" | "g" | "defs") {
            return Err(Error::unsupported(
                "UNSUPPORTED_ELEMENT",
                "Remove nested elements within shapes or <use>.",
            ));
        }
        if !child.has_tag_name("defs") {
            check(child, targets, marks, depth + 1, hidden)?;
        }
    }
    if let Some(target) = targets[index] {
        check(target, targets, marks, depth + 1, hidden)?;
    }
    marks[index] = Mark::Done;
    Ok(())
}
