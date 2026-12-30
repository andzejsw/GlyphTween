//! Map one Android vector layer to a canonical SVG and pose.

use super::vector::{invalid, unsupported};
use crate::{
    Error,
    svg::{Icon, pose::Pose},
};
use serde_json::Value;

pub(super) fn argb(value: &str) -> Result<[u8; 4], Error> {
    let bad = || invalid("Use Android hex colors such as #rgb, #argb, #rrggbb or #aarrggbb.");
    let raw = value.trim();
    let digits = raw.strip_prefix('#').unwrap_or(raw);
    if !matches!(digits.len(), 3 | 4 | 6 | 8) || !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(bad());
    }
    let mut channels = [255; 4];
    let width = if digits.len() <= 4 { 1 } else { 2 };
    let skip = 4 - digits.len() / width;
    for (i, c) in channels[skip..].iter_mut().enumerate() {
        let hex = &digits[i * width..(i + 1) * width];
        *c = u8::from_str_radix(hex, 16).map_err(|_| bad())? * if width == 1 { 17 } else { 1 };
    }
    Ok(channels)
}

fn supported(kind: &str, name: &str) -> bool {
    match name {
        "id" | "name" | "type" | "children" => true,
        "width" | "height" | "canvasColor" => kind == "vector",
        "alpha" => matches!(kind, "vector" | "group"),
        "translateX" | "translateY" | "scaleX" | "scaleY" | "pivotX" | "pivotY" | "rotation" => {
            matches!(kind, "vector" | "group" | "path")
        }
        "pathData" | "fillType" => matches!(kind, "path" | "mask"),
        "fillColor" | "fillAlpha" | "strokeColor" | "strokeAlpha" | "strokeWidth"
        | "strokeLinecap" | "strokeLinejoin" | "strokeMiterLimit" | "trimPathStart"
        | "trimPathEnd" | "trimPathOffset" => kind == "path",
        _ => false,
    }
}

fn text<'a>(layer: &'a Value, name: &str, default: &'a str) -> Result<&'a str, Error> {
    match layer.get(name) {
        None => Ok(default),
        Some(v) => v
            .as_str()
            .ok_or_else(|| invalid(format!("Provide {name} as a string."))),
    }
}

fn number(layer: &Value, name: &str, default: f64) -> Result<f64, Error> {
    match layer.get(name) {
        None => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|n| n.abs() <= 1e12)
            .ok_or_else(|| invalid(format!("Provide a finite {name} between -1e12 and 1e12."))),
    }
}

// Android puts alpha before RGB. Keep even fully transparent colors so
// the same property can be animated to an opaque color in a later keyframe.
fn paint(layer: &Value, color: &str, alpha: &str) -> Result<(Option<String>, f64), Error> {
    let opacity = number(layer, alpha, 1.)?;
    if !(0.0..=1.0).contains(&opacity) {
        return Err(invalid(format!("Keep {alpha} between 0 and 1.")));
    }
    let value = text(layer, color, "")?;
    if value.is_empty() {
        return Ok((None, opacity));
    }
    let [a, r, g, b] = argb(value).map_err(|_| {
        invalid(format!(
            "Use #RGB, #ARGB, #RRGGBB, #AARRGGBB or an empty {color}."
        ))
    })?;
    Ok((
        Some(format!("#{r:02x}{g:02x}{b:02x}")),
        opacity * f64::from(a) / 255.,
    ))
}

