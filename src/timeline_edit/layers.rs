//! Layer edits keep the native paths, IDs and key times intact.
use super::{Budget, array, find, invalid, parse, pose, span, time};
use crate::{Error, svg::pose::Pose, timing::Easing};
use serde_json::{Value, json};

pub(super) fn edit(project: &mut Value, data: &Value, budget: &mut Budget) -> Result<(), Error> {
    let total = project["duration_ms"].as_u64().unwrap() as u32;
    let tracks = project["tracks"].as_array_mut().unwrap();
    let i = find(tracks, &data["track"])?;
    if data["op"] == "convert_track" {
        let mask = data["mask"]
            .as_bool()
            .ok_or_else(|| invalid("Set mask to true for clipping or false for drawing."))?;
        if mask {
            if !tracks[i]["clip_svg"].is_null() {
                return Err(invalid(
                    "Move clip_svg to a separate parent before converting this track to a mask.",
                ));
            }
            if !tracks
                .iter()
                .enumerate()
                .any(|(j, t)| j != i && t["mask"] != true)
            {
                return Err(invalid(
                    "Add a drawing track before converting the last drawing to a mask.",
                ));
            }
            tracks[i]["mask"] = true.into();
        } else if tracks[i]["mask"] == true {
            tracks[i].as_object_mut().unwrap().remove("mask");
        }
        return Ok(());
    }

    // Both the group and its children may paint. Promote only direct children
    // immediately after the group's own drawing, even in an interleaved list.
    let (mut children, mut rest): (Vec<_>, Vec<_>) = std::mem::take(tracks)
        .into_iter()
        .partition(|t| t["parent"] == data["track"]);
    if children.is_empty() {
        return Err(invalid("Choose a group track with at least one child."));
    }
    let i = find(&rest, &data["track"])?;
    let group = &rest[i];
    if group["mask"] == true || !group["clip_svg"].is_null() {
        return Err(invalid(
            "Keep the clipping group to preserve its mask or clip_svg on all children.",
        ));
    }
    let poses = group_poses(group)?;
    if poses.iter().any(|p| p.opacity != 1.) {
        return Err(invalid(
            "Keep the group to preserve compositing, or use constant group opacity 1.",
        ));
    }
    for child in &mut children {
        compose(group, &poses, child, total).map_err(|mut e| {
            e.hint = format!("Child {}. {}", child["id"], e.hint);
            e
        })?;
        if group["parent"].is_null() {
            child.as_object_mut().unwrap().remove("parent");
        } else {
            child["parent"] = budget.copy(&group["parent"])?;
        }
    }
    rest.splice(i + 1..i + 1, children);
    *tracks = rest;
    Ok(())
}

fn poses(track: &Value) -> Result<Vec<Pose>, Error> {
    array(&track["keyframes"])?.iter().map(pose).collect()
}

// A channel supersedes the corresponding pose property. A constant channel
// has no clock dependency, and matching keys need no resampling.
fn group_poses(group: &Value) -> Result<Vec<Pose>, Error> {
    let mut out = poses(group)?;
    for name in ["translate", "pivot", "rotation", "scale", "opacity"] {
        let Some(channel) = group["channels"].get(name) else {
            continue;
        };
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
            match name {
                "translate" => p.translate = parse(value)?,
                "pivot" => p.pivot = parse(value)?,
                "rotation" => p.rotation = parse(value)?,
                "scale" => p.scale = parse(value)?,
                _ => p.opacity = parse(value)?,
            }
            p.validate()?;
        }
    }
    Ok(out)
}

fn has_channel(track: &Value, name: &str) -> bool {
    track["channels"].get(name).is_some()
}

fn has_transform_channel(track: &Value) -> bool {
    ["translate", "pivot", "rotation", "scale"]
        .iter()
        .any(|name| has_channel(track, name))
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

fn compose(group: &Value, parents: &[Pose], child: &mut Value, total: u32) -> Result<(), Error> {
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
        if first.translate == [0.; 2] {
            return Ok(());
        }
        if has_channel(child, "translate") {
            let keys = child["channels"]["translate"]
                .as_array_mut()
                .ok_or_else(|| invalid("Use an array of translation keys."))?;
            for key in keys {
                let mut p = Pose {
                    translate: parse(&key["value"])?,
                    ..Pose::default()
                };
                p.translate = add(first.translate, p.translate);
                p.validate()?;
                key["value"] = json!(p.translate);
            }
            return Ok(());
        }
    } else if has_transform_channel(child) {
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

fn sin_cos(degrees: f64) -> (f64, f64) {
    match degrees.rem_euclid(360.) {
        0. => (0., 1.),
        90. => (1., 0.),
        180. => (0., -1.),
        270. => (-1., 0.),
        angle => angle.to_radians().sin_cos(),
    }
}
