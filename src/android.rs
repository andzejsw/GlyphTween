//! Android resources for the normalized SVG vocabulary emitted by Pair and Timeline.
//! AAPT2 extracts the nested drawable, animators and interpolators at build time.
use crate::{Error, svg};
use roxmltree::{Document, Node};
use std::fmt::Write;

#[cfg(test)]
mod tests;

const ANDROID: &str = "http://schemas.android.com/apk/res/android";

fn unsupported(reason: &str) -> Error {
    Error::unsupported(
        "UNSUPPORTED_ANDROID",
        format!("{reason} Simplify the artwork or export SVG instead."),
    )
}

fn color(value: &str) -> Result<String, Error> {
    if value == "none" {
        return Ok("#00000000".into());
    }
    let c = value.parse::<svgtypes::Color>().map_err(|_| {
        unsupported("Replace currentColor and paint references with explicit colors.")
    })?;
    let rgb = format!("{:02x}{:02x}{:02x}", c.red, c.green, c.blue);
    // SVG puts alpha last, Android expects it first.
    Ok(if c.alpha == 255 {
        format!("#{rgb}")
    } else {
        format!("#{:02x}{rgb}", c.alpha)
    })
}

fn path_data(d: &str) -> Result<String, Error> {
    if d.len() > 32767 {
        return Err(unsupported(
            "Split path data longer than 32767 bytes for Android resources.",
        ));
    }
    svg::sample_d(d, d, 0.)
}

