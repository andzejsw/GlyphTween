//! Match a selector left to right on the original XML tree. Propagating
//! matches down the tree avoids backtracking over nested descendants.
use super::{Error, Node, Specificity, invalid, limit};

#[derive(Default)]
pub(super) struct Budget {
    work: usize,
    scanned: usize,
}

impl Budget {
    pub(super) fn charge(&mut self, units: usize) -> Result<(), Error> {
        self.work += units;
        if self.work > 4_000_000 {
            return Err(limit());
        }
        Ok(())
    }

    fn attribute<'a>(&mut self, node: Node<'a, '_>, key: &str) -> Result<&'a str, Error> {
        self.charge(node.attributes().len())?;
        let value = node.attribute(key).unwrap_or("");
        self.scanned += value.len();
        if self.scanned > 64 * 1024 * 1024 {
            return Err(limit());
        }
        Ok(value)
    }
}

fn unsupported() -> Error {
    Error::unsupported(
        "UNSUPPORTED_SELECTOR",
        "Use element, *, .class and #id selectors, whitespace or > between them, and commas for lists.",
    )
}

fn name<'a>(rest: &mut &'a str) -> Result<&'a str, Error> {
    let length = rest
        .bytes()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-') || !c.is_ascii())
        .count();
    let (token, tail) = rest.split_at(length);
    if token.is_empty()
        || token == "-"
        || token
            .strip_prefix('-')
            .unwrap_or(token)
            .starts_with(|c: char| c.is_ascii_digit())
    {
        return Err(unsupported());
    }
    *rest = tail;
    Ok(token)
}

#[derive(Default)]
struct Compound<'a> {
    tag: Option<&'a str>,
    ids: Vec<&'a str>,
    classes: Vec<&'a str>,
}

impl<'a> Compound<'a> {
    fn parse(rest: &mut &'a str, specificity: &mut Specificity) -> Result<Self, Error> {
        let mut part = Self::default();
        if let Some(tail) = rest.strip_prefix('*') {
            *rest = tail;
        } else if !rest.starts_with(['.', '#']) {
            part.tag = Some(name(rest)?);
            specificity[2] += 1;
        }
        while rest.starts_with(['.', '#']) {
            let id = rest.starts_with('#');
            *rest = &rest[1..];
            if id {
                part.ids.push(name(rest)?);
                specificity[0] += 1;
            } else {
                part.classes.push(name(rest)?);
                specificity[1] += 1;
            }
        }
        Ok(part)
    }

    fn matches(&self, node: Node<'_, '_>, budget: &mut Budget) -> Result<bool, Error> {
        if self.tag.is_some_and(|tag| !node.has_tag_name(tag)) {
            return Ok(false);
        }
        for id in &self.ids {
            if budget.attribute(node, "id")? != *id {
                return Ok(false);
            }
        }
        for class in &self.classes {
            if !budget
                .attribute(node, "class")?
                .split_ascii_whitespace()
                .any(|v| v == *class)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

pub(super) fn select(
    root: Node<'_, '_>,
    selector: &str,
    budget: &mut Budget,
) -> Result<(Specificity, Vec<bool>), Error> {
    let mut rest = selector.trim_ascii();
    if rest.is_empty() {
        return Err(invalid());
    }
    if rest.len() > 1024 {
        return Err(limit());
    }
    let mut specificity = [0; 3];
    let mut matched = vec![false; root.document().descendants().len()];
    let mut first = true;
    let mut descendant = false;
    loop {
        let part = Compound::parse(&mut rest, &mut specificity)?;
        budget.charge(matched.len())?;
        let elements = root.descendants().filter(Node::is_element);
        let parent = |n: Node<'_, '_>| n.parent().unwrap().id().get_usize();
        if descendant {
            for node in elements.clone() {
                if matched[parent(node)] {
                    matched[node.id().get_usize()] = true;
                }
            }
        }
        // Children read their parent's previous match before it is replaced.
        for node in elements.rev() {
            matched[node.id().get_usize()] =
                (first || matched[parent(node)]) && part.matches(node, budget)?;
        }
        if rest.is_empty() {
            return Ok((specificity, matched));
        }
        first = false;
        let trimmed = rest.trim_ascii_start();
        if let Some(tail) = trimmed.strip_prefix('>') {
            descendant = false;
            rest = tail.trim_ascii_start();
        } else if trimmed.len() < rest.len() {
            descendant = true;
            rest = trimmed;
        } else {
            return Err(unsupported());
        }
    }
}
