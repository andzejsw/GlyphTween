use super::{Error, number, valid_number};
use svgtypes::{PathParser, PathSegment};

const MAX_COMMANDS: usize = 16_384;

#[derive(Debug)]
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
}

#[derive(Debug)]
pub(super) struct Geometry(Vec<Segment>);

impl Geometry {
    // Work on raw commands so that we can reject arcs before approximation
    // and retain coincident vertices and repeated closes used for alignment.
    pub(super) fn parse(data: &str, count: &mut usize) -> Result<Self, Error> {
        use PathSegment::*;

        let mut segments = Vec::new();
        let mut start = [0.0, 0.0];
        let mut current = start;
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
                        Some(Segment::Cubic([_, _, s, r, ..])) => [2.0 * cx - s, 2.0 * cy - r],
                        _ => current,
                    };
                    let [s, r] = point(abs, x2, y2);
                    let [x, y] = point(abs, x, y);
                    Segment::Cubic([u, v, s, r, x, y])
                }
                ClosePath { .. } => Segment::Close,
                EllipticalArc { .. } => {
                    return Err(Error::unsupported(
                        "UNSUPPORTED_ARC",
                        "Convert arcs (A/a) to matching cubic Bézier curves (C) in both icons.",
                    )
                    .at_command(index));
                }
            };
            let (_, coords) = segment.parts();
            if !coords.iter().copied().all(valid_number) {
                return Err(Error::invalid(
                    "INVALID_COORDINATE",
                    "Use finite absolute coordinates between -1e12 and 1e12.",
                )
                .at_command(index));
            }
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

    pub(super) fn sample(&self, other: &Self, t: f64) -> String {
        let mut out = String::new();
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
