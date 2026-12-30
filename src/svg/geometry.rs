use super::{Error, number, valid_number};
use svgtypes::{PathParser, PathSegment, Transform};
mod align;
mod anchors;
mod editor;
mod fit;
mod measure;
mod simplify;
pub(crate) use editor::{edit_ops, edit_rules, edit_schema, separate_layers};
mod split;
mod states;
pub(super) use align::assignment;

#[cfg(test)]
mod tests;

pub(super) const MAX_COMMANDS: usize = 16_384;

#[derive(Clone, Debug)]
enum Segment {
    Move([f64; 2]),
    Line([f64; 2]),
    Quad([f64; 4]),
    Cubic([f64; 6]),
    Close,
}

impl Segment {
    fn parts(&self) -> (char, &[f64]) {
        match self {
            Self::Move(p) => ('M', p),
            Self::Line(p) => ('L', p),
            Self::Quad(p) => ('Q', p),
            Self::Cubic(p) => ('C', p),
            Self::Close => ('Z', &[]),
        }
    }

    fn validate(&self, index: usize) -> Result<(), Error> {
        if self.parts().1.iter().copied().all(valid_number) {
            Ok(())
        } else {
            Err(Error::invalid(
                "INVALID_COORDINATE",
                "Use finite absolute coordinates between -1e12 and 1e12.",
            )
            .at_command(index))
        }
    }

    fn elevate(&mut self, [cx, cy]: [f64; 2]) {
        let controls = match *self {
            Self::Line([x, y]) => {
                let (dx, dy) = ((x - cx) / 3.0, (y - cy) / 3.0);
                [cx + dx, cy + dy, x - dx, y - dy, x, y]
            }
            Self::Quad([u, v, x, y]) => [
                (cx + 2.0 * u) / 3.0,
                (cy + 2.0 * v) / 3.0,
                (x + 2.0 * u) / 3.0,
                (y + 2.0 * v) / 3.0,
                x,
                y,
            ],
            _ => return,
        };
        *self = Self::Cubic(controls);
    }

