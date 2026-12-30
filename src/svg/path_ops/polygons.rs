//! A single precision grid per document. Charge subdivision and broad-phase
//! intersection work before passing any polygon to the overlay engine.
use super::{Error, MAX_COMMANDS, Path};
use crate::svg::{number, valid_number};
use i_overlay::{
    core::{fill_rule::FillRule, overlay::Overlay, overlay_rule::OverlayRule},
    i_float::int::point::IntPoint,
};
use kurbo::{
    Affine, BezPath, CubicBez, Line, ParamCurve, ParamCurveNearest, PathEl, Point, QuadBez, Stroke,
};

pub(super) type Contours = Vec<Vec<IntPoint>>;

pub(super) fn limit() -> Error {
    Error::unsupported(
        "PATH_OP_LIMIT",
        "Simplify the curves, reduce overlapping edges, or process fewer shapes together.",
    )
}

fn range() -> Error {
    Error::unsupported(
        "PATH_OP_RANGE",
        "Keep coordinates and stroke widths near the viewBox scale. Recenter or rescale the artwork.",
    )
}

fn charge(budget: &mut usize, amount: usize) -> Result<(), Error> {
    *budget = budget.checked_sub(amount).ok_or_else(limit)?;
    Ok(())
}

// Keep an extra bit free inside i_overlay's signed 30-bit coordinate range.
const EXTENT: f64 = 536_870_912.;

pub(super) struct Grid {
    origin: [f64; 2],
    scale: f64,
    tolerance: f64,
    vertices: usize,
    edges: usize,
    comparisons: usize,
    candidates: usize,
}

impl Grid {
    pub(super) fn new([x, y, w, h]: [f64; 4]) -> Result<Self, Error> {
        let span = w.max(h);
        if span < 1e-12 || x.abs().max(y.abs()) * f64::EPSILON > span * 1e-7 {
            return Err(range());
        }
        let scale = 10_f64.powi(7 - span.log10().floor() as i32);
        Ok(Self {
            origin: [x, y],
            scale,
            tolerance: span * scale / 16_384.,
            vertices: 2 * MAX_COMMANDS,
            edges: 16 * MAX_COMMANDS,
            comparisons: 4_194_304,
            candidates: 131_072,
        })
    }

    pub(super) fn width(&self, width: f64) -> Result<f64, Error> {
        let w = width * self.scale;
        if !(4.0..=EXTENT).contains(&w) {
            return Err(range());
        }
        Ok(w)
    }

    pub(super) fn path(&self, path: &Path) -> Result<BezPath, Error> {
        let mut bez = path.data.as_bez_path();
        let [x, y] = self.origin;
        // Translate before scaling to retain small differences at large origins.
        bez.apply_affine(Affine::translate((-x, -y)));
        bez.apply_affine(Affine::scale(self.scale));
        check_range(&bez)?;
        Ok(bez)
    }

    pub(super) fn stroke(&mut self, bez: &BezPath, pen: &Stroke) -> Result<Contours, Error> {
        // Bound the input to Kurbo's adaptive offset routine as well as its
        // output. Lines and close commands need no such recursive fitting.
        let curves = bez
            .iter()
            .filter(|e| matches!(e, PathEl::QuadTo(..) | PathEl::CurveTo(..)))
            .count();
        if curves > 512 {
            return Err(limit());
        }
        let tolerance = self.tolerance.min(pen.width / 64.);
        // Coincident controls are allowed, but a subnormal tangent can
        // underflow while the offset routine computes unit normals.
        // Quantize the centerline on the same grid as the final edges.
        let centerline = bez.iter().map(|el| match el {
            PathEl::MoveTo(p) => PathEl::MoveTo(p.round()),
            PathEl::LineTo(p) => PathEl::LineTo(p.round()),
            PathEl::QuadTo(a, p) => PathEl::QuadTo(a.round(), p.round()),
            PathEl::CurveTo(a, b, p) => PathEl::CurveTo(a.round(), b.round(), p.round()),
            PathEl::ClosePath => PathEl::ClosePath,
        });
        let outline = kurbo::stroke(centerline, pen, &Default::default(), tolerance);
        if outline.elements().len() > 2 * MAX_COMMANDS {
            return Err(limit());
        }
        check_range(&outline)?;
        self.polygons(&outline, FillRule::NonZero, tolerance)
    }

    pub(super) fn resolve(&mut self, bez: &BezPath, fill: FillRule) -> Result<Contours, Error> {
        self.polygons(bez, fill, self.tolerance)
    }

