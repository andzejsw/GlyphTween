//! Diagnostics for one static frame, in the SVG canvas coordinate system.

use crate::Error;
use kurbo::{CubicBez, Line, ParamCurve, ParamCurveNearest, Point, QuadBez, Rect};
use resvg::{tiny_skia, usvg};

const TOLERANCE_PX: f64 = 0.25;
const MAX_EDGES: usize = 32_768;
const MAX_PAIRS: usize = 1_000_000;
const MAX_DEPTH: usize = 20;

#[derive(Debug, Default)]
pub struct FrameStats {
    pub clipped: bool,
    pub empty: bool,
    pub intersections: usize,
}

#[cfg(test)]
pub fn analyze(tree: &usvg::Tree, pixmap: &tiny_skia::Pixmap) -> Result<FrameStats, Error> {
    analyze_paths(tree, pixmap, &mut |_| {})
}

pub(crate) struct PathFinding {
    pub path: usize,
    pub clipped: bool,
    pub intersections: usize,
}

// Stream only paths with findings. Both reports can cap their detail lists
// without truncating the analysis.
pub(crate) fn analyze_paths(
    tree: &usvg::Tree,
    pixmap: &tiny_skia::Pixmap,
    on_finding: &mut dyn FnMut(PathFinding),
) -> Result<FrameStats, Error> {
    let size = tree.size();
    let (width, height) = (f64::from(size.width()), f64::from(size.height()));
    let scale = (f64::from(pixmap.width()) / width).min(f64::from(pixmap.height()) / height);
    let mut analysis = Analysis {
        stats: FrameStats {
            empty: empty(pixmap),
            ..FrameStats::default()
        },
        canvas: Rect::new(0., 0., width, height),
        pixmap,
        scale,
        path_index: 0,
        on_finding,
        edges: Vec::new(),
        edge_count: 0,
        pairs: 0,
    };
    analysis.group(tree.root(), 1., None)?;
    Ok(analysis.stats)
}

