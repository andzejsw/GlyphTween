//! Preserve clip scope, layer names and group opacity when importing SVG.
use super::Purpose;
use super::{
    Builder, Error, Geometry, Icon, Node, Path, Style, Transform, compose, instances, presentation,
    scale_stroke, shapes,
};
use crate::svg::{
    SVG_NS,
    pose::Pose,
    timeline::{Keyframe, Spec, Track},
};

pub(super) fn nested() -> Error {
    Error::unsupported(
        "UNSUPPORTED_CLIP",
        "Move nested clipping out of the clipPath and onto a containing group.",
    )
}

pub(super) fn clip_id(reference: &str) -> Result<&str, Error> {
    reference
        .strip_prefix("url(")
        .and_then(|v| v.strip_suffix(')'))
        .map(str::trim)
        .map(|s| {
            s.strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(s)
        })
        .and_then(|s| s.strip_prefix('#'))
        .filter(|s| {
            !s.is_empty()
                && !s.contains(char::is_whitespace)
                && !s.contains(['"', '\'', '(', ')', '\\', '#', '%'])
        })
        .ok_or_else(|| {
            Error::unsupported(
                "UNSUPPORTED_REFERENCE",
                "Reference a clipPath with url(#id) in this SVG.",
            )
        })
}

impl Icon {
    pub(crate) fn import_svg(root: Node<'_, '_>) -> Result<Spec, Error> {
        if !matches!(root.tag_name().namespace(), None | Some(SVG_NS)) {
            return Err(Error::invalid("INVALID_SVG", "Use an SVG document root."));
        }
        let mut scene = Artwork {
            viewport: Self::source(root)?,
            builder: Builder {
                instances: instances::Instances::resolve(root, true)?,
                paths: Vec::new(),
                count: 0,
                cubic: false,
            },
            tracks: Vec::new(),
            next: 0,
            drawings: 0,
        };
        scene.visit(root, &Style::new(), Transform::default(), 0, None)?;
        if scene.drawings == 0 {
            return Err(Error::invalid(
                "NO_PATHS",
                "Add at least one path or shape.",
            ));
        }
        let spec = Spec {
            generated_fades: false,
            opacity: None,
            version: 2,
            duration_ms: 1000,
            delay_ms: 0,
            repeat: false,
            tracks: scene.tracks,
        };
        spec.compile()?;
        Ok(spec)
    }
}

struct Artwork<'a, 'input> {
    viewport: [f64; 4],
    builder: Builder<'a, 'input>,
    tracks: Vec<Track>,
    next: usize,
    drawings: usize,
}

impl<'a, 'input> Artwork<'a, 'input> {
    fn name(&mut self, node: Node<'a, 'input>) -> Result<String, Error> {
        if let Some(id) = node.attribute("id") {
            if id.len() > 256 || id.trim().is_empty() {
                return Err(Error::invalid(
                    "INVALID_ID",
                    "Use nonempty layer IDs of at most 256 bytes.",
                ));
            }
            if !self.tracks.iter().any(|t| t.id == id) {
                return Ok(id.to_owned());
            }
        }
        loop {
            self.next += 1;
            let name = format!("layer{}", self.next);
            if !self.builder.instances.contains(&name) {
                return Ok(name);
            }
        }
    }

    // Measure the geometry in the target's local coordinate system, before
    // its own transform and without its stroke, clipping or group opacity.
    fn bounds(&mut self, node: Node<'a, 'input>, depth: usize) -> Result<Transform, Error> {
        let mut b = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        if matches!(node.tag_name().name(), "svg" | "g" | "use") {
            if let Some(target) = self.builder.instances.target(node)? {
                self.builder.visit(
                    target,
                    &Style::new(),
                    Transform::default(),
                    depth + 1,
                    Purpose::Bounds,
                )?;
            } else {
                for child in node.children().filter(Node::is_element) {
                    self.builder.visit(
                        child,
                        &Style::new(),
                        Transform::default(),
                        depth + 1,
                        Purpose::Bounds,
                    )?;
                }
            }
            for path in self.builder.paths.drain(..) {
                let [x, y, r, d] = path.data.curve_bounds()?;
                b = [b[0].min(x), b[1].min(y), b[2].max(r), b[3].max(d)];
            }
        } else {
            let d = shapes::path_data(node)?;
            b = Geometry::parse_normalized(
                &d,
                &mut self.builder.count,
                Transform::default(),
                true,
            )?
            .curve_bounds()?;
        }
        let [x, y, r, d] = b;
        if x >= r || y >= d {
            return Err(Error::invalid(
                "INVALID_CLIP",
                "Use nonzero target bounds for objectBoundingBox clipping.",
            ));
        }
        Ok(Transform::new(r - x, 0., 0., d - y, x, y))
    }

