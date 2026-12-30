//! Compose transforms exactly on the existing key times or reject the edit.
use super::super::{array, invalid, parse, pose, span, time};
use crate::{
    Error,
    svg::{pose::Pose, timeline::channel},
    timing::Easing,
};
use serde_json::{Value, json};

// Invert translation and rotation about the translated pivot. Unequal scales
// must be undone *after* rotation, as their matrices need not commute.
pub(super) fn uncompose(
    group: &Value,
    mut parents: Vec<Pose>,
    child: &mut Value,
    total: u32,
) -> Result<(), Error> {
    let [sx, sy] = parents[0].scale;
    if sx == 0. || sy == 0. || parents.iter().any(|p| p.scale != [sx, sy]) {
        return Err(invalid(
            "Use a constant, nonzero scale on the new parent chain. Animated reciprocal scales cannot be interpolated exactly.",
        ));
    }
    for p in &mut parents {
        p.pivot = add(p.pivot, p.translate);
        p.translate = sub([0.; 2], p.translate);
        p.rotation = -p.rotation;
        p.scale = if sx == sy { [1. / sx; 2] } else { [1.; 2] };
    }
    compose(group, &parents, child, total)?;
    if sx != sy {
        for p in &mut parents {
            p.pivot = add(p.pivot, p.translate);
            p.translate = [0.; 2];
            p.rotation = 0.;
            p.scale = [1. / sx, 1. / sy];
        }
        compose(group, &parents, child, total)?;
    }
    Ok(())
}

fn poses(track: &Value) -> Result<Vec<Pose>, Error> {
    array(&track["keyframes"])?.iter().map(pose).collect()
}

pub(super) fn is_transform(name: &str) -> bool {
    matches!(name, "translate" | "scale" | "pivot" | "rotation") || channel::axis(name).is_some()
}

// A channel supersedes the corresponding pose property. A constant channel
// has no clock dependency, and matching keys need no resampling.
pub(super) fn group_poses(group: &Value, check_opacity: bool) -> Result<Vec<Pose>, Error> {
    let mut out = poses(group)?;
    let Some(channels) = group["channels"].as_object() else {
        return Ok(out);
    };
    for (name, channel) in channels {
        if !(is_transform(name) || check_opacity && name == "opacity") {
            continue;
        }
        let keys = array(channel)?;
        let Some(first) = keys.first() else {
            return Err(invalid("Provide at least two keys per channel."));
        };
        let fixed = keys.iter().all(|key| key["value"] == first["value"]);
        if !fixed && !matching_keys(array(&group["keyframes"])?, keys) {
            return Err(invalid(&format!(
                "Match the group's {name} channel to its geometry key times and simple easing, or keep the group."
            )));
        }
        for (i, p) in out.iter_mut().enumerate() {
            let value = if fixed {
                &first["value"]
            } else {
                &keys[i]["value"]
            };
            match name.as_str() {
                "translate" => p.translate = parse(value)?,
                "pivot" => p.pivot = parse(value)?,
                "rotation" => p.rotation = parse(value)?,
                "scale" => p.scale = parse(value)?,
                "opacity" => p.opacity = parse(value)?,
                _ => {
                    let (pair, axis) = channel::axis(name).unwrap();
                    let vector = match pair {
                        "translate" => &mut p.translate,
                        "pivot" => &mut p.pivot,
                        _ => &mut p.scale,
                    };
                    vector[axis] = parse(value)?;
                }
            }
            p.validate()?;
        }
    }
    Ok(out)
}

fn matching_keys(a: &[Value], b: &[Value]) -> bool {
    let ease = |k: &Value| Easing::parse(k["easing"].as_str().unwrap_or("linear"));
    // Complex easing can split differently for different paint/trim bounds.
    a.len() == b.len()
        && a.iter().zip(b).enumerate().all(|(i, (a_key, b_key))| {
            time(a_key) == time(b_key)
                && (i + 1 == a.len()
                    || ease(a_key).is_ok_and(|curve| ease(b_key).ok() == Some(curve)))
        })
}

fn synchronized(group: &Value, child: &Value, total: u32) -> Result<bool, Error> {
    Ok(span(group, total)? == span(child, total)?
        && (group["reverse"] == true) == (child["reverse"] == true)
        && matching_keys(array(&group["keyframes"])?, array(&child["keyframes"])?))
}

fn translation_only(p: &Pose) -> bool {
    p.rotation == 0. && p.scale == [1., 1.]
}

