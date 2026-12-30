use super::{Error, Pose, Track, paints};
use crate::svg::Icon;
use serde_json::Value;

pub(crate) fn harmonize(keys: &mut [Value], source: &Track) -> Result<(), Error> {
    let mut icons = Vec::with_capacity(keys.len());
    let mut styles = Vec::with_capacity(keys.len());
    let mut poses = Vec::with_capacity(keys.len());

    for key in keys.iter() {
        let svg = key.get("svg").and_then(Value::as_str).ok_or_else(|| {
            Error::invalid("INVALID_TIMELINE_EDIT", "key is missing an svg string")
        })?;
        let icon = Icon::normalize(svg, None, true)?;
        if icon.paths.len() != 1 {
            return Err(Error::invalid(
                "INVALID_TIMELINE_EDIT",
                "SVG must contain exactly one path",
            ));
        }
        let pose: Pose = match key.get("pose") {
            None | Some(Value::Null) => Pose::default(),
            Some(value) => serde_json::from_value(value.clone())
                .map_err(|_| Error::invalid("INVALID_TIMELINE_EDIT", "invalid pose override"))?,
        };
        let mut style = icon.paths[0].style.clone();
        pose.apply(&mut style);
        icons.push(icon);
        styles.push(style);
        poses.push(pose);
    }

    let style_refs: Vec<_> = styles.iter().collect();
    let (common, paint_poses) = paints(&style_refs)?;

    // Independent channels override pose fields. Refuse changes that would
    // be hidden by that clock, but keep unrelated channels and transforms.
    for p in &paint_poses {
        for (name, changed) in [
            ("fill", p.fill.is_some()),
            ("stroke", p.stroke.is_some()),
            ("stroke_width", p.stroke_width.is_some()),
            ("fill_opacity", p.fill_opacity != 1.),
            ("stroke_opacity", p.stroke_opacity != 1.),
            ("opacity", p.opacity != 1.),
        ] {
            if changed && source.channels.contains_key(name) {
                return Err(Error::invalid(
                    "INVALID_TIMELINE_EDIT",
                    format!("Move the {name} transition into the existing channel first."),
                ));
            }
        }
    }

    for (((key, icon), mut pose), paint) in
        keys.iter_mut().zip(&mut icons).zip(poses).zip(paint_poses)
    {
        icon.paths[0].style = common.clone();
        key["svg"] = Value::String(icon.render());
        pose.fill = paint.fill;
        pose.stroke = paint.stroke;
        pose.stroke_width = paint.stroke_width;
        pose.fill_opacity *= paint.fill_opacity;
        pose.stroke_opacity *= paint.stroke_opacity;
        pose.opacity *= paint.opacity;
        key["pose"] = serde_json::to_value(pose)
            .map_err(|_| Error::invalid("INVALID_TIMELINE_EDIT", "could not serialize pose"))?;
    }

    Ok(())
}
