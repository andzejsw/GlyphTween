//! Hard constraints refer to the first normalized icon. Indices start at 1.
use super::{Error, MAX_PATHS};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct Guidance(Vec<Guide>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Guide {
    // Repeated keys can contribute rules for different paths. Retain the
    // input that supplied each rule for diagnostics after coalescing.
    #[serde(skip)]
    pub input: usize,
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
            let error =
                invalid(format!("Select a source path from 1 through {count}.")).at_path(rule.path);
            return Err(if rule.input == 0 {
                error
            } else {
                at_input(rule.input, error)
            });
        }
        Ok(())
    }
    pub(super) fn get(&self, path: usize) -> Option<&Guide> {
        self.0.iter().find(|r| r.path == path)
    }
    pub fn schema() -> Value {
        let mut schema: Value = serde_json::from_str(r#"{"type":"array","minItems":1,"items":{
            "type":"object","additionalProperties":false,
            "anyOf":[{"required":["subpaths"]},{"required":["pins"]}],
            "properties":{"path":{"type":"integer","minimum":1},
                "subpaths":{"type":"array","minItems":1,"maxItems":128,"uniqueItems":true,"items":{"type":"integer","minimum":1}},
                "pins":{"type":"array","minItems":1,"maxItems":16384,"items":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"integer","minimum":1}}}
            }
        }}"#).expect("built-in alignment schema");
        schema["maxItems"] = MAX_PATHS.into();
        schema
    }
}

pub(super) fn at_input(input: usize, mut error: Error) -> Error {
    error.hint = format!("Input {input}. {}", error.hint);
    error
}

/// One rule set per key. A repeat reuses the first occurrence's track slots.
#[derive(Default)]
pub(super) struct State {
    pub input: usize,
    pub map: Option<Vec<usize>>,
    pub align: Guidance,
    pub repeat: Option<usize>,
}

pub(crate) struct States(Vec<State>);

impl States {
    pub fn parse(value: Option<&Value>, count: usize) -> Result<Self, Error> {
        let mut states: Vec<_> = (1..=count)
            .map(|input| State {
                input,
                ..State::default()
            })
            .collect();
        let Some(value) = value else {
            return Ok(Self(states));
        };
        let rules = value
            .as_array()
            .filter(|v| !v.is_empty() && v.len() <= 255)
            .ok_or_else(|| invalid("Supply 1 to 255 state rules with input and map or align."))?;
        for (i, rule) in rules.iter().enumerate() {
            let input = rule
                .get("input")
                .and_then(Value::as_u64)
                .filter(|&n| (2..=count as u64).contains(&n))
                .ok_or_else(|| {
                    invalid(format!(
                        "State rule {}. Choose an input from 2 through {count}.",
                        i + 1
                    ))
                })? as usize;
            let state = &mut states[input - 1];
            let at = |e| at_input(input, e);
            if state.map.is_some() || !state.align.is_empty() {
                return Err(at(invalid(
                    "Combine all rules for this input into one entry.",
                )));
            }
            if rule
                .as_object()
                .unwrap()
                .keys()
                .any(|k| !matches!(k.as_str(), "input" | "map" | "align"))
                || (rule.get("map").is_none() && rule.get("align").is_none())
            {
                return Err(at(invalid(
                    "Provide input and at least one of map and align. Remove unknown fields.",
                )));
            }
            if let Some(value) = rule.get("map") {
                let map = Vec::<usize>::deserialize(value)
                    .ok()
                    .filter(|v| (1..=128).contains(&v.len()))
                    .ok_or_else(|| {
                        at(Error::invalid(
                            "INVALID_MAP",
                            "List 1 to 128 target path numbers in source order.",
                        ))
                    })?;
                let mut seen = [false; 128];
                for (j, &target) in map.iter().enumerate() {
                    if !(1..=map.len()).contains(&target)
                        || std::mem::replace(&mut seen[target - 1], true)
                    {
                        return Err(at(Error::invalid(
                            "INVALID_MAP",
                            "List each target path exactly once, starting at 1.",
                        )
                        .at_path(j + 1)));
                    }
                }
                state.map = Some(map);
            }
            state.align = Guidance::parse(rule.get("align")).map_err(at)?;
            for guide in &mut state.align.0 {
                guide.input = input;
            }
        }
        Ok(Self(states))
    }

