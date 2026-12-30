//! Opt-in shape conversion. The strict input path in check and animate stays separate.
use super::{
    Error, Geometry, MAX_PATHS, Path, Style, document, header, number, property, shapes,
    valid_number, view_box, write_path,
};
use roxmltree::Node;
use svgtypes::Transform;

mod artwork;
mod instances;
mod styles;

#[derive(Clone)]
pub struct Icon {
    pub(super) viewport: [f64; 4],
    pub(super) paths: Vec<Path>,
}

impl Icon {
    // Keep imported geometry and pivot coordinates local. Adjust only root
    // transforms, so nested clips, stroke widths and translations scale once.
    pub(crate) fn fit_import(
        spec: &mut super::timeline::Spec,
        destination: &str,
    ) -> Result<(), Error> {
        let target = Self::normalize(destination, None, false)?.viewport;
        let source = Self::normalize(&spec.tracks[0].keyframes[0].svg, None, false)?.viewport;
        if source == target {
            return Ok(());
        }
        let scale = (target[2] / source[2]).min(target[3] / source[3]);
        let rebase = |svg: &mut String| -> Result<(), Error> {
            let mut icon = Self::normalize(svg, None, false)?;
            icon.viewport = target;
            *svg = icon.render();
            Ok(())
        };
        for track in &mut spec.tracks {
            if track.parent.is_none() && !track.channels.is_empty() {
                return Err(Error::invalid(
                    "INVALID_TIMELINE_EDIT",
                    "Fit static imports before adding channels.",
                ));
            }
            if let Some(clip) = &mut track.clip_svg {
                rebase(clip)?;
            }
            for key in &mut track.keyframes {
                rebase(&mut key.svg)?;
                if track.parent.is_some() {
                    continue;
                }
                let p = &mut key.pose;
                for i in 0..2 {
                    let offset =
                        target[i] + target[i + 2] / 2. - scale * (source[i] + source[i + 2] / 2.);
                    p.scale[i] *= scale;
                    p.translate[i] = scale * (p.translate[i] + p.pivot[i]) + offset - p.pivot[i];
                }
                p.validate()?;
            }
        }
        Ok(())
    }

    pub fn normalize(input: &str, target: Option<[f64; 4]>, cubic: bool) -> Result<Self, Error> {
        let doc = document(input)?;
        let root = doc.root_element();
        let source = Self::source(root)?;
        let viewport = target.unwrap_or(source);
        let mut builder = Builder {
            instances: instances::Instances::resolve(root, false)?,
            paths: Vec::new(),
            count: 0,
            cubic,
        };
        builder.visit(
            root,
            &Style::new(),
            fit(source, viewport),
            0,
            Purpose::Artwork,
        )?;
        if builder.paths.is_empty() {
            return Err(Error::invalid(
                "NO_PATHS",
                "Add at least one path or shape.",
            ));
        }
        Ok(Self {
            viewport,
            paths: builder.paths,
        })
    }

    fn source(root: Node<'_, '_>) -> Result<[f64; 4], Error> {
        if root.document().descendants().any(|n| n.is_pi()) {
            return Err(Error::unsupported(
                "UNSUPPORTED_CONTENT",
                "Remove XML processing instructions.",
            ));
        }
        let source = if let Some(value) = root.attribute("viewBox") {
            view_box(value)?
        } else {
            let dimension = |name| {
                root.attribute(name)
                    .map(|s| s.strip_suffix("px").unwrap_or(s))
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|&v| valid_number(v) && v > 0.0)
                    .ok_or_else(|| {
                        Error::invalid(
                            "INVALID_VIEWBOX",
                            "Supply a viewBox or positive pixel dimensions.",
                        )
                    })
            };
            [0., 0., dimension("width")?, dimension("height")?]
        };
        Ok(source)
    }

    pub fn render(&self) -> String {
        let mut svg = header(self.viewport);
        for path in &self.paths {
            write_path(&mut svg, &path.data.sample(&path.data, 0.0), &path.style);
            svg.push_str("/>\n");
        }
        svg.push_str("</svg>\n");
        svg
    }

    pub fn inspect(&self) -> serde_json::Value {
        let (commands, subpaths) = self
            .paths
            .iter()
            .map(|p| p.data.stats())
            .fold((0, 0), |(a, b), (c, d)| (a + c, b + d));
        serde_json::json!({"version":1,"ok":true,"viewBox":self.viewport,"paths":self.paths.len(),"commands":commands,"subpaths":subpaths})
    }
}

