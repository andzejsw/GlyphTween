use super::{Error, Pose, Track, Value, invalid};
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
    let hold_start = source
        .keyframes
        .iter()
        .rev()
        .take_while(|k| k.svg == last_source.svg && k.pose == last_source.pose)
        .last()
        .unwrap()
        .at;
    let at = data
        .get("at")
        .map(parse::<f64>)
        .transpose()?
        .unwrap_or(hold_start);
    let end = data.get("end").map(parse::<f64>).transpose()?.unwrap_or(1.);
    let easing = match &data["easing"] {
        Value::Null => None,
        Value::String(value) => Some(value.clone()),
        _ => return Err(invalid("data.easing must be a string or null")),
    };
    if !(hold_start >= 0.0 && at >= hold_start && at < end && end <= 1.0) {
        return Err(invalid(
            "Choose a static trailing hold with at < end <= 1. Use add_hold or retime_keys to make room.",
        ));
    }
    let Value::Array(raw_keys) = &original["keyframes"] else {
        return Err(invalid(
            "source JSON track has no keyframes array; pass the unmodified source track",
        ));
    };
    let keep = source.keyframes.partition_point(|k| k.at < at);
    let added = if end < 1.0 { 3 } else { 2 };
    if keep + added > 256 {
        return Err(invalid(
            "Move the morph earlier in the hold or reduce the source to fit 256 keys.",
        ));
    }
    let mut keys = Vec::with_capacity(keep + added);
    keys.extend_from_slice(&raw_keys[..keep]);
    let to_value = |key: Keyframe| -> Result<Value, Error> {
        serde_json::to_value(key).map_err(|_| {
            invalid("failed to serialize generated keyframe; check pose serialization")
        })
    };
    let target_pose: Pose = target_key.pose.clone();
    keys.push(to_value(Keyframe {
        at,
        svg: last_source.svg.clone(),
        pose: last_source.pose.clone(),
        easing,
    })?);
    keys.push(to_value(Keyframe {
        at: end,
        svg: target_key.svg.clone(),
        pose: target_pose.clone(),
        easing: None,
    })?);
    if end < 1.0 {
        keys.push(to_value(Keyframe {
            at: 1.0,
            svg: target_key.svg.clone(),
            pose: target_pose,
            easing: None,
        })?);
    }
    Ok(Value::Array(keys))
}
