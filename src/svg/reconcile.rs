use super::{Error, Geometry, Icon, Pair};
use serde_json::Value;

pub(crate) fn reconcile(keys: &mut [Value]) -> Result<bool, Error> {
    if keys.len() < 2 {
        return Ok(false);
    }

    let sources: Vec<&str> = keys
        .iter()
        .map(|key| {
            key.get("svg").and_then(Value::as_str).ok_or_else(|| {
                Error::invalid("INVALID_TIMELINE_EDIT", "Provide SVG text on each key.")
            })
        })
        .collect::<Result<_, _>>()?;

    if sources
        .windows(2)
        .all(|pair| Pair::parse(pair[0], pair[1]).is_ok())
    {
        return Ok(false);
    }

    let mut icons = Vec::with_capacity(sources.len());
    for &source in &sources {
        icons.push(Icon::normalize(source, None, true)?);
    }
    drop(sources);

    let first = &icons[0];
    for icon in icons.iter().skip(1) {
        if icon.viewport != first.viewport {
            return Err(Error::invalid(
                "INVALID_TIMELINE_EDIT",
                "Use the same viewBox on every geometry key.",
            ));
        }
        if icon.paths.len() != first.paths.len() {
            return Err(Error::invalid(
                "INVALID_TIMELINE_EDIT",
                "Use the same path count and order on each key.",
            ));
        }
        for (path_index, (path, expected)) in icon.paths.iter().zip(&first.paths).enumerate() {
            if path.style != expected.style {
                return Err(Error::invalid(
                    "INVALID_TIMELINE_EDIT",
                    "Keep path paint identical across keys. Use pose or channels for color changes.",
                )
                .at_path(path_index + 1));
            }
        }
    }

    let path_count = icons[0].paths.len();
    let mut budget = 131_072usize;

    for path_index in 0..path_count {
        let first_data = &icons[0].paths[path_index].data;
        let differs = icons
            .iter()
            .skip(1)
            .any(|icon| first_data.check(&icon.paths[path_index].data).is_err());

        if !differs {
            continue;
        }

        let mut paths: Vec<_> = icons
            .iter_mut()
            .map(|icon| &mut icon.paths[path_index])
            .collect();
        Geometry::align_authored(&mut paths, &mut budget)
            .map_err(|error| error.at_path(path_index + 1))?;
    }

    for (key, icon) in keys.iter_mut().zip(&icons) {
        key["svg"] = icon.render().into();
    }
    Ok(true)
}