    fn polygons(
        &mut self,
        bez: &BezPath,
        fill: FillRule,
        tolerance: f64,
    ) -> Result<Contours, Error> {
        let mut paths = Vec::new();
        let mut points = Vec::new();
        let mut prev = Point::ORIGIN;
        for el in bez.iter() {
            match el {
                PathEl::MoveTo(p) => {
                    if points.len() >= 3 {
                        paths.push(std::mem::take(&mut points));
                    }
                    points.clear();
                    self.push(&mut points, p)?;
                }
                PathEl::LineTo(p) => self.push(&mut points, p)?,
                PathEl::QuadTo(a, p) => {
                    self.flatten(QuadBez::new(prev, a, p).raise(), tolerance, 0, &mut points)?
                }
                PathEl::CurveTo(a, b, p) => {
                    self.flatten(CubicBez::new(prev, a, b, p), tolerance, 0, &mut points)?
                }
                // The SVG parser inserts a move after a close, and both open
                // and closed subpaths are implicitly closed for filling.
                PathEl::ClosePath => continue,
            }
            prev = el.end_point().unwrap();
        }
        if points.len() >= 3 {
            paths.push(points);
        }
        self.combine(&paths, &[], OverlayRule::Subject, fill)
    }

    fn push(&mut self, points: &mut Vec<IntPoint>, p: Point) -> Result<(), Error> {
        charge(&mut self.vertices, 1)?;
        let pt = IntPoint::new(p.x.round() as i32, p.y.round() as i32);
        if points.last() != Some(&pt) {
            points.push(pt);
        }
        Ok(())
    }

    fn flatten(
        &mut self,
        curve: CubicBez,
        tolerance: f64,
        depth: u8,
        points: &mut Vec<IntPoint>,
    ) -> Result<(), Error> {
        // By the convex hull property, the whole curve is in the tolerance
        // band if both controls are close to the finite chord (including
        // collinear reversals and loops with coincident endpoints).
        let chord = Line::new(curve.p0, curve.p3);
        if [curve.p1, curve.p2]
            .iter()
            .all(|p| chord.nearest(*p, 0.).distance_sq <= tolerance.powi(2))
        {
            return self.push(points, curve.p3);
        }
        if depth >= 20 {
            return Err(limit());
        }
        let (left, right) = curve.subdivide();
        self.flatten(left, tolerance, depth + 1, points)?;
        self.flatten(right, tolerance, depth + 1, points)
    }

    pub(super) fn combine(
        &mut self,
        left: &[Vec<IntPoint>],
        right: &[Vec<IntPoint>],
        rule: OverlayRule,
        fill: FillRule,
    ) -> Result<Contours, Error> {
        // A small input can still cause quadratically many intersections.
        // Sweep bounding boxes first, including each closing edge. Charge
        // repeated clipping of intermediate results to the same budget.
        let mut boxes = Vec::new();
        for path in left.iter().chain(right) {
            charge(&mut self.edges, path.len())?;
            for (p, q) in path.iter().zip(path.iter().cycle().skip(1)) {
                boxes.push((p.x.min(q.x), p.x.max(q.x), p.y.min(q.y), p.y.max(q.y)));
            }
        }
        boxes.sort_unstable();
        for (i, &(_, x, ymin, ymax)) in boxes.iter().enumerate() {
            for &(xmin, _, lo, hi) in &boxes[i + 1..] {
                if xmin > x {
                    break;
                }
                charge(&mut self.comparisons, 1)?;
                if ymin <= hi && lo <= ymax {
                    charge(&mut self.candidates, 1)?;
                }
            }
        }
        let shapes = Overlay::from_subj_and_clip(left, right).overlay(rule, fill);
        let result: Contours = shapes.into_iter().flatten().collect();
        if result.iter().map(|c| c.len() + 1).sum::<usize>() > MAX_COMMANDS {
            return Err(limit());
        }
        Ok(result)
    }

    pub(super) fn data(&self, contours: &Contours) -> Result<String, Error> {
        let mut out = String::new();
        for path in contours {
            for (i, p) in path.iter().enumerate() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push(if i == 0 { 'M' } else { 'L' });
                let x = self.origin[0] + f64::from(p.x) / self.scale;
                let y = self.origin[1] + f64::from(p.y) / self.scale;
                if !valid_number(x) || !valid_number(y) {
                    return Err(range());
                }
                number(&mut out, x);
                out.push(' ');
                number(&mut out, y);
            }
            out.push_str(" Z");
        }
        Ok(out)
    }
}

fn check_range(bez: &BezPath) -> Result<(), Error> {
    let b = bez.control_box();
    if !bez.is_finite() || [b.x0, b.y0, b.x1, b.y1].iter().any(|v| v.abs() > EXTENT) {
        return Err(range());
    }
    Ok(())
}
