//! Edit authored keys on one clock. Never sample or split other clocks.
use super::{Budget, array, check_keys, find, index, invalid, parse, property_name, span, time};
use crate::{Error, timing::reverse_name};
use serde_json::Value;

pub(super) fn stagger(tracks: &mut [Value], data: &Value, total: u32) -> Result<(), Error> {
    let ids = array(&data["tracks"])?;
    let start = parse::<u32>(&data["start_ms"])?;
    let step = parse::<u32>(&data["step_ms"])?;
    if !(2..=128).contains(&ids.len()) || step == 0 {
        return Err(invalid(
            "Use 2 to 128 distinct tracks with a positive step_ms.",
        ));
    }
    let mut seen = vec![false; tracks.len()];
    for (n, id) in ids.iter().enumerate() {
        let i = find(tracks, id)?;
        if seen[i] {
            return Err(invalid("List each track only once in stagger_tracks."));
        }
        seen[i] = true;
        let at = step
            .checked_mul(n as u32)
            .and_then(|ms| start.checked_add(ms))
            .ok_or_else(|| invalid("Keep staggered starts within the project."))?;
        tracks[i]["start_ms"] = at.into();
        span(&tracks[i], total)?;
    }
    Ok(())
}

pub(super) fn edit(
    tracks: &mut [Value],
    i: usize,
    op: &str,
    data: &Value,
    budget: &mut Budget,
) -> Result<(), Error> {
    let list = if data.get("property").is_some() {
        let name = property_name(data)?;
        let channel = tracks[i]
            .get_mut("channels")
            .and_then(|v| v.get_mut(name))
            .ok_or_else(|| invalid("Choose an existing independent channel."))?;
        // A track added earlier in this batch has only passed typed decoding.
        // Require named fields and a valid key grid before indexing its keys.
        check_keys(array(channel)?)?;
        if op == "copy_channel" {
            let copy = budget.copy(channel)?;
            let dest = find(tracks, &data["to"])?;
            tracks[dest]["channels"][name] = copy;
            return Ok(());
        }
        channel
    } else {
        &mut tracks[i]["keyframes"]
    };
    let keys = list.as_array_mut().unwrap();
    match op {
        "reverse_channel" => reverse(keys, budget)?,
        "move_keys" | "retime_keys" => retime(keys, data)?,
        "add_hold" => add_hold(keys, data, budget)?,
        "remove_hold" => remove_hold(keys, data)?,
        _ => unreachable!(),
    }
    // Keep a selected block together. Crossing an unselected key is an error.
    check_keys(keys)
}

fn reverse(keys: &mut [Value], budget: &mut Budget) -> Result<(), Error> {
    // The final key has no outgoing interval. Preserve its optional metadata.
    let mut previous = keys
        .last_mut()
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("easing");
    for key in keys.iter_mut() {
        key["at"] = (1. - time(key)).into();
        let fields = key.as_object_mut().unwrap();
        let mut outgoing = fields.remove("easing");
        if let Some(value) = previous {
            fields.insert("easing".into(), value);
        }
        if let Some(value) = &mut outgoing
            && let Some(name) = value.as_str()
        {
            budget.charge(value, 1)?;
            *value = reverse_name(name).into();
        }
        previous = outgoing;
    }
    keys.reverse();
    Ok(())
}

fn fraction(data: &Value, field: &str) -> Result<f64, Error> {
    data[field]
        .as_f64()
        .filter(|n| (0.0..=1.0).contains(n))
        .ok_or_else(|| invalid("Choose a local time between 0 and 1."))
}

fn retime(keys: &mut [Value], data: &Value) -> Result<(), Error> {
    let first = index(&data["first"], keys.len())?;
    let last = index(&data["last"], keys.len())?;
    let at = fraction(data, "at")?;
    let end = data.get("end").map(|_| fraction(data, "end")).transpose()?;
    if first > last || end.is_some_and(|end| first == last || end <= at) {
        return Err(invalid(
            "Select keys in order. Retiming needs two distinct keys and at < end.",
        ));
    }
    let start = time(&keys[first]);
    let width = time(&keys[last]) - start;
    for (j, key) in keys[first..=last].iter_mut().enumerate() {
        let offset = time(key) - start;
        key["at"] = match end {
            None => at + offset,
            Some(end) if first + j == last => end,
            Some(end) => at + (offset / width) * (end - at),
        }
        .into();
    }
    Ok(())
}

fn add_hold(keys: &mut Vec<Value>, data: &Value, budget: &mut Budget) -> Result<(), Error> {
    let i = index(&data["index"], keys.len())?;
    let at = fraction(data, "at")?;
    let terminal = i + 1 == keys.len();
    let insert = if terminal { i } else { i + 1 };
    if keys.len() == 256 || !(time(&keys[insert - 1]) < at && at < time(&keys[insert])) {
        return Err(invalid(
            "Place a hold strictly inside the adjacent interval, with room for one more key.",
        ));
    }
    let mut copy = budget.copy(&keys[i])?;
    copy["at"] = at.into();
    keys.insert(insert, copy);
    // The original curve now starts at the end of the hold.
    keys[i].as_object_mut().unwrap().remove("easing");
    Ok(())
}

fn remove_hold(keys: &mut Vec<Value>, data: &Value) -> Result<(), Error> {
    let i = index(&data["index"], keys.len())?;
    if keys.len() <= 2
        || i + 1 == keys.len()
        || ["value", "svg", "pose"]
            .iter()
            .any(|&field| keys[i][field] != keys[i + 1][field])
    {
        return Err(invalid(
            "Choose the first of two identical values or matching SVG and pose keys, leaving at least two keys.",
        ));
    }
    // At the end keep the fixed endpoint. Else resume the outgoing curve
    // from the start of the hold, without copying the SVG or easing string.
    if i + 2 < keys.len() {
        keys[i + 1]["at"] = keys[i]["at"].take();
    }
    keys.remove(i);
    Ok(())
}
