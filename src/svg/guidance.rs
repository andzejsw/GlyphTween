//! Hard constraints apply to one pair of normalized icons. Indices start at 1.
use super::{Error, MAX_PATHS};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Default)]
pub(crate) struct Guidance(Vec<Guide>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Guide {
    #[serde(default = "first")]
    path: usize,
    pub subpaths: Option<Vec<usize>>,
    #[serde(default)]
    pub pins: Vec<[usize; 3]>,
}
fn first() -> usize {
    1
}
fn invalid(hint: impl Into<String>) -> Error {
    Error::invalid("INVALID_ALIGNMENT", hint)
}

impl Guidance {
    pub fn parse(input: Option<&Value>) -> Result<Self, Error> {
        let Some(value) = input else {
            return Ok(Self::default());
        };
        let items = value
            .as_array()
            .filter(|v| !v.is_empty() && v.len() <= MAX_PATHS)
            .ok_or_else(|| invalid("Supply a nonempty array of path alignment rules."))?;
        let mut rules = Vec::new();
        let mut seen = [false; MAX_PATHS];
        for (i, item) in items.iter().enumerate() {
            let rule = Guide::deserialize(item)
                .map_err(|e| invalid(format!("Alignment rule {}. {e}", i + 1)))?;
            if !(1..=MAX_PATHS).contains(&rule.path)
                || std::mem::replace(&mut seen[rule.path - 1], true)
            {
                return Err(invalid(
                    "Use one rule for each selected path, numbered from 1.",
                ));
            }
            if rule.subpaths.is_none() && rule.pins.is_empty() {
                return Err(
                    invalid("Set subpaths, pins or both on each alignment rule.")
                        .at_path(rule.path),
                );
            }
            if item.get("subpaths").is_some()
                && rule
                    .subpaths
                    .as_ref()
                    .is_none_or(|v| v.is_empty() || v.len() > 128)
            {
                return Err(Error::invalid(
                    "INVALID_SUBPATH_MAP",
                    "Provide a target permutation of 1 to 128 subpaths.",
                )
                .at_path(rule.path));
            }
            if item.get("pins").is_some() && !(1..=16384).contains(&rule.pins.len()) {
                return Err(
                    Error::invalid("INVALID_PIN", "Supply 1 to 16384 anchor triples.")
                        .at_path(rule.path),
                );
            }
            rules.push(rule);
        }
        Ok(Self(rules))
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(super) fn check(&self, count: usize) -> Result<(), Error> {
        if let Some(rule) = self.0.iter().find(|r| r.path > count) {
            return Err(
                invalid(format!("Select a source path from 1 through {count}.")).at_path(rule.path),
            );
        }
        Ok(())
    }
    pub(super) fn get(&self, path: usize) -> Option<&Guide> {
        self.0.iter().find(|r| r.path == path)
    }
    pub fn schema() -> Value {
        let index = json!({"type":"integer","minimum":1});
        json!({"type":"array","minItems":1,"maxItems":MAX_PATHS,"items":{
            "type":"object","additionalProperties":false,
            "anyOf":[{"required":["subpaths"]},{"required":["pins"]}],
            "properties":{"path":index,
                "subpaths":{"type":"array","minItems":1,"maxItems":128,"uniqueItems":true,"items":index},
                "pins":{"type":"array","minItems":1,"maxItems":16384,"items":{"type":"array","minItems":3,"maxItems":3,"items":index}}
            }
        }})
    }
}
