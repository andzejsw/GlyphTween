//! Combine leaf artwork without flattening its animated ancestors.
mod hold;
mod paint;
use super::{Budget, Error, Value, group_poses, invalid, transforms::is_transform};
use crate::{
    svg::{
        self, Guidance, morph, path_ops,
        pose::Pose,
        timeline::{Keyframe, Spec, Track},
    },
    timeline_edit::parse,
};
use serde_json::json;

pub(super) fn edit(
    tracks: &mut Vec<Value>,
    mut indices: Vec<usize>,
    data: &Value,
    total: u32,
    budget: &mut Budget,
) -> Result<(), Error> {
    let keep = data
        .get("keep_target")
        .map(parse::<bool>)
        .transpose()?
        .unwrap_or(false);
    let morph = data["op"] == "morph_tracks";
    let mut operands = scene(Vec::new(), total);
    for &i in &indices {
        let layer = &tracks[i];
        budget.charge(layer, 6)?;
        let mut track: Track = parse(layer)?;
        track.hidden = false;
        track.parent = None;
        operands.tracks.push(track);
    }
    // A previous add_track may have supplied malformed channels or a different
    // viewBox. Check before consuming tracks and removing their old channels.
    operands.compile()?;
    let paint_only = !morph && !fixed(&operands.tracks[0]);
    if paint_only {
        paint::separate(&mut operands.tracks[0])?;
    }
    let animated = morph && (!fixed(&operands.tracks[0]) || data.get("return_at").is_some());
    let keys = if animated {
        let mut keys = hold::insert(
            &operands.tracks[0],
            &operands.tracks[1],
            &tracks[indices[0]],
            data,
        )?;
        let from = &operands.tracks[0].keyframes[0].pose;
        let to = &operands.tracks[1].keyframes[0].pose;
        let poses_differ = from.fill.is_some() != to.fill.is_some()
            || from.stroke.is_some() != to.stroke.is_some()
            || from.stroke_width.is_some() != to.stroke_width.is_some();
        let frames = keys.as_array_mut().unwrap();
        if poses_differ || svg::reconcile(frames).is_err() {
            morph::harmonize(frames, &operands.tracks[0])?;
            svg::reconcile(frames)?;
        }
        keys
    } else {
        let mut groups = Vec::new();
        for (&i, track) in indices.iter().zip(&mut operands.tracks) {
            groups.push(operand(&tracks[i], track, morph).map_err(|mut e| {
                e.hint = format!("Track {}. {}", tracks[i]["id"], e.hint);
                e
            })?);
        }
        if morph {
            transition(operands, groups, data)?
        } else {
            let operation = data["operation"]
                .as_str()
                .ok_or_else(|| invalid("Provide the Boolean operation name."))?;
            combine(operands, operation, groups[0].opacity)?
        }
    };
    budget.charge(&keys, 6)?;
    let source = &mut tracks[indices[0]];
    if paint_only {
        paint::restore(source, &keys, budget)?;
    } else {
        source["keyframes"] = keys;
        if !animated {
            source.as_object_mut().unwrap().remove("channels");
        }
    }
    if !keep {
        // Operands can be in any order, including before the source.
        indices[1..].sort_unstable();
        for &i in indices[1..].iter().rev() {
            tracks.remove(i);
        }
    }
    Ok(())
}

// Merge a set in the first member's parent coordinates. Reuse the normal
// geometry editor so incompatible paints cannot silently become one paint.
pub(super) fn collapse(
    tracks: &mut Vec<Value>,
    ids: &[Value],
    total: u32,
    budget: &mut Budget,
    cross: bool,
) -> Result<(), Error> {
    let data = json!({"tracks":ids,"cross_group":cross});
    let mut indices = super::selection(tracks, &data, "morph_sets")?;
    let first = indices[0];
    let mut group = scene(Vec::new(), total);
    for &i in &indices {
        if i != first && cross {
            super::cross::map_target(tracks, first, i, total, budget)?;
        }
        budget.charge(&tracks[i], 6)?;
        let mut t: Track = parse(&tracks[i])?;
        t.parent = None;
        t.hidden = false;
        if !fixed(&t)
            || t.channels.keys().any(|k| k.starts_with("trim_"))
            || t.keyframes.iter().any(|k| {
                k.pose.trim_start != 0. || k.pose.trim_end != 1. || k.pose.trim_offset != 0.
            })
        {
            return Err(invalid(
                "Combine static untrimmed artwork or morph pairs independently.",
            ));
        }
        group.tracks.push(t);
    }
    let frame = group.compile()?.frame(0.);
    let count = svg::xml(&frame)?
        .descendants()
        .filter(|n| n.has_tag_name("path"))
        .count();
    if !(2..=257).contains(&count) {
        return Err(invalid("Combine between 2 and 257 paths."));
    }
    let ops = Value::Array(vec![json!({"op":"combine"}); count - 1]);
    let mut result = svg::Icon::normalize(&frame, None, true)?.apply_edits(&ops, true)?;
    let svg = result["svg"].take();
    let keys = json!([{"at":0,"svg":svg},{"at":1,"svg":svg}]);
    budget.charge(&keys, 4)?;
    tracks[first]["keyframes"] = keys;
    tracks[first].as_object_mut().unwrap().remove("channels");
    indices[1..].sort_unstable();
    for &i in indices[1..].iter().rev() {
        tracks.remove(i);
    }
    Ok(())
}

