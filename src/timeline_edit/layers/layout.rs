//! Align tight curve bounds in the common parent's coordinate system.
use super::{
    Error, Icon, Value, array, group_poses, invalid,
    transforms::{sin_cos, translate},
};
use kurbo::{Affine, Rect};

fn bounds(layer: &Value) -> Result<(Rect, Rect), Error> {
    let keys = array(&layer["keyframes"])?;
    let poses = group_poses(layer, false)?;
    let p = &poses[0];
    if keys.iter().any(|k| k["svg"] != keys[0]["svg"])
        || poses.iter().any(|q| {
            q.translate != p.translate
                || q.scale != p.scale
                || q.rotation != p.rotation
                || q.pivot != p.pivot
        })
    {
        return Err(invalid(
            "Choose fixed geometry and transforms. Move shared motion to a parent first.",
        ));
    }
    let [x, y] = p.pivot;
    let [dx, dy] = p.translate;
    let [sx, sy] = p.scale;
    let (sin, cos) = sin_cos(p.rotation);
    let transform = Affine::translate((x + dx, y + dy))
        * Affine::new([cos * sx, sin * sx, -sin * sy, cos * sy, 0., 0.])
        * Affine::translate((-x, -y));
    Icon::normalize(
        keys[0]["svg"]
            .as_str()
            .ok_or_else(|| invalid("Provide SVG text."))?,
        None,
        false,
    )?
    .layout_bounds(transform)
}

pub(super) fn edit(tracks: &mut [Value], indices: Vec<usize>, data: &Value) -> Result<(), Error> {
    let mut items = Vec::new();
    let mut canvas = Rect::ZERO;
    for i in indices {
        let (viewport, rect) = bounds(&tracks[i]).map_err(|mut e| {
            e.hint = format!("Track {}. {}", tracks[i]["id"], e.hint);
            e
        })?;
        canvas = viewport;
        items.push((i, rect));
    }
    if data["op"] == "distribute_tracks" {
        return distribute(tracks, &mut items, data);
    }
    let reference = match data.get("reference").map(Value::as_str) {
        None | Some(Some("selection")) => items
            .iter()
            .map(|(_, r)| *r)
            .reduce(|a, b| a.union(b))
            .unwrap(),
        Some(Some("first")) => items[0].1,
        Some(Some("canvas")) if tracks[items[0].0]["parent"].is_null() => canvas,
        Some(Some("canvas")) => return Err(invalid("Use root tracks for canvas alignment.")),
        _ => return Err(invalid("Choose selection, first or canvas for reference.")),
    };
    for (i, r) in items {
        let c = reference.center() - r.center();
        let delta = match data["edge"].as_str() {
            Some("left") => [reference.x0 - r.x0, 0.],
            Some("right") => [reference.x1 - r.x1, 0.],
            Some("top") => [0., reference.y0 - r.y0],
            Some("bottom") => [0., reference.y1 - r.y1],
            Some("center_x") => [c.x, 0.],
            Some("center_y") => [0., c.y],
            Some("center") => [c.x, c.y],
            _ => {
                return Err(invalid(
                    "Choose left, right, top, bottom, center_x, center_y or center.",
                ));
            }
        };
        translate(&mut tracks[i], delta)?;
    }
    Ok(())
}

fn distribute(
    tracks: &mut [Value],
    items: &mut [(usize, Rect)],
    data: &Value,
) -> Result<(), Error> {
    let vertical = match data["axis"].as_str() {
        Some("x") => false,
        Some("y") => true,
        _ => return Err(invalid("Choose x or y for the distribution axis.")),
    };
    let gaps = match data.get("spacing").map(Value::as_str) {
        None | Some(Some("centers")) => false,
        Some(Some("gaps")) => true,
        _ => return Err(invalid("Choose centers or gaps for spacing.")),
    };
    let center = |r: Rect| if vertical { r.center().y } else { r.center().x };
    let half = |r: Rect| {
        if !gaps {
            0.
        } else if vertical {
            r.height() / 2.
        } else {
            r.width() / 2.
        }
    };
    items.sort_by(|a, b| center(a.1).total_cmp(&center(b.1)));
    let n = items.len() - 1;
    let first = items[0].1;
    let last = items[n].1;
    let mut pos = center(first) + half(first);
    let occupied: f64 = items[1..n].iter().map(|(_, r)| 2. * half(*r)).sum();
    let step = (center(last) - half(last) - pos - occupied) / n as f64;
    if step < 0. {
        return Err(invalid(
            "Move the end tracks farther apart for non-overlapping gaps.",
        ));
    }
    for &(i, r) in &items[1..n] {
        pos += step + half(r);
        let delta = pos - center(r);
        translate(
            &mut tracks[i],
            if vertical { [0., delta] } else { [delta, 0.] },
        )?;
        pos += half(r);
    }
    Ok(())
}
