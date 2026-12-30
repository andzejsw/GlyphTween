//! Merge static imported tracks into a native timeline without touching existing IDs.
use super::{Budget, Error, Value, find, invalid};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn edit(project: &mut Value, data: &Value, budget: &mut Budget) -> Result<(), Error> {
    let obj = data;
    let source = obj
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("source must be a string"))?;

    let prefix = match obj.get("prefix") {
        None => None,
        Some(value) => match value.as_str() {
            Some(s) if !s.trim().is_empty() => Some(s),
            _ => return Err(invalid("prefix must be a nonempty string")),
        },
    };

    let parent_value = match obj.get("parent") {
        None | Some(Value::Null) => None,
        Some(value) if value.is_string() => Some(value),
        _ => return Err(invalid("parent must be an existing track ID or null")),
    };
    let parent_id = parent_value.and_then(Value::as_str);

    let existing_tracks = project
        .get_mut("tracks")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| invalid("project tracks must be an array"))?;

    if let Some(parent) = parent_value {
        find(existing_tracks, parent)?;
    }

    let (mut spec, warnings) = crate::import::convert(source)?;
    if !warnings.is_empty() {
        return Err(invalid(
            "Use standalone import to review conversion warnings before merging.",
        ));
    }

    if existing_tracks.len() + spec.tracks.len() > 128 {
        return Err(invalid("Keep the merged project within 128 tracks."));
    }
    if obj
        .get("fit")
        .map(super::parse::<bool>)
        .transpose()?
        .unwrap_or(false)
    {
        let target = existing_tracks
            .first()
            .and_then(|t| t["keyframes"][0]["svg"].as_str())
            .ok_or_else(|| invalid("Fit imports into a project with an existing viewport."))?;
        crate::svg::Icon::fit_import(&mut spec, target)?;
    }
    // Bound repeated prefixes and references before constructing the ID table.
    let mut remaining = budget.0;
    let mut reserve = |len| {
        remaining = remaining
            .checked_sub(len)
            .ok_or_else(|| invalid("Shorten imported track names or the prefix."))?;
        Ok::<(), Error>(())
    };
    let mut used: BTreeSet<_> = existing_tracks
        .iter()
        .filter_map(|t| t["id"].as_str())
        .collect();
    let mut ids = BTreeMap::new();
    for track in &spec.tracks {
        reserve(track.id.len())?;
        if let Some(p) = prefix {
            reserve(p.len() + 1)?;
        }
        let base = prefix.map_or_else(|| track.id.clone(), |p| format!("{p}/{}", track.id));
        ids.insert(track.id.as_str(), base);
    }
    // Reserve conflict-free original names before allocating suffixes.
    let mut clashes = Vec::new();
    for (&id, base) in &ids {
        if !used.insert(base) {
            clashes.push(id);
        }
    }
    let mut replacements = Vec::new();
    for id in clashes {
        let base = &ids[id];
        let name = (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|candidate| !used.contains(candidate.as_str()))
            .ok_or_else(|| invalid("Unable to allocate an imported ID."))?;
        replacements.push((id, name));
    }
    drop(used);
    ids.extend(replacements);
    let links: Vec<_> = spec
        .tracks
        .iter()
        .map(|t| {
            let parent = match &t.parent {
                Some(id) => Some(
                    ids.get(id.as_str())
                        .ok_or_else(|| invalid("Invalid imported parent."))?
                        .as_str(),
                ),
                None => parent_id,
            };
            if let Some(p) = parent {
                reserve(p.len())?;
            }
            Ok::<_, Error>(parent.map(String::from))
        })
        .collect::<Result<_, _>>()?;
    let names: Vec<_> = spec
        .tracks
        .iter()
        .map(|t| {
            ids.remove(t.id.as_str())
                .ok_or_else(|| invalid("Duplicate imported ID."))
        })
        .collect::<Result<_, _>>()?;
    drop(ids);
    for ((track, name), parent) in spec.tracks.iter_mut().zip(names).zip(links) {
        track.id = name;
        track.parent = parent;
        track.start_ms = 0;
        track.duration_ms = None;
        let value = serde_json::to_value(track)
            .map_err(|_| invalid("Failed to serialize imported track."))?;
        budget.charge(&value, 8)?;
        existing_tracks.push(value);
    }
    Ok(())
}
