//! Trim one continuous stroke using a dash pattern with one period per path.
//! SVG restarts dash patterns on each subpath. Curved lengths are numerical
//! estimates and renderers can differ slightly at the seam. For an empty
//! interval use butt caps, since a zero-length round or square dash can paint
//! a dot. Trimming affects the stroke only, never the path's fill.

use super::number;
use crate::Error;
use kurbo::{BezPath, ParamCurveArclen, PathEl};

/// Measure normalized path data in SVG user units, including any closing edge.
pub(super) fn length(d: &str) -> Result<f64, Error> {
    let len = measure(d)?;
    if len == 0. {
        return Err(Error::invalid(
            "INVALID_TRIM_LENGTH",
            "Provide a trimmed stroke with a finite, positive length.",
        ));
    }
    Ok(len)
}

// An interpolated path can collapse at a single instant even with valid keys.
pub(crate) fn measure(d: &str) -> Result<f64, Error> {
    let path = BezPath::from_svg(d)
        .map_err(|e| Error::invalid("INVALID_PATH", format!("Cannot measure trim path. {e}")))?;
    if path
        .elements()
        .iter()
        .filter(|e| matches!(e, PathEl::MoveTo(_)))
        .count()
        > 1
    {
        return Err(Error::unsupported(
            "TRIM_SUBPATHS",
            "Split the stroke into separate paths. Each trimmed path needs a single subpath.",
        ));
    }
    let total: f64 = path.segments().map(|s| s.arclen(1e-7)).sum();
    if !total.is_finite() {
        return Err(Error::invalid(
            "INVALID_TRIM_LENGTH",
            "Provide a trimmed stroke with a finite, positive length.",
        ));
    }
    Ok(total)
}

/// Return stroke-dasharray and stroke-dashoffset. The caller validates start
/// and end in [0, 1]. Keep the phase unwrapped so a full turn still animates.
pub(super) fn dash(length: f64, start: f64, end: f64, offset: f64) -> (String, String) {
    let origin = start * length;
    let span = end * length - origin;
    let visible = if end < start { length + span } else { span };
    let mut pattern = String::new();
    number(&mut pattern, visible);
    pattern.push(' ');
    number(&mut pattern, length - visible);
    let mut phase = String::new();
    // Positive SVG dash offsets advance into the pattern, moving it backward.
    number(&mut phase, -(origin + offset * length));
    (pattern, phase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes_closing_edges_and_curved_distance() {
        assert_eq!(length("M0 0 L3 0 L3 4 Z").unwrap(), 12.);
        // This cubic has speed 3 * (1 - 2t + 2t²), with integral 2.
        assert!((length("M0 0 C0 1 1 1 1 0").unwrap() - 2.).abs() < 1e-7);
    }

    #[test]
    fn rejects_disconnected_or_empty_strokes() {
        for d in ["M0 0 L1 0 M2 0 L3 0", "M0 0", "M1 1 L1 1", "M0 0 C"] {
            assert!(length(d).is_err(), "{d}");
        }
    }

    #[test]
    fn full_empty_wrapped_and_rotating_ranges_share_a_period() {
        for (start, end, offset, pattern, phase) in [
            (0., 1., 0., "100 0", "0"),
            (0., 0., 0., "0 100", "0"),
            (0.25, 0.25, 0., "0 100", "-25"),
            (0.8, 0.2, 0., "40 60", "-80"),
            (0.8, 0.2, 1., "40 60", "-180"),
            (0.25, 0.75, -1.5, "50 50", "125"),
        ] {
            let (array, shift) = dash(100., start, end, offset);
            assert_eq!(array, pattern);
            assert_eq!(shift, phase);
        }
    }
}
