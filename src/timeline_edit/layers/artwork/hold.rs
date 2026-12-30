mod selection;
use super::{Error, Track, Value, invalid};
use crate::svg::timeline::Keyframe;
use crate::timeline_edit::parse;

pub(super) fn insert(
    source: &Track,
    target: &Track,
    original: &Value,
    data: &Value,
) -> Result<Value, Error> {
    let Some(target_key) = target.keyframes.first() else {
        return Err(invalid(
            "target geometry track has no keyframe; provide a target shape",
        ));
    };
    if !target.channels.is_empty() {
        return Err(invalid(
            "Choose a static target without channels. The source keeps its channels.",
        ));
    }
    if target
        .keyframes
        .iter()
        .any(|k| k.svg != target_key.svg || k.pose != target_key.pose)
    {
        return Err(invalid(
            "target geometry keys differ by svg or pose; use one static target shape",
        ));
    }
    let Some(last_source) = source.keyframes.last() else {
        return Err(invalid(
            "source geometry track has no keyframe; add a source shape first",
        ));
    };
    let Value::Array(raw_keys) = &original["keyframes"] else {
        return Err(invalid(
            "source JSON track has no keyframes array; pass the unmodified source track",
        ));
    };
    let easing = match &data["easing"] {
        Value::Null => None,
        Value::String(value) => Some(value.clone()),
        _ => return Err(invalid("data.easing must be a string or null")),
    };
    let explicit_at = data.get("at").map(parse::<f64>).transpose()?;
    let explicit_end = data.get("end").map(parse::<f64>).transpose()?;
    let explicit_return = data.get("return_at").map(parse::<f64>).transpose()?;
    let src = &source.keyframes;
    let same = |a: &Keyframe, b: &Keyframe| a.svg == b.svg && a.pose == b.pose;
    let chosen = if explicit_end.is_none() && explicit_return.is_none() {
        selection::interval(src, |k| k.at, same, explicit_at)
    } else {
        None
    };
    let end = explicit_end
        .or_else(|| chosen.map(|(_, end)| end))
        .unwrap_or(1.);
    let at = explicit_at
        .or_else(|| chosen.map(|(at, _)| at))
        .unwrap_or_else(|| {
            src.iter()
                .rev()
                .take_while(|k| same(k, last_source))
                .last()
                .unwrap()
                .at
        });
    let held = src.partition_point(|k| k.at <= at).saturating_sub(1);
    let held_key = &src[held];
    let hold_end = src[held..]
        .iter()
        .take_while(|k| same(k, held_key))
        .last()
        .unwrap()
        .at;
    // Internal holds resume the old animation. Leave the key controlling the
    // outgoing easing in place when the return lands on its boundary.
    let return_at = explicit_return.or_else(|| (hold_end < 1.).then_some(hold_end));
    if !(0. <= at && at < end && end <= hold_end)
        || return_at.is_some_and(|back| !(end < back && back <= hold_end))
    {
        return Err(invalid(
            "Choose a static hold with at < end. For an internal hold use end < return_at <= hold end. Use add_hold or retime_keys to make room.",
        ));
    }
    let prefix = src.partition_point(|k| k.at < at);
    let mut keys = raw_keys[..prefix].to_vec();
    let key = |frame: &Keyframe, at: f64, easing: Option<String>| {
        serde_json::to_value(Keyframe {
            at,
            easing,
            ..frame.clone()
        })
        .map_err(|_| invalid("Failed to serialize morph key."))
    };
    keys.push(key(held_key, at, easing)?);
    keys.push(key(target_key, end, None)?);
    if let Some(back) = return_at {
        let suffix = src.partition_point(|k| k.at < back);
        if src[suffix].at != back {
            keys.push(key(held_key, back, None)?);
        }
        keys.extend_from_slice(&raw_keys[suffix..]);
    } else if end < 1. {
        keys.push(key(target_key, 1., None)?);
    }
    if keys.len() > 256 {
        return Err(invalid("Reduce the source to fit 256 keys."));
    }
    Ok(Value::Array(keys))
}
