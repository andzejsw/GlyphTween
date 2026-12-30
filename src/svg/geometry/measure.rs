//! Measurements use the cubic segments and implicit closing edge exposed by points.
use super::{Error, align::Contour, valid_number};
use crate::svg::Icon;
use kurbo::{
    Affine, ParamCurve, ParamCurveArclen, ParamCurveArea, ParamCurveExtrema, ParamCurveNearest,
    Point, Rect,
};
use serde_json::{Value, json};

fn winding(c: &Contour, bounds: Rect) -> &'static str {
    if !c.closed {
        return "open";
    }
    // Translate before integration to avoid subtracting areas proportional to
    // a large absolute coordinate for a small contour far from the origin.
    let shift = Affine::translate(Point::ORIGIN - c.curves[0].p0);
    let (mut area, mut magnitude) = (0., 0.);
    for curve in &c.curves {
        let term = (shift * *curve).signed_area();
        area += term;
        magnitude += term.abs();
    }
    // Include cancellation inside each cubic's area formula. Even the
    // individual terms of a retraced diagonal can round to nonzero values.
    let tolerance =
        (magnitude + bounds.width() * bounds.height()) * f64::EPSILON * (c.curves.len() + 8) as f64;
    // The SVG y axis points down.
    if area.abs() <= tolerance {
        "degenerate"
    } else if area > 0. {
        "clockwise"
    } else {
        "counterclockwise"
    }
}

impl Icon {
    // Apply the world transform to each segment before taking its extrema.
    // Rotating the local bounding rectangle can overestimate the true extent.
    pub(crate) fn layout_bounds(&self, transform: Affine) -> Result<(Rect, Rect), Error> {
        let [x, y, w, h] = self.viewport;
        let bounds = self
            .paths
            .iter()
            .filter_map(|path| {
                path.data
                    .as_bez_path()
                    .segments()
                    .map(|s| (transform * s).bounding_box())
                    .reduce(|a, b| a.union(b))
            })
            .reduce(|a, b| a.union(b))
            .ok_or_else(|| {
                Error::unsupported(
                    "EMPTY_SUBPATH",
                    "Provide at least one drawing segment to align.",
                )
            })?;
        Ok((Rect::new(x, y, x + w, y + h), bounds))
    }

    pub(crate) fn measure(
        &self,
        path: usize,
        subpath: usize,
        distance: Option<f64>,
        nearest: Option<[f64; 2]>,
        transform: Affine,
    ) -> Result<Value, Error> {
        let (mut c, _) = self.selected_contour(path, subpath)?;
        if transform != Affine::IDENTITY {
            for curve in &mut c.curves {
                *curve = transform * *curve;
                if [curve.p0, curve.p1, curve.p2, curve.p3]
                    .iter()
                    .any(|p| !valid_number(p.x) || !valid_number(p.y))
                {
                    return Err(Error::invalid(
                        "INVALID_COORDINATE",
                        "Reduce track transforms to keep measurements within ±1e12.",
                    )
                    .at_path(path));
                }
            }
        }
        let bounds = c.bounds();
        let curves = &c.curves;
        // A short segment and a very long one can share the same contour.
        // Scale each inverse arc length query to the selected segment.
        let accuracy = |i: usize| {
            let c = curves[i];
            let extent =
                c.p0.distance(c.p1)
                    .max(c.p0.distance(c.p2))
                    .max(c.p0.distance(c.p3));
            (extent * 1e-10).max(f64::MIN_POSITIVE)
        };
        let mut starts = Vec::with_capacity(curves.len());
        let mut length = 0.;
        for (i, curve) in curves.iter().enumerate() {
            starts.push(length);
            length += curve.arclen(accuracy(i));
        }
        let mut result = json!({
            "path":path,"subpath":subpath,"closed":c.closed,"segments":curves.len(),
            "bounds":[bounds.x0,bounds.y0,bounds.x1,bounds.y1],
            "length":length,"winding":winding(&c,bounds)
        });
        let location = |i: usize, at: f64, distance: f64| {
            let p = curves[i].eval(at);
            json!({"xy":[p.x,p.y],"segment":i+1,"at":at,"distance":distance})
        };
        if let Some(d) = distance {
            // Tolerate rounding of an exact endpoint such as the perimeter of a square.
            if !d.is_finite()
                || d < 0.
                || d > length * (1. + f64::EPSILON * (curves.len() + 2) as f64)
            {
                return Err(Error::invalid(
                    "INVALID_DISTANCE",
                    format!("Use a distance from 0 to {length} SVG units."),
                )
                .at_path(path));
            }
            let d = d.min(length);
            // At a shared anchor prefer the previous segment, including at a seam.
            let i = starts.partition_point(|&start| start < d).saturating_sub(1);
            let at = curves[i].inv_arclen(d - starts[i], accuracy(i));
            result["point"] = location(i, at, d);
        }
        if let Some([x, y]) = nearest {
            if !valid_number(x) || !valid_number(y) {
                return Err(Error::invalid(
                    "INVALID_COORDINATE",
                    "Use two coordinates between -1e12 and 1e12.",
                )
                .at_path(path));
            }
            let query = Point::new(x, y);
            let (i, hit) = curves
                .iter()
                .enumerate()
                .map(|(i, curve)| (i, curve.nearest(query, 1e-10)))
                .min_by(|a, b| a.1.distance_sq.total_cmp(&b.1.distance_sq))
                .expect("contours include a drawing segment");
            let d = starts[i] + curves[i].subsegment(0.0..hit.t).arclen(accuracy(i));
            let mut found = location(i, hit.t, d.min(length));
            found["gap"] = hit.distance_sq.sqrt().into();
            result["nearest"] = found;
        }
        Ok(result)
    }
}

#[test]
fn layout_takes_extrema_in_world_coordinates() {
    let art = Icon::normalize(
        "<svg viewBox='2 3 20 24'><path d='M1 1L4 4'/><path d='M2 2L5 5'/></svg>",
        None,
        true,
    )
    .unwrap();
    let (viewport, bounds) = art
        .layout_bounds(Affine::new([1., 0., -1., 1., 2., 3.]))
        .unwrap();
    assert_eq!(viewport, Rect::new(2., 3., 22., 27.));
    assert_eq!(bounds, Rect::new(2., 4., 2., 8.));
}