fn path(layer: &Value, mask: bool, pose: &mut Pose) -> Result<String, Error> {
    let d = text(layer, "pathData", "")?;
    if d.trim().is_empty() || d.contains(['<', '>', '&', '"', '\'']) {
        return Err(invalid(
            "Provide pathData containing only SVG path commands and coordinates.",
        ));
    }
    let rule = match text(layer, "fillType", "nonZero")? {
        "nonZero" => "nonzero",
        "evenOdd" => "evenodd",
        _ => return Err(invalid("Use nonZero or evenOdd for fillType.")),
    };
    if mask {
        return Ok(format!(r#"<path d="{d}" fill-rule="{rule}"/>"#));
    }

    (pose.fill, pose.fill_opacity) = paint(layer, "fillColor", "fillAlpha")?;
    (pose.stroke, pose.stroke_opacity) = paint(layer, "strokeColor", "strokeAlpha")?;
    let width = number(layer, "strokeWidth", 0.)?;
    if width < 0. {
        return Err(invalid("Use a nonnegative strokeWidth."));
    }
    pose.stroke_width = pose.stroke.as_ref().map(|_| width);
    pose.trim_start = number(layer, "trimPathStart", 0.)?;
    pose.trim_end = number(layer, "trimPathEnd", 1.)?;
    pose.trim_offset = number(layer, "trimPathOffset", 0.)?;
    let cap = text(layer, "strokeLinecap", "butt")?;
    let join = text(layer, "strokeLinejoin", "miter")?;
    if !matches!(cap, "butt" | "round" | "square") {
        return Err(invalid("Use butt, round or square for strokeLinecap."));
    }
    if !matches!(join, "miter" | "round" | "bevel") {
        return Err(invalid("Use miter, round or bevel for strokeLinejoin."));
    }
    let miter = number(layer, "strokeMiterLimit", 4.)?;
    if miter < 1. {
        return Err(invalid("Use a strokeMiterLimit of at least 1."));
    }
    // Animated paint belongs to the pose. An absent fill must remain
    // unpainted instead of inheriting SVG's default black.
    Ok(format!(
        r#"<path d="{d}" fill="none" fill-rule="{rule}" stroke-linecap="{cap}" stroke-linejoin="{join}" stroke-miterlimit="{miter}"/>"#
    ))
}

pub(super) fn key(layer: &Value, width: f64, height: f64) -> Result<(String, Pose), Error> {
    let fields = layer
        .as_object()
        .ok_or_else(|| invalid("Provide a layer object."))?;
    let kind = text(layer, "type", "")?;
    if !matches!(kind, "vector" | "group" | "path" | "mask") {
        return Err(unsupported("Use vector, group, path or mask layers."));
    }
    if let Some(name) = fields.keys().find(|k| !supported(kind, k)) {
        return Err(unsupported(format!(
            "Remove or flatten {name} on the {kind} layer."
        )));
    }
    let n = |name, default| number(layer, name, default);
    let mut pose = Pose {
        translate: [n("translateX", 0.)?, n("translateY", 0.)?],
        scale: [n("scaleX", 1.)?, n("scaleY", 1.)?],
        pivot: [n("pivotX", 0.)?, n("pivotY", 0.)?],
        rotation: n("rotation", 0.)?,
        opacity: n("alpha", 1.)?,
        ..Pose::default()
    };
    let path = if matches!(kind, "vector" | "group") {
        // The parent track carries the transform without painting anything.
        r#"<path fill="none" d="M0 0"/>"#.to_owned()
    } else {
        path(layer, kind == "mask", &mut pose)?
    };
    pose.validate()?;
    let xml = format!(r#"<svg viewBox="0 0 {width} {height}">{path}</svg>"#);
    let svg = Icon::normalize(&xml, None, false)?.render();
    Ok((svg, pose))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalizes_arcs_and_keeps_animated_paint_outside_the_path() {
        let layer = json!({
            "type":"path","pathData":"m1 1 a3 3 0 0 1 6 0",
            "fillColor":"#80A03344","fillAlpha":0.5,"strokeColor":"#0C3",
            "strokeAlpha":0.25,"strokeWidth":1.5,"strokeLinecap":"round",
            "strokeLinejoin":"bevel","trimPathStart":0.25,"trimPathEnd":0.75,
            "trimPathOffset":0.15,"fillType":"evenOdd","pivotX":7,"translateY":-1
        });
        let (svg, p) = key(&layer, 40., 20.).unwrap();
        crate::svg::Pair::parse(&svg, &svg).unwrap();
        assert!(svg.contains(r#"viewBox="0 0 40 20""#));
        assert!(svg.contains('C'));
        assert!(svg.contains(r#"fill-rule="evenodd""#));
        assert!(svg.contains(r#"stroke-linecap="round""#));
        assert!(svg.contains(r#"stroke-linejoin="bevel""#));
        assert_eq!(p.fill.as_deref(), Some("#a03344"));
        assert_eq!(p.fill_opacity, 64. / 255.);
        assert_eq!(p.stroke.as_deref(), Some("#00cc33"));
        assert_eq!(p.stroke_opacity, 0.25);
        assert_eq!(p.stroke_width, Some(1.5));
        assert_eq!(
            (p.trim_start, p.trim_end, p.trim_offset),
            (0.25, 0.75, 0.15)
        );
        assert_eq!(p.pivot, [7., 0.]);
        assert_eq!(p.translate, [0., -1.]);
    }

    #[test]
    fn transparent_paint_retains_rgb_while_empty_paint_is_absent() {
        let mut layer = json!({"type":"path","pathData":"M2 3H5","fillColor":""});
        let (base, absent) = key(&layer, 8., 8.).unwrap();
        assert!(base.contains(r#"fill="none""#));
        assert_eq!(absent.fill, None);
        assert_eq!(absent.stroke, None);
        layer["fillColor"] = json!("#00FF0000");
        layer["strokeColor"] = json!("#1A88AA");
        let (svg, p) = key(&layer, 8., 8.).unwrap();
        assert_eq!(base, svg);
        assert_eq!(p.fill.as_deref(), Some("#ff0000"));
        assert_eq!(p.fill_opacity, 0.);
        assert_eq!(p.stroke_width, Some(0.));
        layer["fillColor"] = json!("#ff0000");
        let (opaque, p) = key(&layer, 8., 8.).unwrap();
        assert_eq!(opaque, svg);
        assert_eq!(p.fill_opacity, 1.);
    }

    #[test]
    fn containers_carry_poses_and_masks_keep_clip_geometry() {
        let vector = json!({"type":"vector","alpha":0.4,"canvasColor":"#fff"});
        let (root, p) = key(&vector, 20., 10.).unwrap();
        assert_eq!(p.opacity, 0.4);
        assert!(root.contains(r#"fill="none""#));
        let group = json!({"type":"group","pivotY":5,"rotation":90,"scaleX":2,"translateX":-3});
        let (child, p) = key(&group, 20., 10.).unwrap();
        assert_eq!(root, child);
        assert_eq!(p.pivot, [0., 5.]);
        assert_eq!(p.rotation, 90.);
        assert_eq!(p.scale, [2., 1.]);
        assert_eq!(p.translate, [-3., 0.]);
        let mask = json!({"type":"mask","pathData":"M1 1H5V5Z","fillType":"evenOdd"});
        let (clip, _) = key(&mask, 20., 10.).unwrap();
        assert!(!clip.contains(r#"fill="none""#));
        assert!(clip.contains(r#"fill-rule="evenodd""#));
    }

    #[test]
    fn rejects_invalid_and_unrepresentable_attributes() {
        for field in [
            json!({"pathData":"M2 3\"/><rect width=\"4\" height=\"5"}),
            json!({"strokeLinecap":"butt\" onclick=\"alert()"}),
            json!({"fillColor":"#ffffffaa9"}),
            json!({"fillColor":"#11ff0000","fillAlpha":2}),
            json!({"fillType":"non-zero"}),
            json!({"strokeWidth":-1}),
            json!({"trimPathEnd":0.3,"trimPathStart":0.7}),
            json!({"rotation":"90"}),
            json!({"strokeColor":"#fff","strokeMiterLimit":0.5,"strokeWidth":1}),
            json!({"gradient":"linear"}),
        ] {
            let mut layer = json!({"type":"path","pathData":"M1 1L2 2"});
            layer
                .as_object_mut()
                .unwrap()
                .extend(field.as_object().unwrap().clone());
            assert!(key(&layer, 10., 10.).is_err(), "{field}");
        }
    }
}