    pub fn schema() -> Value {
        serde_json::from_str(
            r##"{"type":"array","minItems":1,"maxItems":255,"items":{
            "type":"object","additionalProperties":false,"required":["input"],
            "anyOf":[{"required":["map"]},{"required":["align"]}],
            "properties":{
                "input":{"type":"integer","minimum":2,"maximum":256},
                "map":{"type":"array","minItems":1,"maxItems":128,"uniqueItems":true,
                    "items":{"type":"integer","minimum":1,"maximum":128}},
                "align":{"$ref":"#/$defs/align"}
            }
        }}"##,
        )
        .expect("built-in states schema")
    }

    // Merge constraints before matching, so a pin on the second key of a hold
    // also applies to the first. Keep every time slot in the resulting project.
    pub(super) fn resolve(mut self, frames: &[String]) -> Result<Vec<State>, Error> {
        if self.0.iter().all(|s| s.map.is_none() && s.align.is_empty()) {
            return Ok(self.0);
        }
        let mut first = BTreeMap::new();
        for (i, frame) in frames.iter().enumerate() {
            let original = *first.entry(frame).or_insert(i);
            if original == i {
                continue;
            }
            let (before, tail) = self.0.split_at_mut(i);
            let state = &mut tail[0];
            state.repeat = Some(original);
            if original == 0 {
                state.check_identity()?;
            } else {
                before[original]
                    .merge(state)
                    .map_err(|e| at_input(i + 1, e))?;
            }
        }
        Ok(self.0)
    }
}

impl State {
    fn check_identity(&self) -> Result<(), Error> {
        let at = |e| at_input(self.input, e);
        if self
            .map
            .as_ref()
            .is_some_and(|v| v.iter().copied().ne(1..=v.len()))
        {
            return Err(at(Error::invalid(
                "INVALID_MAP",
                "Keep input 1's path order when repeating it.",
            )));
        }
        for rule in &self.align.0 {
            if rule
                .subpaths
                .as_ref()
                .is_some_and(|v| v.iter().copied().ne(1..=v.len()))
            {
                return Err(at(Error::invalid(
                    "INVALID_SUBPATH_MAP",
                    "Keep input 1's subpath order when repeating it.",
                )
                .at_path(rule.path)));
            }
            if let Some(&[s, x, y]) = rule.pins.iter().find(|[_, x, y]| x != y) {
                return Err(at(Error::invalid(
                    "INVALID_PIN",
                    format!("Subpath {s}, source point {x} to target point {y}. Pin each point to itself when repeating input 1."),
                ).at_path(rule.path)));
            }
        }
        Ok(())
    }

    fn merge(&mut self, other: &mut State) -> Result<(), Error> {
        if let Some(map) = other.map.take() {
            if self.map.as_ref().is_some_and(|prev| prev != &map) {
                return Err(Error::invalid(
                    "INVALID_MAP",
                    "Use the same path order on repeated inputs.",
                ));
            }
            self.map = Some(map);
            self.input = other.input;
        }
        for mut rule in other.align.0.drain(..) {
            let Some(prev) = self.align.0.iter_mut().find(|r| r.path == rule.path) else {
                self.align.0.push(rule);
                continue;
            };
            if let Some(order) = rule.subpaths.take() {
                if prev.subpaths.as_ref().is_some_and(|v| v != &order) {
                    return Err(Error::invalid(
                        "INVALID_SUBPATH_MAP",
                        "Use the same subpath order on repeated inputs.",
                    )
                    .at_path(rule.path));
                }
                prev.subpaths = Some(order);
            }
            // A repeated pin is redundant across two keys, invalid within
            // either one. Detect conflicts before sorting by point number so
            // the diagnostic names the newly supplied point.
            let conflict = |[s, x, y]: [usize; 3]| {
                Error::invalid(
                "INVALID_PIN",
                format!("Subpath {s}, source point {x} to target point {y}. Use each point once and keep the same pairing on repeated inputs."),
            ).at_path(rule.path)
            };
            rule.pins.sort_unstable();
            if let Some(w) = rule.pins.windows(2).find(|w| w[0] == w[1]) {
                return Err(conflict(w[1]));
            }
            prev.pins.sort_unstable();
            rule.pins.retain(|p| prev.pins.binary_search(p).is_err());
            let mut sources = BTreeSet::new();
            let mut targets = BTreeSet::new();
            for &[s, x, y] in prev.pins.iter().chain(&rule.pins) {
                if !sources.insert((s, x)) || !targets.insert((s, y)) {
                    return Err(conflict([s, x, y]));
                }
            }
            if !rule.pins.is_empty() || prev.pins.is_empty() {
                prev.input = other.input;
            }
            prev.pins.extend(rule.pins);
        }
        Ok(())
    }
}