    fn clip(
        &mut self,
        node: Node<'a, 'input>,
        reference: &str,
        matrix: Transform,
        depth: usize,
    ) -> Result<String, Error> {
        let id = clip_id(reference)?;
        let clip = self.builder.instances.clip(id)?;
        let matrix = match clip.attribute("clipPathUnits").unwrap_or("userSpaceOnUse") {
            "userSpaceOnUse" => matrix,
            "objectBoundingBox" => compose(matrix, self.bounds(node, depth)?)?,
            _ => {
                return Err(Error::invalid(
                    "INVALID_CLIP",
                    "Use userSpaceOnUse or objectBoundingBox clipping.",
                ));
            }
        };
        let styles = &self.builder.instances.styles;
        let (mut style, transform) = presentation(clip, &styles.clip_inherited(clip), styles)?;
        if style.remove("clip-path").is_some_and(|s| s != "none") {
            return Err(nested());
        }
        let local = compose(matrix, transform)?;
        for child in clip.children().filter(Node::is_element) {
            self.builder
                .visit(child, &style, local, depth + 1, Purpose::Clip)?;
        }
        if self.builder.paths.is_empty() {
            return Err(Error::invalid(
                "INVALID_CLIP",
                "Add a path or shape to the clipPath.",
            ));
        }
        Ok(Icon {
            viewport: self.viewport,
            paths: std::mem::take(&mut self.builder.paths),
        }
        .render())
    }

    fn visit(
        &mut self,
        node: Node<'a, 'input>,
        inherited: &Style,
        parent: Transform,
        depth: usize,
        mut owner: Option<usize>,
    ) -> Result<(), Error> {
        instances::check_depth(depth)?;
        let target = self.builder.instances.target(node)?;
        let tag = node.tag_name().name();
        if matches!(tag, "title" | "desc" | "defs" | "clipPath" | "style") {
            return Ok(());
        }
        let (mut style, transform) = presentation(node, inherited, &self.builder.instances.styles)?;
        let matrix = compose(parent, transform)?;
        // Both properties apply once to the whole subtree, unlike fill and stroke.
        let clip = style.remove("clip-path").filter(|s| s != "none");
        let group = target.is_some() || matches!(tag, "g" | "svg");
        let opacity = if group {
            style
                .remove("opacity")
                .and_then(|s| s.parse().ok())
                .unwrap_or(1.)
        } else {
            1.
        };
        if !group || clip.is_some() || opacity != 1. || node.has_attribute("id") {
            if self.tracks.len() >= 128 {
                return Err(Error::unsupported(
                    "IMPORT_LAYER_LIMIT",
                    "Simplify the SVG to at most 128 drawing and group tracks.",
                ));
            }
            let clip_svg = clip
                .map(|s| self.clip(node, &s, matrix, depth))
                .transpose()?;
            let path = if group {
                // A transform-only group uses a nonpainting path like the project importer.
                Path {
                    style: Style::from([("fill", "none".into())]),
                    data: Geometry::parse("M0 0", &mut self.builder.count)?,
                }
            } else {
                self.drawings += 1;
                style.remove("clip-rule");
                scale_stroke(&mut style, matrix).map_err(|e| e.at_path(self.drawings))?;
                let d = shapes::path_data(node).map_err(|e| e.at_path(self.drawings))?;
                let data = Geometry::parse_normalized(&d, &mut self.builder.count, matrix, false)
                    .map_err(|e| e.at_path(self.drawings))?;
                Path {
                    style: std::mem::take(&mut style),
                    data,
                }
            };
            let svg = Icon {
                viewport: self.viewport,
                paths: vec![path],
            }
            .render();
            let id = self.name(node)?;
            let parent = owner.map(|i| self.tracks[i].id.clone());
            owner = Some(self.tracks.len());
            self.tracks.push(Track {
                channels: Default::default(),
                hidden: false,
                id,
                parent,
                clip_svg,
                mask: false,
                start_ms: 0,
                duration_ms: None,
                reverse: false,
                keyframes: [0., 1.]
                    .map(|at| Keyframe {
                        at,
                        svg: svg.clone(),
                        pose: Pose {
                            opacity,
                            ..Pose::default()
                        },
                        easing: None,
                    })
                    .into(),
            });
        }
        if let Some(t) = target {
            self.visit(t, &style, matrix, depth + 1, owner)?;
        } else if group {
            for child in node.children().filter(Node::is_element) {
                self.visit(child, &style, matrix, depth + 1, owner)?;
            }
        }
        Ok(())
    }
}
