use super::{Error, Pose, Track, Value, invalid};

const PAINT: [&str; 3] = ["fill", "fill_opacity", "opacity"];

fn is_paint(name: &str) -> bool {
    PAINT.contains(&name)
}

pub(super) fn separate(track: &mut Track) -> Result<(), Error> {
    for name in PAINT {
        track.channels.remove(name);
    }

    let defaults = Pose::default();
    for keyframe in &mut track.keyframes {
        keyframe.pose.fill.clone_from(&defaults.fill);
        keyframe.pose.fill_opacity = defaults.fill_opacity;
        keyframe.pose.opacity = defaults.opacity;
    }

    if !super::fixed(track) {
        return Err(invalid(
            "Choose static Boolean geometry and transforms. Only fill, fill opacity and opacity may animate on the source.",
        ));
    }
    Ok(())
}

pub(super) fn restore(
    source: &mut Value,
    geometry: &Value,
    budget: &mut super::Budget,
) -> Result<(), Error> {
    let svg = &geometry[0]["svg"];
    for key in source["keyframes"].as_array_mut().unwrap() {
        if let Some(pose) = key.get_mut("pose").and_then(Value::as_object_mut) {
            pose.retain(|name, _| is_paint(name));
        }
        key["svg"] = budget.copy(svg)?;
    }
    if let Some(channels) = source.get_mut("channels").and_then(Value::as_object_mut) {
        channels.retain(|name, _| is_paint(name));
    }
    Ok(())
}