fn fit([x, y, w, h]: [f64; 4], [tx, ty, tw, th]: [f64; 4]) -> Transform {
    let k = (tw / w).min(th / h);
    Transform::new(
        k,
        0.,
        0.,
        k,
        tx + (tw - w * k) * 0.5 - k * x,
        ty + (th - h * k) * 0.5 - k * y,
    )
}

fn compose(p: Transform, s: Transform) -> Result<Transform, Error> {
    let t = Transform::new(
        p.a * s.a + p.c * s.b,
        p.b * s.a + p.d * s.b,
        p.a * s.c + p.c * s.d,
        p.b * s.c + p.d * s.d,
        p.a * s.e + p.c * s.f + p.e,
        p.b * s.e + p.d * s.f + p.f,
    );
    if ![t.a, t.b, t.c, t.d, t.e, t.f].into_iter().all(valid_number) || t.a * t.d == t.b * t.c {
        return Err(Error::invalid(
            "INVALID_TRANSFORM",
            "Use a finite, non-singular transform.",
        ));
    }
    Ok(t)
}

fn scale_stroke(style: &mut Style, t: Transform) -> Result<(), Error> {
    // Keep currentColor symbolic while traversing groups and instances.
    // A descendant can supply its own color even for inherited paint.
    if let Some(color) = style.remove("color") {
        for key in ["fill", "stroke"] {
            if style.get(key).is_some_and(|v| v == "currentColor") {
                property(style, "path", key, &color)?;
            }
        }
    }
    if style.get("stroke").is_none_or(|s| s == "none") {
        return Ok(());
    }
    let sx = t.a.hypot(t.b);
    let sy = t.c.hypot(t.d);
    if (sx - sy).abs() > 1e-9 * sx || (t.a * t.c + t.b * t.d).abs() > 1e-9 * sx * sy {
        return Err(Error::unsupported(
            "NONUNIFORM_STROKE",
            "Outline the stroke before applying non-uniform scaling or skew.",
        ));
    }
    let width = style
        .get("stroke-width")
        .map_or(1., |s| s.parse::<f64>().unwrap())
        * sx;
    if !valid_number(width) {
        return Err(Error::invalid(
            "INVALID_STROKE_WIDTH",
            "Reduce the stroke width or scale.",
        ));
    }
    if width == 1.0 {
        style.remove("stroke-width");
    } else {
        let mut value = String::new();
        number(&mut value, width);
        style.insert("stroke-width", value);
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    Artwork,
    Clip,
    Bounds,
}

struct Builder<'a, 'input> {
    instances: instances::Instances<'a, 'input>,
    paths: Vec<Path>,
    count: usize,
    cubic: bool,
}

impl<'a, 'input> Builder<'a, 'input> {
    fn visit(
        &mut self,
        node: Node<'a, 'input>,
        inherited: &Style,
        parent: Transform,
        depth: usize,
        purpose: Purpose,
    ) -> Result<(), Error> {
        let tag = node.tag_name().name();
        instances::check_depth(depth)?;
        let target = self.instances.target(node)?;
        if matches!(tag, "defs" | "title" | "desc" | "clipPath" | "style") {
            return Ok(());
        }
        let (mut style, transform) = presentation(node, inherited, &self.instances.styles)?;
        if purpose == Purpose::Clip && style.remove("clip-path").is_some_and(|s| s != "none") {
            return Err(artwork::nested());
        }
        let matrix = compose(parent, transform)?;
        if let Some(target) = target {
            // Inherit from the use site, never from the template's ancestors.
            self.visit(target, &style, matrix, depth + 1, purpose)?;
        } else if depth == 0 || tag == "g" {
            for child in node.children().filter(Node::is_element) {
                self.visit(child, &style, matrix, depth + 1, purpose)?;
            }
        } else {
            let index = self.paths.len() + 1;
            if index > MAX_PATHS {
                return Err(Error::unsupported(
                    "TOO_MANY_PATHS",
                    format!("Use at most {MAX_PATHS} paths."),
                ));
            }
            if purpose != Purpose::Artwork {
                // SVG clip geometry uses clip-rule and ignores paint.
                let rule = style.remove("clip-rule");
                style.clear();
                if let Some(rule) = rule {
                    style.insert("fill-rule", rule);
                }
            } else {
                scale_stroke(&mut style, matrix).map_err(|e| e.at_path(index))?;
            }
            let d = shapes::path_data(node).map_err(|e| e.at_path(index))?;
            let data = Geometry::parse_normalized(
                &d,
                &mut self.count,
                matrix,
                self.cubic || purpose == Purpose::Bounds,
            )
            .map_err(|e| e.at_path(index))?;
            self.paths.push(Path { style, data });
        }
        Ok(())
    }
}

fn presentation(
    node: Node<'_, '_>,
    inherited: &Style,
    styles: &styles::Cascade,
) -> Result<(Style, Transform), Error> {
    let tag = node.tag_name().name();
    if node.tag_name().namespace() != node.document().root_element().tag_name().namespace() {
        return Err(Error::unsupported(
            "UNSUPPORTED_ELEMENT",
            "Remove foreign namespaces.",
        ));
    }
    if !matches!(tag, "title" | "desc")
        && node
            .children()
            .any(|n| n.is_text() && !n.text().unwrap_or("").trim().is_empty())
    {
        return Err(Error::unsupported(
            "UNSUPPORTED_CONTENT",
            "Convert text to paths.",
        ));
    }
    let transform = node
        .attribute("transform")
        .unwrap_or("")
        .parse::<Transform>()
        .map_err(|_| Error::invalid("INVALID_TRANSFORM", "Check transform syntax."))?;
    let transform = if tag == "use" {
        let x = shapes::length(node, "x")?;
        let y = shapes::length(node, "y")?;
        compose(transform, Transform::new(1., 0., 0., 1., x, y))?
    } else {
        transform
    };
    let mut style = inherited.clone();
    for attr in node.attributes() {
        let name = attr.name();
        if tag == "use"
            && name == "href"
            && matches!(attr.namespace(), None | Some(instances::XLINK))
        {
            continue;
        }
        if attr.namespace().is_some() {
            return Err(Error::unsupported(
                "UNSUPPORTED_ATTRIBUTE",
                format!("Remove namespaced attribute {name}."),
            ));
        }
        if matches!(name, "id" | "class" | "transform" | "style")
            || (styles.layered && tag == "clipPath" && name == "clipPathUnits")
            || (tag == "use" && matches!(name, "x" | "y"))
            || (node == node.document().root_element()
                && matches!(name, "width" | "height" | "viewBox"))
            || shapes::is_geometry_attribute(tag, name)
        {
            continue;
        }
        styles::apply(
            &mut style,
            inherited,
            name,
            attr.value().trim(),
            styles.layered,
        )?;
    }
    styles.apply_winners(node, &mut style, inherited)?;
    // Test the winning opacity. An overridden presentation attribute does
    // not require a separate compositing layer.
    if !styles.layered
        && matches!(tag, "svg" | "g" | "use" | "defs")
        && style.contains_key("opacity")
    {
        return Err(Error::unsupported(
            "UNSUPPORTED_ATTRIBUTE",
            "Run glyphtween import to preserve opacity on a whole group or instance.",
        ));
    }
    Ok((style, transform))
}
