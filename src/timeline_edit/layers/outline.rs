use super::{Budget, Error, Value, invalid};
use crate::svg::{path_ops, timeline::Track};
use crate::timeline_edit::parse;

pub(super) fn apply(layer: &mut Value, budget: &mut Budget) -> Result<(), Error> {
    let track = parse::<Track>(layer)?;
    if track.mask {
        return Err(invalid("outline_track: mask tracks cannot be outlined"));
    }
    for name in track.channels.keys() {
        if name != "opacity" && !super::transforms::is_transform(name) {
            return Err(invalid(&format!(
                "outline_track: unsupported channel '{name}' (only transforms and opacity allowed)"
            )));
        }
    }
    let first = track
        .keyframes
        .first()
        .ok_or_else(|| invalid("outline_track: track has no keyframes"))?;
    let svg = first.svg.as_str();
    if track.keyframes.iter().any(|k| k.svg.as_str() != svg) {
        return Err(invalid(
            "outline_track: all keyframes must use the same SVG",
        ));
    }
    for frame in &track.keyframes {
        let pose = &frame.pose;
        let paint_override = pose.fill.is_some()
            || pose.stroke.is_some()
            || pose.stroke_width.is_some()
            || pose.fill_opacity != 1.0
            || pose.stroke_opacity != 1.0;
        if paint_override {
            return Err(invalid(
                "outline_track: paint overrides in keyframe poses are not allowed",
            ));
        }
        if pose.trim_start != 0.0 || pose.trim_end != 1.0 || pose.trim_offset != 0.0 {
            return Err(invalid(
                "outline_track: trim overrides in keyframe poses are not allowed",
            ));
        }
    }
    let outlined = Value::String(path_ops::outline(svg)?);
    let frames = layer
        .get_mut("keyframes")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| invalid("outline_track: raw keyframes must be an array"))?;
    for frame in frames {
        let record = frame
            .as_object_mut()
            .ok_or_else(|| invalid("outline_track: each raw keyframe must be an object"))?;
        record.insert("svg".to_string(), budget.copy(&outlined)?);
    }
    Ok(())
}