// Test four RGBA alpha bytes at a time, including unaligned and odd-sized images.
fn empty(pixmap: &tiny_skia::Pixmap) -> bool {
    let (blocks, tail) = pixmap.data().as_chunks::<16>();
    let mask = u128::from_le_bytes([0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
    blocks
        .iter()
        .all(|block| u128::from_le_bytes(*block) & mask == 0)
        && tail.as_chunks::<4>().0.iter().all(|p| p[3] == 0)
}

struct Analysis<'a> {
    stats: FrameStats,
    canvas: Rect,
    pixmap: &'a tiny_skia::Pixmap,
    scale: f64,
    path_index: usize,
    on_finding: &'a mut dyn FnMut(PathFinding),
    edges: Vec<Edge>,
    edge_count: usize,
    pairs: usize,
}

fn limit() -> Error {
    Error::unsupported(
        "ANALYSIS_LIMIT",
        format!(
            "Simplify the outlines or reduce the render size. Each frame allows {MAX_EDGES} flattened edges, {MAX_PAIRS} candidate pairs and {MAX_DEPTH} levels of curve subdivision."
        ),
    )
}

fn rect(r: usvg::Rect) -> Rect {
    Rect::new(
        r.left().into(),
        r.top().into(),
        r.right().into(),
        r.bottom().into(),
    )
}

// A diagonal line has a nonzero bounding box, but no fillable area.
fn collinear(points: &[tiny_skia::Point]) -> bool {
    let Some((origin, rest)) = points.split_first() else {
        return true;
    };
    let offset = |p: &tiny_skia::Point| {
        kurbo::Vec2::new(
            f64::from(p.x) - f64::from(origin.x),
            f64::from(p.y) - f64::from(origin.y),
        )
    };
    let Some(axis) = rest.iter().find(|&p| p != origin).map(offset) else {
        return true;
    };
    rest.iter().all(|p| axis.cross(offset(p)) == 0.)
}

impl Analysis<'_> {
    fn group(
        &mut self,
        group: &usvg::Group,
        opacity: f32,
        mut clip: Option<Rect>,
    ) -> Result<(), Error> {
        let opacity = opacity * group.opacity().get();
        if opacity == 0. {
            return Ok(());
        }
        // A deliberate clip can hide geometry that extends beyond the canvas.
        // Carry the intersection of its transformed bounds through nested groups.
        if let Some(mask) = group.clip_path() {
            let transform = group.abs_transform().pre_concat(mask.transform());
            let bounds = rect(
                mask.root()
                    .bounding_box()
                    .transform(transform)
                    .ok_or_else(limit)?,
            );
            clip = Some(clip.map_or(bounds, |parent| parent.intersect(bounds)));
        }
        for node in group.children() {
            match node {
                usvg::Node::Group(g) => self.group(g, opacity, clip)?,
                usvg::Node::Path(p) if p.is_visible() => self.path(p, opacity, clip)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn path(&mut self, path: &usvg::Path, opacity: f32, clip: Option<Rect>) -> Result<(), Error> {
        let visible = |alpha: usvg::Opacity| alpha.get() * opacity * 255. >= 0.5;
        let fill =
            path.fill().is_some_and(|f| visible(f.opacity())) && !collinear(path.data().points());
        let stroke = path.stroke().is_some_and(|s| visible(s.opacity()));
        if !fill && !stroke {
            return Ok(());
        }
        let mut bounds = rect(if stroke {
            path.abs_stroke_bounding_box()
        } else {
            path.abs_bounding_box()
        });
        if let Some(clip) = clip {
            bounds = bounds.intersect(clip);
        }
        if bounds.is_zero_area() {
            return Ok(());
        }
        // Number rendered paths in paint order, skipping invisible paint
        // and paths eliminated by an explicit clip.
        self.path_index += 1;
        let tolerance = TOLERANCE_PX / self.scale;
        let clipped = !self
            .canvas
            .inflate(tolerance, tolerance)
            .contains_rect(bounds);
        self.stats.clipped |= clipped;
        let before = self.stats.intersections;
        let visible = self.canvas.intersect(bounds);
        if !self.stats.empty && !visible.is_zero_area() {
            self.contours(path, fill, visible)?;
        }
        let intersections = self.stats.intersections - before;
        if clipped || intersections != 0 {
            (self.on_finding)(PathFinding {
                path: self.path_index,
                clipped,
                intersections,
            });
        }
        Ok(())
    }

    fn contours(&mut self, path: &usvg::Path, fill: bool, visible: Rect) -> Result<(), Error> {
        let map = |mut p: tiny_skia::Point| {
            path.abs_transform().map_point(&mut p);
            Point::new(p.x.into(), p.y.into())
        };
        let mut start = Point::ZERO;
        let mut current = start;
        use tiny_skia::PathSegment::*;
        for segment in path.data().segments() {
            current = match segment {
                MoveTo(p) => {
                    if fill {
                        self.edge(current, start, false)?;
                    }
                    self.finish_subpath(visible)?;
                    start = map(p);
                    start
                }
                LineTo(p) => self.edge(current, map(p), false)?,
                QuadTo(a, p) => {
                    let curve = QuadBez::new(current, map(a), map(p)).raise();
                    self.flatten(curve, 0, false)?;
                    curve.p3
                }
                CubicTo(a, b, p) => {
                    let curve = CubicBez::new(current, map(a), map(b), map(p));
                    self.flatten(curve, 0, false)?;
                    curve.p3
                }
                Close => self.edge(current, start, false)?,
            };
        }
        if fill {
            self.edge(current, start, false)?;
        }
        self.finish_subpath(visible)
    }

    fn edge(&mut self, a: Point, b: Point, subdivision: bool) -> Result<Point, Error> {
        if a != b {
            self.edge_count += 1;
            if self.edge_count > MAX_EDGES || !a.is_finite() || !b.is_finite() {
                return Err(limit());
            }
            let before = if subdivision {
                self.edges.last().map(|e| e.line.p0)
            } else {
                None
            };
            self.edges.push(Edge {
                line: Line::new(a, b),
                before,
            });
        }
        Ok(b)
    }

    // Test controls against the finite chord. Subdivide explicitly so both
    // work and allocation can stop even for a single enormous curve.
    fn flatten(&mut self, c: CubicBez, depth: usize, subdivision: bool) -> Result<(), Error> {
        let chord = Line::new(c.p0, c.p3);
        let tolerance_sq = (TOLERANCE_PX / self.scale).powi(2);
        if [c.p1, c.p2]
            .iter()
            .all(|&p| chord.nearest(p, 0.).distance_sq <= tolerance_sq)
        {
            self.edge(c.p0, c.p3, subdivision)?;
            return Ok(());
        }
        if depth == MAX_DEPTH {
            return Err(limit());
        }
        let (left, right) = c.subdivide();
        self.flatten(left, depth + 1, subdivision)?;
        self.flatten(right, depth + 1, true)
    }

    // Overlapping subpaths are common in icons. Compare only edges in the
    // same contour, stopping once their horizontal extents cannot overlap.
    fn finish_subpath(&mut self, visible: Rect) -> Result<(), Error> {
        self.edges
            .sort_unstable_by(|a, b| a.left().total_cmp(&b.left()));
        for (i, a) in self.edges.iter().enumerate() {
            let right = a.line.p0.x.max(a.line.p1.x);
            for b in &self.edges[i + 1..] {
                if b.left() > right {
                    break;
                }
                self.pairs += 1;
                if self.pairs > MAX_PAIRS {
                    return Err(limit());
                }
                if let Some(point) = a.crossing(b)
                    && visible.contains(point)
                    && self.painted_near(point)
                {
                    self.stats.intersections += 1;
                }
            }
        }
        self.edges.clear();
        Ok(())
    }

    // A crossing can fall in a dash gap or outside a nonrectangular clip.
    fn painted_near(&self, point: Point) -> bool {
        let p = (point - self.canvas.center()) * self.scale;
        let x = (p.x + f64::from(self.pixmap.width()) / 2.).floor() as i64;
        let y = (p.y + f64::from(self.pixmap.height()) / 2.).floor() as i64;
        let mut rows = (y - 1).max(0)..(y + 2).min(self.pixmap.height().into());
        let cols = (x - 1).max(0)..(x + 2).min(self.pixmap.width().into());
        rows.any(|row| {
            cols.clone().any(|col| {
                self.pixmap
                    .pixel(col as u32, row as u32)
                    .is_some_and(|px| px.alpha() > 0)
            })
        })
    }
}

struct Edge {
    line: Line,
    // The preceding point only at an artificial curve subdivision.
    before: Option<Point>,
}

impl Edge {
    fn left(&self) -> f64 {
        self.line.p0.x.min(self.line.p1.x)
    }

    fn crossing(&self, other: &Self) -> Option<Point> {
        let a = self.line.p1 - self.line.p0;
        let b = other.line.p1 - other.line.p0;
        let offset = other.line.p0 - self.line.p0;
        let denom = a.cross(b);
        if denom == 0. {
            return None;
        }
        let t = offset.cross(b) / denom;
        let u = offset.cross(a) / denom;
        (self.interior(t, other.line) && other.interior(u, self.line)).then(|| self.line.eval(t))
    }

    fn interior(&self, t: f64, other: Line) -> bool {
        const EPS: f64 = 1e-8;
        if t.abs() <= EPS
            && let Some(prev) = self.before
        {
            // Count a crossing at a subdivision exactly once, but skip a touch.
            let side = |p: Point| (other.p1 - other.p0).cross(p - self.line.p0);
            return side(prev) * side(self.line.p1) < 0.;
        }
        t > EPS && t < 1. - EPS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(body: &str) -> Result<FrameStats, Error> {
        let svg =
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{body}</svg>"#);
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
        let mut pixels = tiny_skia::Pixmap::new(96, 96).unwrap();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(4., 4.),
            &mut pixels.as_mut(),
        );
        analyze(&tree, &pixels)
    }

    #[test]
    fn emptiness_checks_every_alpha_including_partial_blocks() {
        let mut pixels = tiny_skia::Pixmap::new(17, 17).unwrap();
        for i in 0..17 * 17 {
            assert!(empty(&pixels));
            pixels.data_mut()[4 * i + 3] = 1;
            assert!(!empty(&pixels));
            pixels.data_mut()[4 * i + 3] = 0;
        }
    }

    #[test]
    fn empty_uses_alpha_and_clipping_uses_transformed_paint_bounds() {
        let outside = frame("<g transform='translate(30 0)'><path d='M1 1H5V6Z'/></g>").unwrap();
        assert!(outside.empty && outside.clipped);
        let stroke = frame("<path d='M1 1V23' stroke='black' stroke-width='3'/>").unwrap();
        assert!(!stroke.empty && stroke.clipped);
        let edge = frame("<path d='M1 1V23' stroke='white' stroke-width='2'/>").unwrap();
        assert!(!edge.empty && !edge.clipped);
        let cancelled = frame("<path d='M1 1H8V8Z M1 1V1L8 8V1Z'/>").unwrap();
        assert!(cancelled.empty);
    }

    #[test]
    fn ignores_invisible_paths_and_transparent_ancestors() {
        let stats = frame(
            "<path d='M1 1 H5 V5 Z'/>
             <path d='M-10 -10 L22 22'/>
             <g opacity='0'><path d='M-5 0 L23 23 H0 L23 0 Z'/></g>
             <path fill-opacity='0' stroke='black' stroke-opacity='0' d='M-5 0 L23 23 H0 L23 0 Z'/>
             <path visibility='hidden' d='M-5 0 L23 23 H0 L23 0 Z'/>",
        )
        .unwrap();
        assert!(!stats.empty && !stats.clipped);
        assert_eq!(stats.intersections, 0);
    }

    #[test]
    fn intentional_clips_hide_bounds_and_crossings() {
        let stats = frame(
            "<defs><clipPath id='left'><path d='M0 0 H4 V20 H0 Z'/></clipPath></defs>
             <g transform='translate(2 2)' clip-path='url(#left)'>
               <path d='M-10 -10 L30 30 H-10 L30 -10 Z'/>
             </g>",
        )
        .unwrap();
        assert!(!stats.empty && !stats.clipped);
        assert_eq!(stats.intersections, 0);
    }

    #[test]
    fn skips_crossings_with_no_paint_nearby() {
        let stats = frame(
            "<path fill='none' stroke='black' stroke-dasharray='3 100' d='M2 2 L22 22 H2 L22 2'/>",
        )
        .unwrap();
        assert!(!stats.empty && !stats.clipped);
        assert_eq!(stats.intersections, 0);
    }

    #[test]
    fn proper_crossings_include_implicit_fill_edges_and_curve_subdivisions() {
        for d in [
            "M2 2 L22 22 H2 L22 2 Z",
            "M2 2 H22 L2 22 H22",
            "M2 2 Q6 18 22 22 H2 L22 2",
            "M2 2 C6 8 16 18 22 22 H2 L22 2",
        ] {
            let stats = frame(&format!("<path d='{d}'/>")).unwrap();
            assert_eq!(stats.intersections, 1, "{d}");
        }
    }

    #[test]
    fn ignores_shared_vertices_seams_and_crossings_between_subpaths() {
        for d in [
            "M2 12 H22 M12 2 V22",
            "M2 2 H22 L12 12 L22 22 H2 L12 12 Z",
            "M6 4 L12 8 L12 16 L6 20 Z M12 8 L18 12 L18 12 L12 16 Z",
            "M2 2 H22 H2 V22 Z",
            "M2 2 H22 L2 22 H22",
        ] {
            let stats = frame(&format!("<path fill='none' stroke='black' d='{d}'/>")).unwrap();
            assert_eq!(stats.intersections, 0, "{d}");
        }
    }

    #[test]
    fn dense_contours_fail_explicitly_instead_of_truncating_the_report() {
        let d = "L20 20 L4 4 ".repeat(720);
        let error = frame(&format!("<path stroke='blue' fill='none' d='M4 4 {d}'/>")).unwrap_err();
        assert_eq!((error.exit, error.code), (3, "ANALYSIS_LIMIT"));
    }
}