    fn transform(&mut self, t: Transform) {
        let coords: &mut [f64] = match self {
            Self::Move(p) | Self::Line(p) => p,
            Self::Quad(p) => p,
            Self::Cubic(p) => p,
            Self::Close => return,
        };
        for pair in coords.as_chunks_mut::<2>().0 {
            let [x, y] = *pair;
            *pair = [t.a * x + t.c * y + t.e, t.b * x + t.d * y + t.f];
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Geometry(Vec<Segment>);

impl Geometry {
    pub(super) fn as_bez_path(&self) -> kurbo::BezPath {
        let mut path = kurbo::BezPath::new();
        for segment in &self.0 {
            match *segment {
                Segment::Move([x, y]) => path.move_to((x, y)),
                Segment::Line([x, y]) => path.line_to((x, y)),
                Segment::Quad([u, v, x, y]) => path.quad_to((u, v), (x, y)),
                Segment::Cubic([a, b, c, d, x, y]) => path.curve_to((a, b), (c, d), (x, y)),
                Segment::Close
                    if !matches!(path.elements().last(), Some(kurbo::PathEl::ClosePath)) =>
                {
                    path.close_path()
                }
                Segment::Close => {}
            }
        }
        path
    }

    pub(super) fn append(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    // The control hull is a cheap, deterministic estimate of position and size.
    pub(super) fn bounds(&self) -> [f64; 4] {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for segment in &self.0 {
            for &[x, y] in segment.parts().1.as_chunks::<2>().0 {
                min[0] = min[0].min(x);
                min[1] = min[1].min(y);
                max[0] = max[0].max(x);
                max[1] = max[1].max(y);
            }
        }
        [min[0], min[1], max[0], max[1]]
    }
}

fn append_arc(
    segments: &mut Vec<Segment>,
    mut arc: kurbo::SvgArc,
    previous_count: usize,
) -> Result<(), Error> {
    let index = segments.len() + 1;
    let end = [arc.to.x, arc.to.y];
    let invalid = || {
        Error::invalid(
            "INVALID_ARC",
            "Use finite arc radii and endpoints with magnitudes up to 1e12.",
        )
        .at_command(index)
    };
    if ![arc.radii.x, arc.radii.y, end[0], end[1]]
        .into_iter()
        .all(valid_number)
    {
        return Err(invalid());
    }
    let radius = arc.radii.x.min(arc.radii.y);
    if radius == 0.0 || arc.from == arc.to {
        segments.push(Segment::Line(end));
        return Ok(());
    }

    // kurbo treats very small radii as lines. Enlarge the coordinate
    // system for those arcs, without letting intermediate squares underflow.
    let scale = if radius <= 1e-5 { 1.0 / radius } else { 1.0 };
    if scale > 1e16 || (arc.to - arc.from).hypot() < 1e-100 {
        return Err(invalid());
    }
    arc.from = (arc.from.x * scale, arc.from.y * scale).into();
    arc.to = (arc.to.x * scale, arc.to.y * scale).into();
    arc.radii *= scale;
    let curve = kurbo::Arc::from_svg_arc(&arc).ok_or_else(invalid)?;
    // Scale tolerance with radius to produce the same number of segments
    // for equivalent shapes at different sizes, up to four per revolution.
    let tolerance = curve.radii.x.max(curve.radii.y) / 1000.0;
    curve.to_cubic_beziers(tolerance, |a, b, p| {
        segments.push(Segment::Cubic([
            a.x / scale,
            a.y / scale,
            b.x / scale,
            b.y / scale,
            p.x / scale,
            p.y / scale,
        ]));
    });
    if previous_count + segments.len() > MAX_COMMANDS {
        return Err(Error::unsupported(
            "TOO_MANY_COMMANDS",
            format!("Simplify the SVG to at most {MAX_COMMANDS} normalized commands."),
        )
        .at_command(index));
    }
    let added = &mut segments[index - 1..];
    // Preserve the exact endpoint for the join to the next segment.
    let Some(Segment::Cubic([_, _, _, _, x, y])) = added.last_mut() else {
        return Err(invalid());
    };
    [*x, *y] = end;
    for (offset, segment) in added.iter().enumerate() {
        segment.validate(index + offset)?;
    }
    Ok(())
}

impl Geometry {
    pub(super) fn parse(data: &str, count: &mut usize) -> Result<Self, Error> {
        Self::parse_impl(data, count, false)
    }

    pub(super) fn parse_normalized(
        data: &str,
        count: &mut usize,
        transform: Transform,
        cubic: bool,
    ) -> Result<Self, Error> {
        // Resolve shorthand in the original coordinate system and curve
        // degree. In particular, a T must still reflect an earlier Q.
        let mut total = *count;
        let mut geometry = Self::parse_impl(data, &mut total, true)?;
        let mut current = [0.0, 0.0];
        for (i, segment) in geometry.0.iter_mut().enumerate() {
            if cubic {
                segment.elevate(current);
            }
            if let [.., x, y] = segment.parts().1 {
                current = [*x, *y];
            }
            // After a close, parse_impl emits an explicit move before
            // the next drawing command, so it resets the current point.
            segment.transform(transform);
            segment.validate(i + 1)?;
        }
        *count = total;
        Ok(geometry)
    }

    // Work on raw commands to preserve coincident vertices and repeated Z.
    fn parse_impl(data: &str, count: &mut usize, allow_arcs: bool) -> Result<Self, Error> {
        use PathSegment::*;

        let mut segments = Vec::new();
        let mut start = [0.0, 0.0];
        let mut current = start;
        let mut after_arc = false;
        for parsed in PathParser::from(data) {
            let raw = parsed.map_err(|e| {
                Error::invalid("INVALID_PATH", format!("Check the path data. {e}"))
                    .at_command(segments.len() + 1)
            })?;
            // A drawing command after Z implicitly starts a new subpath.
            if matches!(segments.last(), Some(Segment::Close))
                && !matches!(raw, MoveTo { .. } | ClosePath { .. })
            {
                segments.push(Segment::Move(start));
            }
            let index = segments.len() + 1;
            if *count + index > MAX_COMMANDS {
                return Err(Error::unsupported(
                    "TOO_MANY_COMMANDS",
                    format!("Simplify the SVG to at most {MAX_COMMANDS} normalized commands."),
                )
                .at_command(index));
            }
            let [cx, cy] = current;
            let point = |abs, x, y| if abs { [x, y] } else { [cx + x, cy + y] };
            let segment = match raw {
                MoveTo { abs, x, y } => {
                    start = point(abs, x, y);
                    Segment::Move(start)
                }
                LineTo { abs, x, y } => Segment::Line(point(abs, x, y)),
                HorizontalLineTo { abs, x } => Segment::Line([if abs { x } else { cx + x }, cy]),
                VerticalLineTo { abs, y } => Segment::Line([cx, if abs { y } else { cy + y }]),
                Quadratic { abs, x1, y1, x, y } => {
                    let [u, v] = point(abs, x1, y1);
                    let [x, y] = point(abs, x, y);
                    Segment::Quad([u, v, x, y])
                }
                SmoothQuadratic { abs, x, y } => {
                    let [u, v] = match segments.last() {
                        Some(Segment::Quad([u, v, ..])) => [2.0 * cx - u, 2.0 * cy - v],
                        _ => current,
                    };
                    let [x, y] = point(abs, x, y);
                    Segment::Quad([u, v, x, y])
                }
                CurveTo {
                    abs,
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => {
                    let [u, v] = point(abs, x1, y1);
                    let [s, r] = point(abs, x2, y2);
                    let [x, y] = point(abs, x, y);
                    Segment::Cubic([u, v, s, r, x, y])
                }
                SmoothCurveTo { abs, x2, y2, x, y } => {
                    let [u, v] = match segments.last() {
                        Some(Segment::Cubic([_, _, s, r, ..])) if !after_arc => {
                            [2.0 * cx - s, 2.0 * cy - r]
                        }
                        _ => current,
                    };
                    let [s, r] = point(abs, x2, y2);
                    let [x, y] = point(abs, x, y);
                    Segment::Cubic([u, v, s, r, x, y])
                }
                ClosePath { .. } => Segment::Close,
                EllipticalArc {
                    abs,
                    rx,
                    ry,
                    x_axis_rotation,
                    large_arc,
                    sweep,
                    x,
                    y,
                } if allow_arcs => {
                    let [x, y] = point(abs, x, y);
                    let arc = kurbo::SvgArc {
                        from: (cx, cy).into(),
                        to: (x, y).into(),
                        radii: (rx.abs(), ry.abs()).into(),
                        x_rotation: (x_axis_rotation % 360.0).to_radians(),
                        large_arc,
                        sweep,
                    };
                    append_arc(&mut segments, arc, *count)?;
                    current = [x, y];
                    // A following S reflects a C or S in the input, never
                    // the cubic produced here to approximate the arc.
                    after_arc = true;
                    continue;
                }
                EllipticalArc { .. } => {
                    return Err(Error::unsupported(
                        "UNSUPPORTED_ARC",
                        "Convert arcs (A/a) to matching cubic Bézier curves (C) in both icons.",
                    )
                    .at_command(index));
                }
            };
            after_arc = false;
            segment.validate(index)?;
            let (_, coords) = segment.parts();
            current = match coords {
                [.., x, y] => [*x, *y],
                _ => start,
            };
            segments.push(segment);
        }
        if segments.is_empty() {
            return Err(Error::invalid(
                "INVALID_PATH",
                "Provide complete path data starting with M or m.",
            )
            .at_command(1));
        }
        // PathParser consumes a comma after the last parameter too. SVG
        // permits a comma between numbers, never before a command or EOF.
        if data.split(',').skip(1).any(|s| {
            let next = s.trim_start().as_bytes().first();
            !matches!(next, Some(b'0'..=b'9' | b'-' | b'+' | b'.'))
        }) {
            return Err(Error::invalid(
                "INVALID_PATH",
                "Use commas only between numbers. Remove commas before commands and at the end of the path.",
            ));
        }
        *count += segments.len();
        Ok(Self(segments))
    }

    fn subpaths(&self) -> usize {
        self.0
            .iter()
            .filter(|s| matches!(s, Segment::Move(_)))
            .count()
    }

    pub(super) fn stats(&self) -> (usize, usize) {
        (self.0.len(), self.subpaths())
    }

    // Number of open and closed subpaths. Repeated Z commands still close
    // only one contour, consistent with the alignment parser.
    pub(super) fn topology(&self) -> (usize, usize) {
        let closed = self
            .0
            .windows(2)
            .filter(|pair| !matches!(pair[0], Segment::Close) && matches!(pair[1], Segment::Close))
            .count();
        (self.subpaths() - closed, closed)
    }

    pub(super) fn validate_coordinates(&self) -> Result<(), Error> {
        for (i, segment) in self.0.iter().enumerate() {
            segment.validate(i + 1)?;
        }
        Ok(())
    }

    pub(super) fn check(&self, other: &Self) -> Result<(), Error> {
        let (a, b) = (self.subpaths(), other.subpaths());
        if a != b {
            return Err(Error::unsupported("SUBPATH_COUNT_MISMATCH",
                format!("Found {a} versus {b} subpaths. Split or combine outlines to match the number and order of M commands."))
                .counts(a, b));
        }
        for (i, (from, to)) in self.0.iter().zip(&other.0).enumerate() {
            let (a, b) = (from.parts().0, to.parts().0);
            if a != b {
                return Err(Error::unsupported(
                    "COMMAND_MISMATCH",
                    format!("Found {a} versus {b}. Use the same command type in both paths."),
                )
                .at_command(i + 1));
            }
        }
        let (a, b) = (self.0.len(), other.0.len());
        if a != b {
            return Err(Error::unsupported("COMMAND_MISMATCH",
                format!("Found {a} versus {b} commands. Add or remove points to match the command sequences."))
                .at_command(a.min(b) + 1).counts(a, b));
        }
        Ok(())
    }

    pub(super) fn check_fraction(&self, other: &Self, t: f64) -> Result<(), Error> {
        for (i, (a, b)) in self.0.iter().zip(&other.0).enumerate() {
            if a.parts()
                .1
                .iter()
                .zip(b.parts().1)
                .any(|(&x, &y)| !valid_number(x + (y - x) * t))
            {
                return Err(Error::invalid(
                    "INVALID_COORDINATE",
                    "Reduce easing overshoot to keep coordinates within ±1e12.",
                )
                .at_command(i + 1));
            }
        }
        Ok(())
    }

    pub(super) fn sample(&self, other: &Self, t: f64) -> String {
        // Most commands include several coordinates. Avoid growing the string
        // from zero for every sampled path while keeping the initial buffer small.
        let mut out = String::with_capacity((self.0.len() * 12).min(4096));
        for (from, to) in self.0.iter().zip(&other.0) {
            if !out.is_empty() {
                out.push(' ');
            }
            let (op, coords) = from.parts();
            out.push(op);
            for (i, (&a, &b)) in coords.iter().zip(to.parts().1).enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                // Return the endpoint directly to avoid cancellation at t = 1.
                number(&mut out, if t == 1.0 { b } else { a + (b - a) * t });
            }
        }
        out
    }
}