fn path(node: Node<'_, '_>, out: &mut String) -> Result<(), Error> {
    let get = |key| node.attribute(key);
    let fill = get("fill").unwrap_or("#000000");
    let stroke = get("stroke").unwrap_or("none");
    let opacity: f64 = get("opacity")
        .unwrap_or("1")
        .parse()
        .map_err(|_| unsupported("Invalid path opacity."))?;
    if opacity != 1. && fill != "none" && stroke != "none" {
        return Err(unsupported(
            "A translucent path with both fill and stroke requires group compositing.",
        ));
    }
    let d = path_data(get("d").unwrap_or(""))?;
    write!(
        out,
        r#" android:pathData="{d}" android:fillColor="{}""#,
        color(fill)?
    )
    .unwrap();
    if stroke != "none" {
        write!(
            out,
            r#" android:strokeColor="{}" android:strokeWidth="{}""#,
            color(stroke)?,
            get("stroke-width").unwrap_or("1")
        )
        .unwrap();
    }
    for (attr, target) in [
        ("fill-opacity", "fillAlpha"),
        ("stroke-opacity", "strokeAlpha"),
    ] {
        let alpha = opacity
            * get(attr)
                .unwrap_or("1")
                .parse::<f64>()
                .map_err(|_| unsupported("Invalid paint opacity."))?;
        if alpha != 1. {
            write!(out, r#" android:{target}="{alpha}""#).unwrap();
        }
    }
    for attr in node.attributes() {
        let key = match attr.name() {
            "d" | "fill" | "stroke" | "stroke-width" | "opacity" | "stroke-opacity"
            | "fill-opacity" => continue,
            "stroke-linecap" => "strokeLineCap",
            "stroke-linejoin" => "strokeLineJoin",
            "fill-rule" if attr.value() == "evenodd" => {
                out.push_str(r#" android:fillType="evenOdd""#);
                continue;
            }
            "fill-rule" if attr.value() == "nonzero" => continue,
            "stroke-dasharray" | "stroke-dashoffset" => {
                return Err(unsupported("Remove stroke trimming before Android export."));
            }
            _ => {
                return Err(unsupported(&format!(
                    "Unsupported Android path attribute {}.",
                    attr.name()
                )));
            }
        };
        write!(out, r#" android:{key}="{}""#, attr.value()).unwrap();
    }
    Ok(())
}

// Use the same Android property names for initial values and objectAnimators.
fn properties(kind: &str, text: &str, stroked: bool) -> Result<Vec<(&'static str, String)>, Error> {
    let scalar = |name, value| Ok(vec![(name, value)]);
    match kind {
        "d" => scalar("pathData", path_data(text)?),
        "fill" => scalar("fillColor", color(text)?),
        "stroke" => scalar("strokeColor", color(text)?),
        "stroke-width" => scalar("strokeWidth", text.to_owned()),
        "rotate" => scalar("rotation", text.to_owned()),
        "translate" | "scale" => {
            let (x, y) = text
                .split_once(' ')
                .ok_or_else(|| unsupported("Use two-component group transforms."))?;
            if kind == "scale" && stroked && x != y {
                return Err(unsupported(
                    "Outline strokes before applying nonuniform scale.",
                ));
            }
            let (a, b) = if kind == "scale" {
                ("scaleX", "scaleY")
            } else {
                ("translateX", "translateY")
            };
            Ok(vec![(a, x.into()), (b, y.into())])
        }
        _ => Err(unsupported(&format!(
            "Unsupported Android animation property {kind}."
        ))),
    }
}

fn animator(n: Node<'_, '_>, out: &mut String, stroked: bool) -> Result<(), Error> {
    let invalid =
        || unsupported("Use positive whole millisecond durations and keyframe boundaries.");
    let ms = |value: &str| {
        value
            .strip_suffix("ms")
            .and_then(|v| v.parse::<i32>().ok())
            .ok_or_else(invalid)
    };
    let duration = ms(n.attribute("dur").unwrap_or(""))?;
    let delay = ms(n.attribute("begin").unwrap_or("0ms"))?;
    let kind = n
        .attribute("type")
        .or_else(|| n.attribute("attributeName"))
        .unwrap_or("");
    let values = if let Some(text) = n.attribute("values") {
        text.split(';').collect::<Vec<_>>()
    } else {
        vec![
            n.attribute("from").ok_or_else(invalid)?,
            n.attribute("to").ok_or_else(invalid)?,
        ]
    };
    let frames = values
        .into_iter()
        .map(|s| properties(kind, s, stroked))
        .collect::<Result<Vec<_>, _>>()?;
    let times = n
        .attribute("keyTimes")
        .unwrap_or("0;1")
        .split(';')
        .map(|s| {
            let at = s.parse::<f64>().map_err(|_| invalid())? * f64::from(duration);
            if !at.is_finite() || (at - at.round()).abs() > 1e-6 {
                return Err(invalid());
            }
            Ok(at.round() as i32)
        })
        .collect::<Result<Vec<_>, Error>>()?;
    if delay < 0
        || times.len() != frames.len()
        || times.len() < 2
        || times[0] != 0
        || times.last() != Some(&duration)
        || times.windows(2).any(|p| p[0] >= p[1])
    {
        return Err(invalid());
    }
    let repeat = n.attribute("repeatCount") == Some("indefinite");
    if repeat && frames.len() > 2 {
        return Err(unsupported(
            "Android cannot repeat a sequence of objectAnimators as a unit. Disable looping or use two keyframes.",
        ));
    }
    let splines: Vec<_> = n
        .attribute("keySplines")
        .map(|s| s.split(';').collect())
        .unwrap_or_default();
    match n.attribute("calcMode").unwrap_or("linear") {
        "linear" if splines.is_empty() => (),
        "spline" if splines.len() + 1 == frames.len() => (),
        _ => {
            return Err(unsupported(
                "Use linear timing or one cubic spline for each interval.",
            ));
        }
    }
    for (i, (property, _)) in frames[0].iter().enumerate() {
        let kind = match *property {
            "pathData" => "pathType",
            "fillColor" | "strokeColor" => "colorType",
            _ => "floatType",
        };
        if frames.len() > 2 {
            out.push_str("        <set android:ordering=\"sequentially\">\n");
        }
        for (k, pair) in frames.windows(2).enumerate() {
            let from = &pair[0][i].1;
            let to = &pair[1][i].1;
            let dt = times[k + 1] - times[k];
            write!(out,r#"          <objectAnimator android:propertyName="{property}" android:valueType="{kind}" android:valueFrom="{from}" android:valueTo="{to}" android:duration="{dt}""#).unwrap();
            if k == 0 && delay > 0 {
                write!(out, r#" android:startOffset="{delay}""#).unwrap();
            }
            if repeat {
                out.push_str(" android:repeatCount=\"infinite\"");
            }
            match splines.get(k).copied() {
                None | Some("0 0 1 1") => {
                    out.push_str(" android:interpolator=\"@android:interpolator/linear\"/>\n")
                }
                Some(s) => {
                    let args = s.split_ascii_whitespace().collect::<Vec<_>>();
                    let [x1, y1, x2, y2] = args.as_slice() else {
                        return Err(unsupported("Use a cubic Bézier easing curve."));
                    };
                    writeln!(out,r#">
            <aapt:attr name="android:interpolator">
              <pathInterpolator android:controlX1="{x1}" android:controlY1="{y1}" android:controlX2="{x2}" android:controlY2="{y2}"/>
            </aapt:attr>
          </objectAnimator>"#).unwrap();
                }
            }
        }
        if frames.len() > 2 {
            out.push_str("        </set>\n");
        }
    }
    Ok(())
}

struct Writer {
    vector: String,
    targets: String,
    paths: usize,
    groups: usize,
    animated: bool,
}

impl Writer {
    fn draw(&mut self, node: Node<'_, '_>, depth: usize) -> Result<(), Error> {
        if depth > 64 {
            return Err(unsupported("Flatten the group hierarchy to 64 levels."));
        }
        let group = node.has_tag_name("g");
        let stroked = group && node.descendants().any(|n| n.has_attribute("stroke"));
        let name = if group {
            self.groups += 1;
            format!("group{}", self.groups)
        } else if node.has_tag_name("path") {
            self.paths += 1;
            format!("path{}", self.paths)
        } else {
            return Err(unsupported(
                "Remove clips and non-path elements before Android export.",
            ));
        };
        if group {
            write!(self.vector, r#"    <group android:name="{name}""#).unwrap();
            for attr in node.attributes() {
                if attr.name() != "transform" {
                    return Err(unsupported(
                        "Remove group opacity and clipping or flatten the artwork.",
                    ));
                }
                let (kind, values) = attr
                    .value()
                    .strip_suffix(')')
                    .and_then(|s| s.split_once('('))
                    .ok_or_else(|| {
                        unsupported("Use separate translate, rotate and scale groups.")
                    })?;
                for (prop, value) in properties(kind, values, stroked)? {
                    write!(self.vector, r#" android:{prop}="{value}""#).unwrap();
                }
            }
            self.vector.push_str(">\n");
        } else {
            write!(self.vector, r#"    <path android:name="{name}""#).unwrap();
            path(node, &mut self.vector)?;
            self.vector.push_str("/>\n");
        }
        let mut animations = String::new();
        for child in node.children().filter(Node::is_element) {
            if child.has_tag_name("animate") || child.has_tag_name("animateTransform") {
                if !self.animated {
                    return Err(unsupported(
                        "Sample a static frame before exporting a vector.",
                    ));
                }
                animator(child, &mut animations, stroked)?;
            } else {
                self.draw(child, depth + 1)?;
            }
        }
        if group {
            self.vector.push_str("    </group>\n");
        }
        if !animations.is_empty() {
            writeln!(
                self.targets,
                r#"  <target android:name="{name}">
    <aapt:attr name="android:animation">
      <set android:ordering="together">
{animations}      </set>
    </aapt:attr>
  </target>"#
            )
            .unwrap();
        }
        Ok(())
    }
}

/// Input must be an internally rendered SVG, not raw user-supplied markup.
pub fn export(svg: &str, animated: bool) -> Result<String, Error> {
    let doc = Document::parse(svg)
        .map_err(|_| Error::invalid("INVALID_SVG", "Expected normalized SVG."))?;
    let root = doc.root_element();
    let [x, y, w, h] = svg::view_box(root.attribute("viewBox").unwrap_or(""))?;
    if !(1.0..=8_388_607.).contains(&w) || !(1.0..=8_388_607.).contains(&h) {
        return Err(unsupported(
            "Normalize the viewport to a practical Android dp size first.",
        ));
    }
    let mut writer = Writer {
        vector: String::new(),
        targets: String::new(),
        paths: 0,
        groups: 0,
        animated,
    };
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    if animated {
        writeln!(out,r#"<animated-vector xmlns:android="{ANDROID}" xmlns:aapt="http://schemas.android.com/aapt">
  <aapt:attr name="android:drawable">
    <vector"#).unwrap();
    } else {
        writeln!(out, r#"<vector xmlns:android="{ANDROID}""#).unwrap();
    }
    writeln!(
        out,
        r#"      android:width="{w}dp" android:height="{h}dp"
      android:viewportWidth="{w}" android:viewportHeight="{h}">"#
    )
    .unwrap();
    if x != 0. || y != 0. {
        writeln!(
            out,
            r#"  <group android:translateX="{}" android:translateY="{}">"#,
            0. - x,
            0. - y
        )
        .unwrap();
    }
    for child in root.children().filter(Node::is_element) {
        writer.draw(child, 1)?;
    }
    out.push_str(&writer.vector);
    if x != 0. || y != 0. {
        out.push_str("  </group>\n");
    }
    if animated {
        if writer.targets.is_empty() {
            return Err(unsupported(
                "This artwork has no animated attributes. Export a static vector.",
            ));
        }
        out.push_str("    </vector>\n  </aapt:attr>\n");
        out.push_str(&writer.targets);
        out.push_str("</animated-vector>\n");
    } else {
        out.push_str("</vector>\n");
    }
    Ok(out)
}