fn fixed(t: &Track) -> bool {
    let first = &t.keyframes[0];
    t.keyframes
        .iter()
        .all(|k| k.svg == first.svg && k.pose == first.pose)
        && t.channels
            .values()
            .all(|c| c.windows(2).all(|p| p[0].value == p[1].value))
}

// Use the normal timeline sampler to resolve inherited styles, pose overrides
// and constant channels. Group opacity must stay separate from path paint.
fn operand(layer: &Value, t: &mut Track, morph: bool) -> Result<Pose, Error> {
    let first = &t.keyframes[0];
    if !fixed(t) {
        return Err(invalid(
            "Choose static artwork. Move shared animation onto a parent track first.",
        ));
    }
    if first.pose.trim_start != 0.
        || first.pose.trim_end != 1.
        || first.pose.trim_offset != 0.
        || t.channels.keys().any(|n| n.starts_with("trim_"))
    {
        return Err(invalid(
            "Apply trim after editing. Realigning a contour can change its starting point.",
        ));
    }
    // Independent paint was detached before combining geometry. Its clock
    // need not line up with the geometry keys used to resolve transforms.
    let group = group_poses(layer, t.channels.contains_key("opacity"))?.swap_remove(0);
    t.channels
        .retain(|name, _| name != "opacity" && !(morph && is_transform(name)));
    for k in &mut t.keyframes {
        k.pose.opacity = 1.;
        if morph {
            k.pose.translate = [0.; 2];
            k.pose.pivot = [0.; 2];
            k.pose.scale = [1.; 2];
            k.pose.rotation = 0.;
        }
    }
    Ok(group)
}

fn scene(tracks: Vec<Track>, duration_ms: u32) -> Spec {
    Spec {
        generated_fades: false,
        opacity: None,
        version: 2,
        duration_ms,
        delay_ms: 0,
        repeat: false,
        tracks,
    }
}

fn combine(operands: Spec, operation: &str, opacity: f64) -> Result<Value, Error> {
    let count = operands.tracks.len();
    let pose = Pose {
        opacity,
        ..Pose::default()
    };
    let scene = operands.compile()?.frame(0.);
    if svg::xml(&scene)?
        .descendants()
        .filter(|n| n.has_tag_name("path"))
        .count()
        != count
    {
        return Err(invalid(
            "Use one filled path per track. Combine contours with edit_paths first.",
        ));
    }
    let svg = path_ops::boolean(&scene, operation)?;
    let key = |at| Keyframe {
        at,
        svg: svg.clone(),
        pose: pose.clone(),
        easing: None,
    };
    Ok(json!([key(0.), key(1.)]))
}

fn transition(operands: Spec, groups: Vec<Pose>, data: &Value) -> Result<Value, Error> {
    let at = data.get("at").map(parse::<f64>).transpose()?.unwrap_or(0.);
    let end = data.get("end").map(parse::<f64>).transpose()?.unwrap_or(1.);
    if !(0. <= at && at < end && end <= 1.) {
        return Err(invalid(
            "Use 0 <= at < end <= 1 in the source track's local key times.",
        ));
    }
    let easing: Option<String> = parse(&data["easing"])?;
    if let Some(name) = &easing {
        crate::timing::segments(name, false)?;
    }
    let total = operands.duration_ms;
    let mut endpoints = operands
        .tracks
        .into_iter()
        .map(|track| scene(vec![track], total).compile().map(|t| t.frame(0.)));
    let prepared = morph::prepare(
        &endpoints.next().unwrap()?,
        &endpoints.next().unwrap()?,
        None,
        &Guidance::default(),
    )?;
    let mut animation = prepared.motion.sequence(total, 0, false, false, None);
    if animation.tracks.len() != 1 {
        return Err(invalid(
            "Choose compatible outlines that fit one track. Morph separate painted paths individually.",
        ));
    }
    let mut frames = animation.tracks.remove(0).keyframes;
    for (key, p) in frames.iter_mut().zip(groups) {
        key.pose.translate = p.translate;
        key.pose.pivot = p.pivot;
        key.pose.scale = p.scale;
        key.pose.rotation = p.rotation;
        key.pose.opacity *= p.opacity;
    }
    let mut keys = Vec::new();
    if at > 0. {
        keys.push(frames[0].clone());
    }
    frames[0].at = at;
    frames[0].easing = easing;
    frames[1].at = end;
    keys.extend(frames);
    if end < 1. {
        keys.push(Keyframe {
            at: 1.,
            ..keys.last().unwrap().clone()
        });
    }
    Ok(json!(keys))
}
