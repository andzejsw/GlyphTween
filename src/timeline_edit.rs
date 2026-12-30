//! Ordered edits on the caller's private, validated v2 project.
use crate::{
    Error,
    svg::{
        pose::Pose,
        timeline::{Keyframe, Track, channel},
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
mod bring;
pub(crate) mod changes;
mod channel_keys;
mod intervals;
mod layers;
mod linked;
pub(crate) mod suggest;

// Required and optional fields drive both discovery and strict parsing.
pub(crate) const OPS: &[(&str, &str, &str)] = &[
    ("add_track", "track", ""),
    ("import_tracks", "source", "prefix parent fit"),
    ("remove_track", "track", ""),
    ("duplicate_track", "track new_id", ""),
    ("separate_track", "track new_ids", ""),
    ("duplicate_group", "track new_id", ""),
    ("set_visibility", "track visible", ""),
    ("reparent_track", "track parent", ""),
    ("edit_paths", "track ops", "index repair linked"),
    ("outline_track", "track", ""),
    (
        "morph_tracks",
        "track to",
        "at end return_at easing keep_target cross_group",
    ),
    (
        "morph_sets",
        "tracks targets",
        "at end return_at easing keep_target cross_group combine",
    ),
    (
        "boolean_tracks",
        "tracks operation",
        "keep_target cross_group",
    ),
    ("align_tracks", "tracks edge", "reference"),
    ("distribute_tracks", "tracks axis", "spacing"),
    ("group_track", "track parent", ""),
    ("convert_track", "track mask", ""),
    ("flatten_group", "track", ""),
    ("reorder_track", "track index", ""),
    ("set_timing", "track", "start_ms duration_ms reverse"),
    ("scale_time", "factor", ""),
    ("set_opacity", "keys", ""),
    ("clear_opacity", "", ""),
    ("stagger_tracks", "tracks start_ms step_ms", ""),
    ("add_key", "track key", "repair"),
    ("set_key", "track index", "at svg pose easing repair linked"),
    ("remove_key", "track index", ""),
    ("copy_keys", "track first last to at", ""),
    ("move_keys", "track first last at", "property"),
    ("retime_keys", "track first last at end", "property"),
    ("add_hold", "track index at", "property"),
    ("remove_hold", "track index", "property"),
    ("property", "track property keys", ""),
    ("set_channel", "track property keys", ""),
    ("set_channel_key", "track property index", "at value easing"),
    ("insert_channel_key", "track property at value", "easing"),
    ("remove_channel_key", "track property index", ""),
    ("clear_channel", "track property", ""),
    ("copy_channel", "track property to", ""),
    ("reverse_channel", "track property", ""),
];

const PROPERTIES: &[&str] = &[
    "translate",
    "scale",
    "pivot",
    "rotation",
    "opacity",
    "fill_opacity",
    "stroke_opacity",
    "stroke_width",
    "trim_start",
    "trim_end",
    "trim_offset",
];

pub(crate) fn schema() -> Value {
    let mut schema: Value = serde_json::from_str(r#"{
        "type":"array","minItems":1,"maxItems":256,
        "items":{"type":"object","required":["op"],"additionalProperties":false,
            "properties":{
                "op":{"type":"string"},"track":{},
                "mask":{"type":"boolean"},
                "source":{"type":"string","minLength":1},
                "prefix":{"type":"string","minLength":1},
                "repair":{"type":"boolean"},
                "linked":{"type":"boolean"},
                "fit":{"type":"boolean"},
                "visible":{"type":"boolean"},
                "keep_target":{"type":"boolean"},
                "cross_group":{"type":"boolean"},
                "combine":{"type":"boolean"},
                "return_at":{"type":"number","exclusiveMinimum":0,"maximum":1},
                "targets":{"type":"array","minItems":1,"maxItems":64,"uniqueItems":true,
                          "items":{"type":"string","minLength":1}},
                "operation":{"enum":["union","subtract","intersect","exclude"]},
                "edge":{"enum":["left","right","top","bottom","center","center_x","center_y"]},
                "reference":{"enum":["selection","first","canvas"]},
                "axis":{"enum":["x","y"]},
                "spacing":{"enum":["centers","gaps"]},
                "tracks":{"type":"array","minItems":1,"maxItems":128,"uniqueItems":true,
                          "items":{"type":"string","minLength":1}},
                "new_id":{"type":"string","minLength":1},
                "new_ids":{"type":"array","minItems":1,"maxItems":127,"uniqueItems":true,
                          "items":{"type":"string","minLength":1}},
                "parent":{"type":["string","null"],"minLength":1},
                "index":{"type":"integer","minimum":1},
                "start_ms":{"type":"integer","minimum":0,"maximum":4294967295},
                "step_ms":{"type":"integer","minimum":1,"maximum":4294967295},
                "duration_ms":{"type":["integer","null"],"minimum":1,"maximum":4294967295},
                "reverse":{"type":"boolean"},"factor":{"type":"number","exclusiveMinimum":0},
                "key":{"type":"object","required":["at","svg"]},
                "at":{"type":"number","minimum":0,"maximum":1},
                "end":{"type":"number","minimum":0,"maximum":1},
                "svg":{"type":"string"},"pose":{"type":"object"},"easing":{"type":["string","null"]},
                "first":{"type":"integer","minimum":1},"last":{"type":"integer","minimum":1},
                "to":{"type":"string","minLength":1},
                "keys":{"type":"array","minItems":2,"maxItems":256,"items":{
                    "type":"object","required":["at","value"],"additionalProperties":false,
                    "properties":{"at":{"type":"number","minimum":0,"maximum":1},
                        "easing":{"type":"string"},
                        "value":{"type":["number","array","string"],"items":{"type":"number"},"minItems":2,"maxItems":2}}
                }}
            }
        }
    }"#).unwrap();
    schema["items"]["properties"]["property"]["enum"] = json!(channel::PROPERTIES);
    let fields = &mut schema["items"]["properties"];
    fields["value"] = fields["keys"]["items"]["properties"]["value"].clone();
    schema["items"]["properties"]["ops"] = crate::svg::edit_schema();
    schema["items"]["oneOf"] = RECIPE.variants();
    for (rule, &(op, required, _)) in schema["items"]["oneOf"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(OPS)
    {
        if required.starts_with("tracks ") {
            rule["properties"]["tracks"]["minItems"] = layers::minimum(op).into();
            if op == "morph_sets" {
                rule["properties"]["tracks"]["maxItems"] = 64.into();
            }
        }
        if op == "set_key" {
            rule["dependentRequired"] = json!({"repair":["svg"],"linked":["svg"]});
        } else if op == "edit_paths" {
            rule["dependentRequired"] = json!({"linked":["index"]});
        } else if op == "set_opacity" {
            rule["properties"]["keys"]["items"]["properties"]["value"] =
                json!({"type":"number","minimum":0,"maximum":1});
        }
    }
    schema
}

fn invalid(hint: &str) -> Error {
    Error::invalid("INVALID_TIMELINE_EDIT", hint)
}

fn parse<T: for<'a> Deserialize<'a>>(value: &Value) -> Result<T, Error> {
    // Reuse the project's typed text decoders instead of building a second
    // implementation for each of Track, Keyframe and Pose.
    let text = serde_json::to_string(value).map_err(|e| invalid(&e.to_string()))?;
    serde_json::from_str(&text).map_err(|e| invalid(&e.to_string()))
}

const RECIPE: crate::edits::Recipe = crate::edits::Recipe {
    actions: OPS,
    geometry: false,
};

// Charge variable-size payloads before copying. The final project size check alone
// cannot stop a sequence of duplicates or repeated splits of a large SVG.
struct Budget(usize);

impl Budget {
    fn charge(&mut self, value: &Value, depth: u8) -> Result<(), Error> {
        if depth == 0 {
            return Err(invalid("Unexpected nested value in the edit."));
        }
        let mut size = 1;
        match value {
            Value::String(s) => size += s.len(),
            Value::Array(items) => {
                for item in items {
                    self.charge(item, depth - 1)?;
                }
            }
            Value::Object(map) => {
                for (key, item) in map {
                    size += key.len();
                    self.charge(item, depth - 1)?;
                }
            }
            _ => {}
        }
        self.reserve(size)
    }

    fn reserve(&mut self, size: usize) -> Result<(), Error> {
        self.0 = self
            .0
            .checked_sub(size)
            .ok_or_else(|| invalid("Copy at most 16 MiB per edit batch."))?;
        Ok(())
    }

    fn copy(&mut self, value: &Value) -> Result<Value, Error> {
        self.charge(value, 6)?;
        Ok(value.clone())
    }
}

pub(crate) fn apply(project: &mut Value, ops: &Value) -> Result<usize, Error> {
    let ops = ops
        .as_array()
        .filter(|a| (1..=256).contains(&a.len()))
        .ok_or_else(|| invalid("Use an array of 1 to 256 timeline operations."))?;
    // Serde also accepts positional arrays for structs. Edits use named fields.
    for track in array(&project["tracks"])? {
        check_keys(array(&track["keyframes"])?)?;
    }
    let mut budget = Budget(16 * 1024 * 1024);
    for (i, data) in ops.iter().enumerate() {
        edit(project, data, &mut budget).map_err(|e| e.at_command(i + 1))?;
    }
    Ok(ops.len())
}

fn index(n: &Value, count: usize) -> Result<usize, Error> {
    n.as_u64()
        .filter(|&n| n > 0 && n <= count as u64)
        .map(|n| n as usize - 1)
        .ok_or_else(|| invalid("Choose an existing one-based index."))
}

fn find(tracks: &[Value], id: &Value) -> Result<usize, Error> {
    tracks
        .iter()
        .position(|t| t["id"] == *id)
        .ok_or_else(|| invalid("Choose an existing track id."))
}

fn property_name(data: &Value) -> Result<&str, Error> {
    data["property"]
        .as_str()
        .filter(|s| channel::PROPERTIES.contains(s))
        .ok_or_else(|| invalid("Choose a supported pose property."))
}

fn check_id(tracks: &[Value], id: &Value) -> Result<(), Error> {
    if tracks.len() >= 128
        || id.as_str().is_none_or(|s| s.trim().is_empty())
        || tracks.iter().any(|t| t["id"] == *id)
    {
        return Err(invalid("Use at most 128 tracks with unique nonempty ids."));
    }
    Ok(())
}

fn span(track: &Value, total: u32) -> Result<(u32, u32), Error> {
    let start = track
        .get("start_ms")
        .map(parse::<u32>)
        .transpose()?
        .unwrap_or(0);
    let duration =
        parse::<Option<u32>>(&track["duration_ms"])?.unwrap_or(total.saturating_sub(start));
    if duration == 0 || start >= total || duration > total - start {
        return Err(invalid(
            "Place a positive track duration within the project.",
        ));
    }
    Ok((start, start + duration))
}

// Round both boundaries so adjacent tracks continue to meet at the same time.
fn scale(project: &mut Value, factor: &Value, total: u32) -> Result<(), Error> {
    let factor = factor
        .as_f64()
        .filter(|&f| f > 0.)
        .ok_or_else(|| invalid("Use a positive time factor."))?;
    let ms = |t: u32| (f64::from(t) * factor).round();
    if !(1.0..=u32::MAX as f64).contains(&ms(total)) {
        return Err(invalid(
            "Keep the scaled duration within 1 to 4294967295 ms.",
        ));
    }
    for track in project["tracks"].as_array_mut().unwrap() {
        let (start, end) = span(track, total)?;
        let (start, end) = (ms(start) as u32, ms(end) as u32);
        if start == end {
            return Err(invalid(
                "Scaling would collapse a track to zero milliseconds.",
            ));
        }
        track["start_ms"] = start.into();
        if !track["duration_ms"].is_null() {
            track["duration_ms"] = (end - start).into();
        }
    }
    project["duration_ms"] = (ms(total) as u32).into();
    Ok(())
}

fn update(
    target: &mut Value,
    data: &Value,
    fields: &str,
    budget: &mut Budget,
) -> Result<(), Error> {
    for name in fields.split_ascii_whitespace() {
        if matches!(name, "repair" | "linked") {
            continue;
        }
        if let Some(value) = data.get(name) {
            let valid = match name {
                "pose" => {
                    parse::<Pose>(value)?.validate()?;
                    value.is_object()
                }
                "svg" => value.is_string(),
                "easing" => value.is_string() || value.is_null(),
                "reverse" => value.is_boolean(),
                "duration_ms" => value.is_number() || value.is_null(),
                _ => value.is_number(),
            };
            if !valid {
                return Err(invalid(&format!("Invalid value for {name}.")));
            }
            target[name] = budget.copy(value)?;
        }
    }
    Ok(())
}

fn edit(project: &mut Value, data: &Value, budget: &mut Budget) -> Result<(), Error> {
    let (op, optional) = RECIPE.operation(data)?;
    let total = project["duration_ms"].as_u64().unwrap() as u32;
    if op == "scale_time" {
        return scale(project, &data["factor"], total);
    }
    if op == "set_opacity" {
        channel::validate("opacity", &parse::<Vec<channel::Key>>(&data["keys"])?)?;
        project["opacity"] = budget.copy(&data["keys"])?;
        return Ok(());
    }
    if op == "clear_opacity" {
        project.as_object_mut().unwrap().remove("opacity");
        return Ok(());
    }
    if op == "import_tracks" {
        return bring::edit(project, data, budget);
    }
    if matches!(
        op,
        "convert_track"
            | "flatten_group"
            | "duplicate_group"
            | "separate_track"
            | "set_visibility"
            | "reparent_track"
            | "morph_tracks"
            | "morph_sets"
            | "boolean_tracks"
            | "align_tracks"
            | "distribute_tracks"
            | "outline_track"
            | "edit_paths"
    ) {
        return layers::edit(project, data, budget);
    }
    let tracks = project["tracks"].as_array_mut().unwrap();
    if op == "stagger_tracks" {
        return intervals::stagger(tracks, data, total);
    }
    let target = &data["track"];
    if op == "add_track" {
        check_id(tracks, &target["id"])?;
        if !target["parent"].is_null() {
            find(tracks, &target["parent"])?;
        }
        span(target, total)?;
        check_keys(array(&target["keyframes"])?)?;
        budget.charge(target, 6)?;
        parse::<Track>(target)?;
        tracks.push(target.clone());
        return Ok(());
    }
    let i = find(tracks, target)?;
    if matches!(
        op,
        "copy_channel"
            | "reverse_channel"
            | "move_keys"
            | "retime_keys"
            | "add_hold"
            | "remove_hold"
    ) {
        return intervals::edit(tracks, i, op, data, budget);
    }
    if matches!(
        op,
        "set_channel_key" | "insert_channel_key" | "remove_channel_key"
    ) {
        return channel_keys::edit(&mut tracks[i], data, budget);
    }
    if matches!(op, "property" | "set_channel" | "clear_channel") {
        let name = property_name(data)?;
        if op == "clear_channel" {
            let Some(channels) = tracks[i].get_mut("channels").and_then(Value::as_object_mut)
            else {
                return Err(invalid("No independent channels on this track."));
            };
            if channels.remove(name).is_none() {
                return Err(invalid("This property has no independent channel."));
            }
            if channels.is_empty() {
                tracks[i].as_object_mut().unwrap().remove("channels");
            }
            return Ok(());
        }
        let keys = array(&data["keys"])?;
        check_keys(keys)?;
        if op == "set_channel"
            || !PROPERTIES.contains(&name)
            || tracks[i]["channels"].get(name).is_some()
            || keys.iter().any(|k| k.get("easing").is_some())
            || array(&tracks[i]["keyframes"])?.windows(2).any(|p| {
                (!p[0]["easing"].is_null() && p[0]["easing"] != "linear")
                    || p[0]["svg"] != p[1]["svg"]
                    || p[0]["pose"]["fill"] != p[1]["pose"]["fill"]
                    || p[0]["pose"]["stroke"] != p[1]["pose"]["stroke"]
            })
        {
            let keys = budget.copy(&data["keys"])?;
            let typed = parse::<Vec<channel::Key>>(&keys)?;
            channel::validate(name, &typed).map_err(|mut e| {
                e.hint = format!("Track {target}, channel {name}: {}", e.hint);
                e
            })?;
            tracks[i]["channels"][name] = keys;
            return Ok(());
        }
    }
    match op {
        "remove_track" => {
            if tracks.iter().any(|t| t["parent"] == *target) {
                return Err(invalid("Remove or reparent child tracks first."));
            }
            tracks.remove(i);
        }
        "duplicate_track" => {
            check_id(tracks, &data["new_id"])?;
            let mut copy = budget.copy(&tracks[i])?;
            copy["id"] = budget.copy(&data["new_id"])?;
            tracks.push(copy);
        }
        "group_track" => {
            let mut parent = &data["parent"];
            while !parent.is_null() {
                let p = find(tracks, parent)?;
                if p == i {
                    return Err(invalid("Grouping would create a parent cycle."));
                }
                parent = &tracks[p]["parent"];
            }
            tracks[i]["parent"] = budget.copy(&data["parent"])?;
        }
        "reorder_track" => {
            let dest = index(&data["index"], tracks.len())?;
            let track = tracks.remove(i);
            tracks.insert(dest, track);
        }
        "set_timing" => {
            update(&mut tracks[i], data, optional, budget)?;
            span(&tracks[i], total)?;
        }
        "copy_keys" => {
            let dest = find(tracks, &data["to"])?;
            let source = tracks[i]["keyframes"].as_array().unwrap();
            let first = index(&data["first"], source.len())?;
            let last = index(&data["last"], source.len())?;
            if first > last {
                return Err(invalid("Use first <= last for a key block."));
            }
            let mut copies = Vec::new();
            for key in &source[first..=last] {
                let mut copy = budget.copy(key)?;
                copy["at"] = (time(data) + (time(key) - time(&source[first]))).into();
                copies.push(copy);
            }
            let keys = tracks[dest]["keyframes"].as_array_mut().unwrap();
            keys.extend(copies);
            order(keys)?;
        }
        _ => {
            let keys = tracks[i]["keyframes"].as_array_mut().unwrap();
            match op {
                "property" => return property(keys, data, budget),
                "add_key" => {
                    parse::<Keyframe>(&data["key"])?;
                    keys.push(budget.copy(&data["key"])?);
                }
                "remove_key" => {
                    keys.remove(index(&data["index"], keys.len())?);
                }
                _ => {
                    let i = index(&data["index"], keys.len())?;
                    if (data.get("repair").is_some() || data.get("linked").is_some())
                        && data.get("svg").is_none()
                    {
                        return Err(invalid("Provide svg with repair or linked for set_key."));
                    }
                    let range = linked::span(keys, i, data)?;
                    update(&mut keys[i], data, optional, budget)?;
                    linked::propagate(keys, i, range, budget)?;
                }
            }
            order(keys)?;
            repair(keys, data, budget)?;
        }
    }
    Ok(())
}

fn repair(keys: &mut [Value], data: &Value, budget: &mut Budget) -> Result<(), Error> {
    if let Some(value) = data.get("repair")
        && parse::<bool>(value)?
        && crate::svg::reconcile(keys)?
    {
        for key in keys {
            budget.charge(&key["svg"], 1)?;
        }
    }
    Ok(())
}

fn time(key: &Value) -> f64 {
    key["at"].as_f64().unwrap_or(f64::NAN)
}

fn array(keys: &Value) -> Result<&[Value], Error> {
    keys.as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("Provide tracks and keys as arrays of objects."))
}

fn check_keys(keys: &[Value]) -> Result<(), Error> {
    if keys
        .iter()
        .any(|k| k.get("pose").is_some_and(|p| !p.is_object()))
    {
        return Err(invalid("Provide pose as an object."));
    }
    if !(2..=256).contains(&keys.len())
        || time(&keys[0]) != 0.
        || time(keys.last().unwrap()) != 1.
        || !keys.windows(2).all(|p| time(&p[0]) < time(&p[1]))
    {
        return Err(invalid(
            "Use 2 to 256 increasing, distinct key times from 0 to 1.",
        ));
    }
    Ok(())
}

fn order(keys: &mut [Value]) -> Result<(), Error> {
    keys.sort_unstable_by(|a, b| time(a).total_cmp(&time(b)));
    check_keys(keys)
}

fn fraction(t: f64, keys: &[Value], right: usize) -> f64 {
    let start = time(&keys[right - 1]);
    (t - start) / (time(&keys[right]) - start)
}

fn pose(key: &Value) -> Result<Pose, Error> {
    let pose = key
        .get("pose")
        .map(parse::<Pose>)
        .transpose()?
        .unwrap_or_default();
    pose.validate()?;
    Ok(pose)
}

// Build the union of key times. Splits must leave all unrelated channels
// unchanged. Re-encoding a changing 8-bit color at a new time can round it.
fn property(frames: &mut Vec<Value>, data: &Value, budget: &mut Budget) -> Result<(), Error> {
    let name = data["property"]
        .as_str()
        .filter(|s| PROPERTIES.contains(s))
        .ok_or_else(|| invalid("Choose a numeric pose property."))?;
    let keys = array(&data["keys"])?;
    check_keys(keys)?;
    let mut controls = Vec::new();
    let mut added = Vec::new();
    for key in keys {
        let value = &key["value"];
        if key.as_object().unwrap().len() != 2
            || !(value.is_number()
                || value
                    .as_array()
                    .is_some_and(|a| a.len() == 2 && a.iter().all(Value::is_number)))
        {
            return Err(invalid(
                "Supply at and a numeric value or pair for each property key.",
            ));
        }
        let control: Pose = parse(&json!({(name):value}))?;
        control.validate()?;
        controls.push(control);
        let t = time(key);
        let i = frames.partition_point(|k| time(k) < t);
        if time(&frames[i]) == t {
            continue;
        }
        let (a, b) = (&frames[i - 1], &frames[i]);
        let (left, right) = (pose(a)?, pose(b)?);
        let sample = left.interpolate(&right, fraction(t, frames, i));
        let mut frame = json!({"at":t,"pose":sample});
        frame["svg"] = budget.copy(&a["svg"])?;
        added.push(frame);
    }
    frames.extend(added);
    order(frames)?;
    let mut right = 1;
    for frame in frames {
        let t = time(frame);
        while time(&keys[right]) < t {
            right += 1;
        }
        let sample = controls[right - 1].interpolate(&controls[right], fraction(t, keys, right));
        let mut value = json!(sample);
        if let Some(v) = value.get_mut(name) {
            frame["pose"][name] = v.take();
        } else if let Some(pose) = frame["pose"].as_object_mut() {
            pose.remove(name);
        }
    }
    Ok(())
}