// A fixed offset commutes with interpolation on any translation channel.
// Return the part still applied to geometry keys, leaving hidden values alone.
fn shift_channels(child: &mut Value, mut offset: [f64; 2]) -> Result<[f64; 2], Error> {
    for name in ["translate", "translate_x", "translate_y"] {
        let Some(keys) = child.get_mut("channels").and_then(|c| c.get_mut(name)) else {
            continue;
        };
        let axis = channel::axis(name).map(|(_, i)| i);
        if axis.is_some_and(|i| offset[i] == 0.) {
            continue;
        }
        for key in keys
            .as_array_mut()
            .ok_or_else(|| invalid("Use an array of translation keys."))?
        {
            let mut p = Pose::default();
            if let Some(i) = axis {
                p.translate[i] = parse::<f64>(&key["value"])? + offset[i];
            } else {
                p.translate = add(parse(&key["value"])?, offset);
            }
            p.validate()?;
            key["value"] = match axis {
                Some(i) => p.translate[i].into(),
                None => json!(p.translate),
            };
        }
        if let Some(i) = axis {
            offset[i] = 0.;
        } else {
            return Ok([0.; 2]);
        }
    }
    Ok(offset)
}

pub(super) fn translate(child: &mut Value, offset: [f64; 2]) -> Result<(), Error> {
    if offset == [0.; 2] {
        return Ok(());
    }
    let offset = shift_channels(child, offset)?;
    if offset != [0.; 2] {
        for key in child["keyframes"].as_array_mut().unwrap() {
            let mut p = pose(key)?;
            p.translate = add(p.translate, offset);
            p.validate()?;
            key["pose"]["translate"] = json!(p.translate);
        }
    }
    Ok(())
}

pub(super) fn compose(
    group: &Value,
    parents: &[Pose],
    child: &mut Value,
    total: u32,
) -> Result<(), Error> {
    let first = &parents[0];
    let moving_axes = parents
        .iter()
        .any(|p| p.rotation != first.rotation || p.scale != first.scale);
    let animated = moving_axes
        || parents.iter().any(|p| {
            p.translate != first.translate || (!translation_only(first) && p.pivot != first.pivot)
        });
    if animated && !synchronized(group, child, total)? {
        return Err(invalid(
            "Match the group's start, duration, direction, key times and simple easing, or keep the animated group.",
        ));
    }
    if !animated && translation_only(first) {
        return translate(child, first.translate);
    } else if child["channels"]
        .as_object()
        .is_some_and(|c| c.keys().any(|name| is_transform(name)))
    {
        return Err(invalid(
            "Keep the group or put child transforms on geometry keys. Only a fixed group translation can be applied to independent transforms.",
        ));
    }
    let local = poses(child)?;
    if moving_axes && !local.iter().all(translation_only) {
        return Err(invalid(
            "Keep the animated rotation or scale in its own group when the child also rotates or scales.",
        ));
    }
    let [sx, sy] = first.scale;
    if !moving_axes
        && sx != sy
        && (local[0].rotation % 90. != 0. || local.iter().any(|p| p.rotation != local[0].rotation))
    {
        return Err(invalid(
            "Use uniform group scale or fixed child rotation in 90 degree steps to avoid shear.",
        ));
    }
    for (i, key) in child["keyframes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        let p = if animated { &parents[i] } else { first };
        let c = &local[i];
        let mut out = c.clone();
        if moving_axes {
            // P * T(d) has pivot P.pivot - d, without sampling a rotating offset.
            out.translate = add(p.translate, c.translate);
            out.pivot = sub(p.pivot, c.translate);
            out.scale = p.scale;
            out.rotation = p.rotation;
        } else if translation_only(p) {
            out.translate = add(p.translate, c.translate);
        } else {
            // With fixed group axes G = R * S, the new translation about
            // child pivot q is t + (pivot - q) + G(child_t + q - pivot).
            // This is affine in the animated values throughout each interval.
            let delta = sub(p.pivot, c.pivot);
            let [x, y] = sub(c.translate, delta);
            let (sin, cos) = sin_cos(p.rotation);
            let offset = [cos * sx * x - sin * sy * y, sin * sx * x + cos * sy * y];
            out.translate = add(p.translate, add(delta, offset));
            out.rotation += p.rotation;
            let [a, b] = if c.rotation % 180. == 0. {
                [sx, sy]
            } else {
                [sy, sx]
            };
            out.scale = [a * c.scale[0], b * c.scale[1]];
        }
        out.validate()?;
        if out.translate != c.translate {
            key["pose"]["translate"] = json!(out.translate);
        }
        if out.pivot != c.pivot {
            key["pose"]["pivot"] = json!(out.pivot);
        }
        if out.rotation != c.rotation {
            key["pose"]["rotation"] = out.rotation.into();
        }
        if out.scale != c.scale {
            key["pose"]["scale"] = json!(out.scale);
        }
    }
    Ok(())
}

fn add([x, y]: [f64; 2], [a, b]: [f64; 2]) -> [f64; 2] {
    [x + a, y + b]
}

fn sub([x, y]: [f64; 2], [a, b]: [f64; 2]) -> [f64; 2] {
    [x - a, y - b]
}

pub(super) fn sin_cos(degrees: f64) -> (f64, f64) {
    match degrees.rem_euclid(360.) {
        0. => (0., 1.),
        90. => (1., 0.),
        180. => (0., -1.),
        270. => (-1., 0.),
        angle => angle.to_radians().sin_cos(),
    }
}
