//! Android resources for the normalized SVG vocabulary emitted by Pair and Timeline.
//! AAPT2 extracts the nested drawable, animators and interpolators at build time.
use crate::{Error, svg};
use roxmltree::{Document, Node, NodeId};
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

// Android trims the entire path. Emit the fill separately, below the
// trimmed stroke, to preserve SVG's stroke-only trimming.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Whole,
    Fill,
    Stroke,
    Clip,
}

impl Part {
    fn includes(self, attr: &str) -> bool {
        match self {
            Self::Fill => !attr.starts_with("stroke") && !attr.starts_with("trim-"),
            Self::Stroke => !attr.starts_with("fill"),
            _ => true,
        }
    }
}

fn alpha(value: &str) -> Result<f64, Error> {
    value
        .parse()
        .map_err(|_| unsupported("Invalid paint opacity."))
}

fn opacity(node: Node<'_, '_>) -> Result<f64, Error> {
    alpha(node.attribute("opacity").unwrap_or("1"))
}

fn path(
    node: Node<'_, '_>,
    out: &mut String,
    part: Part,
    fade: Option<Node<'_, '_>>,
) -> Result<(), Error> {
    let get = |key| node.attribute(key);
    let fill = get("fill").unwrap_or("#000000");
    let stroke = get("stroke").unwrap_or("none");
    let opacity = opacity(node)? * fade.map_or(Ok(1.), opacity)?;
    if (opacity != 1. || fade.is_some()) && fill != "none" && stroke != "none" {
        return Err(unsupported(
            "A translucent path with both fill and stroke requires group compositing.",
        ));
    }
    let d = path_data(get("d").unwrap_or(""))?;
    write!(
        out,
        r#" android:pathData="{d}" android:fillColor="{}""#,
        color(if part == Part::Stroke { "none" } else { fill })?
    )
    .unwrap();
    if stroke != "none" && part != Part::Fill {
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
        let alpha = opacity * alpha(get(attr).unwrap_or("1"))?;
        if part.includes(attr) && alpha != 1. {
            write!(out, r#" android:{target}="{alpha}""#).unwrap();
        }
    }
    for attr in node.attributes().filter(|a| part.includes(a.name())) {
        let key = match attr.name() {
            "d" | "fill" | "stroke" | "stroke-width" | "opacity" | "stroke-opacity"
            | "fill-opacity" => continue,
            "stroke-linecap" => "strokeLineCap",
            "stroke-linejoin" => "strokeLineJoin",
            "stroke-miterlimit" => "strokeMiterLimit",
            "trim-start" => "trimPathStart",
            "trim-end" => "trimPathEnd",
            "trim-offset" => "trimPathOffset",
            "fill-rule" if attr.value() == "evenodd" => {
                out.push_str(r#" android:fillType="evenOdd""#);
                continue;
            }
            "fill-rule" if attr.value() == "nonzero" => continue,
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

// The private timeline export preserves these as scalar group properties.
const GROUP_PROPERTIES: [&str; 7] = [
    "translateX",
    "translateY",
    "scaleX",
    "scaleY",
    "pivotX",
    "pivotY",
    "rotation",
];

fn uniform_scale(group: Node<'_, '_>) -> bool {
    let axis = |property| {
        let curve = group
            .children()
            .find(|n| n.attribute("attributeName") == Some(property))
            .map(|n| ["values", "keyTimes", "keySplines"].map(|a| n.attribute(a)));
        (group.attribute(property), curve)
    };
    axis("scaleX") == axis("scaleY")
}

// Use the same Android property names for initial values and objectAnimators.
fn properties(
    kind: &str,
    text: &str,
    stroked: bool,
    opacity: f64,
) -> Result<Vec<(&'static str, String)>, Error> {
    let scalar = |name, value| Ok(vec![(name, value)]);
    if let Some(name) = GROUP_PROPERTIES.into_iter().find(|&name| name == kind) {
        return scalar(name, text.to_owned());
    }
    match kind {
        "d" => scalar("pathData", path_data(text)?),
        "fill" => scalar("fillColor", color(text)?),
        "stroke" => scalar("strokeColor", color(text)?),
        "opacity" => scalar("alpha", text.to_owned()),
        "fill-opacity" => scalar("fillAlpha", (opacity * alpha(text)?).to_string()),
        "stroke-opacity" => scalar("strokeAlpha", (opacity * alpha(text)?).to_string()),
        "stroke-width" => scalar("strokeWidth", text.to_owned()),
        "trim-start" => scalar("trimPathStart", text.to_owned()),
        "trim-end" => scalar("trimPathEnd", text.to_owned()),
        "trim-offset" => scalar("trimPathOffset", text.to_owned()),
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

fn animator(
    n: Node<'_, '_>,
    out: &mut String,
    kind: &str,
    stroked: bool,
    opacity: f64,
) -> Result<(), Error> {
    let invalid = || {
        unsupported(
            "Use positive Android durations and distinct keyframes after rounding to milliseconds.",
        )
    };
    let ms = |value: &str| {
        value
            .strip_suffix("ms")
            .and_then(|v| v.parse::<i32>().ok())
            .ok_or_else(invalid)
    };
    let duration = ms(n.attribute("dur").unwrap_or(""))?;
    let delay = ms(n.attribute("begin").unwrap_or("0ms"))?;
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
        .map(|s| properties(kind, s, stroked, opacity))
        .collect::<Result<Vec<_>, _>>()?;
    let positions = n
        .attribute("keyTimes")
        .unwrap_or("0;1")
        .split(';')
        .map(|s| {
            let at = s.parse::<f64>().map_err(|_| invalid())?;
            if !(0.0..=1.0).contains(&at) {
                return Err(invalid());
            }
            Ok(at * f64::from(duration))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    if delay < 0
        || positions.len() != frames.len()
        || positions.len() < 2
        || positions[0] != 0.
        || positions.last() != Some(&f64::from(duration))
        || positions.windows(2).any(|p| p[0] >= p[1])
        || duration < (positions.len() - 1) as i32
    {
        return Err(invalid());
    }
    // Reserve room from the end, then choose the nearest feasible millisecond.
    // Bounce has tiny connecting intervals. Preserve their order and splines
    // without dropping keys, drifting the endpoint or moving any key over 1 ms.
    let last = positions.len() - 1;
    let mut times = vec![0; positions.len()];
    times[last] = duration;
    for i in (1..last).rev() {
        times[i] = (times[i + 1] - 1).min((positions[i] + 1.).floor() as i32);
    }
    for i in 1..last {
        let earliest = (times[i - 1] + 1).max((positions[i] - 1.).ceil() as i32);
        if earliest > times[i] {
            return Err(invalid());
        }
        times[i] = (positions[i].round() as i32).clamp(earliest, times[i]);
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
                Some(s) if crate::timing::native::whitelisted(s) => {
                    writeln!(out, r#" android:interpolator="{s}"/>"#).unwrap();
                }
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

// Imported containers use a transparent move as their timeline geometry.
// Leave it out so round trips do not accumulate extra Android paths.
pub(crate) fn placeholder(node: Node<'_, '_>) -> bool {
    node.has_tag_name("path")
        && node.attributes().len() == 2
        && node.attribute("d") == Some("M0 0")
        && node.attribute("fill") == Some("none")
        && node.first_element_child().is_none()
}

struct Writer {
    vector: String,
    targets: String,
    paths: usize,
    groups: usize,
    animated: bool,
    fade: Option<NodeId>,
}

impl Writer {
    fn clip(&mut self, node: Node<'_, '_>, url: &str, depth: usize) -> Result<(), Error> {
        let invalid = || unsupported("Use a single nonzero-winding path per clip.");
        let id = url
            .strip_prefix("url(#")
            .and_then(|s| s.strip_suffix(')'))
            .ok_or_else(invalid)?;
        let clip = node
            .document()
            .root_element()
            .children()
            .filter(|n| n.has_tag_name("defs"))
            .filter_map(|n| n.first_element_child())
            .find(|n| n.has_tag_name("clipPath") && n.attribute("id") == Some(id))
            .ok_or_else(invalid)?;
        let path = clip.first_element_child().ok_or_else(invalid)?;
        // Sibling SVG clip shapes form a union, Android clips intersect.
        // Android's clip-path only accepts pathData and name (no fillType).
        if !path.has_tag_name("path")
            || path.next_sibling_element().is_some()
            || path.attribute("clip-rule").unwrap_or("nonzero") != "nonzero"
        {
            return Err(invalid());
        }
        let d = path_data(path.attribute("d").unwrap_or(""))?;
        writeln!(
            self.vector,
            r#"      <clip-path android:name="{id}" android:pathData="{d}"/>"#
        )
        .unwrap();
        self.children(path, id, depth, Part::Clip, false)
    }

    fn draw(&mut self, node: Node<'_, '_>, depth: usize) -> Result<(), Error> {
        if depth > 64 {
            return Err(unsupported("Flatten the group hierarchy to 64 levels."));
        }
        if node.has_tag_name("g") {
            // A single painted path can receive group opacity directly,
            // including through nested transforms. Overlapping paints cannot.
            if node.has_attribute("opacity") {
                if self.fade.is_some()
                    || node.attributes().len() != 1
                    || node
                        .descendants()
                        .filter(|n| n.has_tag_name("path") && !placeholder(*n))
                        .count()
                        != 1
                {
                    return Err(unsupported(
                        "Use group opacity on the entire vector or a single paint.",
                    ));
                }
                self.fade = Some(node.id());
                for child in node
                    .children()
                    .filter(|n| n.is_element() && !n.has_tag_name("animate"))
                {
                    self.draw(child, depth + 1)?;
                }
                self.fade = None;
                return Ok(());
            }
            self.groups += 1;
            let name = format!("group{}", self.groups);
            let stroked = node.descendants().any(|n| n.has_attribute("stroke"));
            if stroked && node.has_attribute("scaleX") && !uniform_scale(node) {
                return Err(unsupported(
                    "Outline strokes before applying nonuniform scale.",
                ));
            }
            write!(self.vector, r#"    <group android:name="{name}""#).unwrap();
            for attr in node.attributes() {
                if attr.name() == "clip-path" {
                    continue;
                }
                if GROUP_PROPERTIES.contains(&attr.name()) {
                    write!(
                        self.vector,
                        r#" android:{}="{}""#,
                        attr.name(),
                        attr.value()
                    )
                    .unwrap();
                    continue;
                }
                if attr.name() != "transform" {
                    return Err(unsupported("Unsupported Android group attribute."));
                }
                let (kind, values) = attr
                    .value()
                    .strip_suffix(')')
                    .and_then(|s| s.split_once('('))
                    .ok_or_else(|| {
                        unsupported("Use separate translate, rotate and scale groups.")
                    })?;
                for (prop, value) in properties(kind, values, stroked, 1.)? {
                    write!(self.vector, r#" android:{prop}="{value}""#).unwrap();
                }
            }
            self.vector.push_str(">\n");
            if let Some(url) = node.attribute("clip-path") {
                self.clip(node, url, depth)?;
            }
            self.children(node, &name, depth, Part::Whole, stroked)?;
            self.vector.push_str("    </group>\n");
        } else if node.has_tag_name("path") {
            if placeholder(node) {
                return Ok(());
            }
            let parts: &[_] =
                if node.has_attribute("trim-start") && node.attribute("fill") != Some("none") {
                    &[Part::Fill, Part::Stroke]
                } else {
                    &[Part::Whole]
                };
            for &part in parts {
                self.paths += 1;
                let name = format!("path{}", self.paths);
                write!(self.vector, r#"    <path android:name="{name}""#).unwrap();
                path(
                    node,
                    &mut self.vector,
                    part,
                    self.fade.and_then(|id| node.document().get_node(id)),
                )?;
                self.vector.push_str("/>\n");
                self.children(node, &name, depth, part, false)?;
            }
        } else {
            return Err(unsupported(
                "Remove non-path elements before Android export.",
            ));
        }
        Ok(())
    }

    fn children(
        &mut self,
        node: Node<'_, '_>,
        name: &str,
        depth: usize,
        part: Part,
        stroked: bool,
    ) -> Result<(), Error> {
        let mut animations = String::new();
        let mut factor = opacity(node)?;
        if node.has_tag_name("path")
            && part != Part::Clip
            && let Some(group) = self.fade.and_then(|id| node.document().get_node(id))
        {
            if let Some(anim) = group.children().find(|n| n.has_tag_name("animate")) {
                let key = if node.has_attribute("stroke") {
                    "stroke-opacity"
                } else {
                    "fill-opacity"
                };
                if !self.animated
                    || node
                        .children()
                        .any(|n| n.attribute("attributeName") == Some(key))
                {
                    return Err(unsupported(
                        "Animate either paint or layer opacity on this path.",
                    ));
                }
                let base = alpha(node.attribute(key).unwrap_or("1"))?;
                animator(anim, &mut animations, key, false, factor * base)?;
            }
            factor *= opacity(group)?;
        }
        for child in node.children().filter(Node::is_element) {
            if child.has_tag_name("animate") || child.has_tag_name("animateTransform") {
                if !self.animated {
                    return Err(unsupported(
                        "Sample a static frame before exporting a vector.",
                    ));
                }
                let key = child.attribute("attributeName").unwrap_or("");
                if part == Part::Clip && key != "d" {
                    return Err(unsupported(
                        "Only path geometry can animate on an Android clip.",
                    ));
                }
                if part.includes(key) {
                    animator(
                        child,
                        &mut animations,
                        child.attribute("type").unwrap_or(key),
                        stroked,
                        factor,
                    )?;
                }
            } else if !child.has_tag_name("defs") {
                self.draw(child, depth + 1)?;
            }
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
        fade: None,
    };
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    if animated {
        writeln!(out,r#"<animated-vector xmlns:android="{ANDROID}" xmlns:aapt="http://schemas.android.com/aapt">
  <aapt:attr name="android:drawable">
    <vector"#).unwrap();
    } else {
        writeln!(out, r#"<vector xmlns:android="{ANDROID}""#).unwrap();
    }
    // The timeline wraps layer opacity in its own group. When it contains
    // the whole drawing, Android can apply the alpha after compositing.
    let mut layers = root
        .children()
        .filter(|n| n.is_element() && !n.has_tag_name("defs") && !placeholder(*n));
    let drawing = if let Some(group) = layers.next()
        && layers.next().is_none()
        && group.has_tag_name("g")
        && group.attributes().len() == 1
        && let Some(alpha) = group.attribute("opacity")
    {
        writeln!(out, r#"      android:name="root" android:alpha="{alpha}""#).unwrap();
        group
    } else {
        root
    };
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
    writer.children(drawing, "root", 0, Part::Whole, false)?;
    out.push_str(&writer.vector);
    if writer.paths == 0 {
        return Err(unsupported(
            "Include at least one drawing path in the vector.",
        ));
    }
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
