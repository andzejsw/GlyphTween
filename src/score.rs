//! Deterministic quality scoring over the same samples as validation.

use crate::{
    Error, analysis,
    quality::{
        Raster, Source,
        key_samples::{Context, Plan, Sampling},
    },
    usage,
};
use resvg::tiny_skia::Pixmap;
use serde::Serialize;

const MAX_FINDINGS: usize = 32;

#[derive(Debug, Serialize)]
pub(crate) struct Finding {
    pub frame: u32,
    pub at: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<usize>,
    pub code: &'static str,
    pub count: usize,
    pub hint: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<Context>,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Report {
    pub version: u8,
    pub score: u32,
    pub valid: bool,
    pub frames: u32,
    pub self_intersections: usize,
    pub clipped_frames: u32,
    pub unexpected_empty_frames: u32,
    pub total_findings: usize,
    pub findings: Vec<Finding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sampling: Option<Sampling>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_error: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_at: Option<f64>,
}

impl Report {
    // Compare raw measures so a rounding tie cannot hide a regression.
    // Matching samples and reference times are required for comparison.
    pub fn better_than(&self, other: &Self) -> bool {
        self.frames == other.frames
            && self.reference_at == other.reference_at
            && self.score >= other.score
            && self.unexpected_empty_frames <= other.unexpected_empty_frames
            && self.clipped_frames <= other.clipped_frames
            && self.self_intersections <= other.self_intersections
            && self.reference_error <= other.reference_error
            && (self.unexpected_empty_frames < other.unexpected_empty_frames
                || self.clipped_frames < other.clipped_frames
                || self.self_intersections < other.self_intersections
                || self.reference_error < other.reference_error)
    }

    fn record(&mut self, finding: impl FnOnce() -> Finding) {
        self.total_findings += 1;
        if self.findings.len() < MAX_FINDINGS {
            self.findings.push(finding());
        }
    }

    fn finish(&mut self) {
        self.valid = self.total_findings == 0;
        // Per-frame penalties are averaged before rounding up, so even one
        // defect is visible. The reference measures one specified instant.
        let geometry = (100 * u64::from(self.unexpected_empty_frames)
            + 50 * u64::from(self.clipped_frames)
            + 30 * self.self_intersections as u64)
            .div_ceil(u64::from(self.frames));
        let reference = (40. * self.reference_error.unwrap_or_default()).ceil() as u64;
        self.score = 100u64.saturating_sub(geometry + reference) as u32;
    }
}

// Each premultiplied channel difference is at most the larger alpha.
// Normalizing by this coverage ignores shared transparent padding, even
// when the entire subject occupies just one pixel.
pub(crate) fn difference(a: &Pixmap, b: &Pixmap) -> f64 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let (mut error, mut coverage) = (0u64, 0u64);
    for (p, q) in a.pixels().iter().zip(b.pixels()) {
        coverage += u64::from(p.alpha().max(q.alpha()));
        error += u64::from(
            p.red()
                .abs_diff(q.red())
                .max(p.green().abs_diff(q.green()))
                .max(p.blue().abs_diff(q.blue()))
                .max(p.alpha().abs_diff(q.alpha())),
        );
    }
    error as f64 / coverage.max(1) as f64
}

pub(crate) fn inspect(
    source: &Source,
    plan: &Plan,
    size: u32,
    allow_empty_ends: bool,
    reference: Option<(&Pixmap, f64)>,
    mut warnings: Option<&mut Vec<String>>,
) -> Result<Report, Error> {
    let frames = plan.samples.len() as u32;
    if !(2..=512).contains(&frames) || !(16..=1024).contains(&size) {
        return Err(usage("Choose 2–120 frames and a size of 16–1024 pixels."));
    }
    if let Some((image, at)) = reference {
        if !(0.0..=1.0).contains(&at) {
            return Err(usage("Choose a reference time from 0 to 1."));
        }
        if image.width() != size || image.height() != size {
            return Err(Error::invalid(
                "REFERENCE_SIZE",
                format!("Use a {size} × {size} pixel reference image."),
            ));
        }
    }
    let mut report = Report {
        version: 1,
        frames,
        sampling: plan.sampling(),
        reference_at: reference.map(|(_, at)| at),
        ..Report::default()
    };
    let render = source.sampler()?;
    let mut raster = Raster::new(size)?;
    for (i, &(at, ref context)) in plan.samples.iter().enumerate() {
        let frame = i as u32 + 1;
        let at_ms = plan.duration_ms.map(|d| at * f64::from(d));
        let tree = raster.draw(&render(at)?)?;
        let pixels = raster.pixels();
        let stats = analysis::analyze_paths(&tree, pixels, &mut |issue| {
            if issue.clipped {
                report.record(|| Finding {
                    frame,
                    at,
                    at_ms,
                    context: context.clone(),
                    path: Some(issue.path),
                    code: "CLIPPED",
                    count: 1,
                    hint: "Move this path inside the viewBox or allow more room for its stroke.",
                });
            }
            if issue.intersections > 0 {
                report.record(|| Finding {
                    frame,
                    at,
                    at_ms,
                    context: context.clone(),
                    path: Some(issue.path),
                    code: "SELF_INTERSECTION",
                    count: issue.intersections,
                    hint: "Align contour start points and winding, or add an intermediate keyframe.",
                });
            }
        })?;
        report.clipped_frames += u32::from(stats.clipped);
        report.self_intersections += stats.intersections;
        let empty = stats.empty && !(allow_empty_ends && (frame == 1 || frame == frames));
        if empty {
            report.unexpected_empty_frames += 1;
            report.record(|| Finding {
                frame,
                at,
                at_ms,
                context: context.clone(),
                path: None,
                code: "UNEXPECTED_EMPTY",
                count: 1,
                hint: "Check opacity, visibility and path positions at this time.",
            });
        }
        if (stats.clipped || empty || stats.intersections != 0)
            && let Some(warnings) = &mut warnings
        {
            // Distinct short intervals can have the same four-decimal label.
            let time = match at_ms {
                Some(ms) => format!("{ms} ms"),
                None => format!("{at:.4}"),
            };
            warnings.push(format!(
                "Sample {frame} at {time}: {} crossings, clipped={}, empty={}",
                stats.intersections, stats.clipped, stats.empty
            ));
        }
        if let Some((image, time)) = reference
            && time == at
        {
            report.reference_error = Some(difference(pixels, image));
        }
    }
    if let Some((image, time)) = reference
        && report.reference_error.is_none()
    {
        raster.draw(&render(time)?)?;
        report.reference_error = Some(difference(raster.pixels(), image));
    }
    report.finish();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quality::raster;

    fn evaluate(
        source: &Source,
        frames: u32,
        size: u32,
        allow_empty_ends: bool,
        reference: Option<(&Pixmap, f64)>,
    ) -> Result<Report, Error> {
        inspect(
            source,
            &Plan::uniform(frames),
            size,
            allow_empty_ends,
            reference,
            None,
        )
    }

    fn source(body: &str) -> Source {
        Source::Svg(format!("<svg viewBox='0 0 24 24'>{body}</svg>"))
    }

    #[test]
    fn numbers_rendered_paths_and_groups_crossings_by_path() {
        let svg = source(
            "<path opacity='0' d='M-2 0H5V2Z'/>
             <path d='M1 1H5V2Z'/>
             <g><path d='M-2 2L22 22H2L22 2Z M2 2L22 22H2L22 2Z'/></g>",
        );
        let report = evaluate(&svg, 3, 48, false, None).unwrap();
        assert_eq!((report.valid, report.score), (false, 0));
        assert_eq!((report.clipped_frames, report.self_intersections), (3, 6));
        assert_eq!(report.total_findings, 6);
        assert_eq!(report.findings[2].code, "CLIPPED");
        let crossing = &report.findings[3];
        assert_eq!(
            (crossing.frame, crossing.at, crossing.path),
            (2, 0.5, Some(2))
        );
        assert_eq!((crossing.code, crossing.count), ("SELF_INTERSECTION", 2));
        assert!(!crossing.hint.is_empty());
    }

    #[test]
    fn detail_cap_does_not_change_totals_or_penalize_multiple_clips_per_frame() {
        let svg = source(&"<path d='M-1 1H5V5Z'/>".repeat(20));
        let report = evaluate(&svg, 2, 24, false, None).unwrap();
        assert_eq!((report.score, report.clipped_frames), (50, 2));
        assert_eq!(
            (report.total_findings, report.findings.len()),
            (40, MAX_FINDINGS)
        );
        assert_eq!(report.findings.last().unwrap().path, Some(12));
    }

    #[test]
    fn allow_empty_ends_keeps_interior_findings_and_rounds_penalty_up() {
        let svg = source("<path opacity='0' d='M1 1H5V2Z'/>");
        let report = evaluate(&svg, 3, 24, true, None).unwrap();
        assert_eq!((report.score, report.unexpected_empty_frames), (66, 1));
        let json = serde_json::to_value(report).unwrap();
        assert!(json.get("reference_error").is_none());
        assert!(json["findings"][0].get("path").is_none());
        assert_eq!(json["findings"][0]["frame"], 2);
        assert!(evaluate(&svg, 2, 24, true, None).unwrap().valid);
    }

    #[test]
    fn transparent_padding_does_not_dilute_a_tiny_subject() {
        let mut a = Pixmap::new(64, 64).unwrap();
        let mut b = a.clone();
        assert_eq!(difference(&a, &b), 0.);
        a.data_mut()[..4].copy_from_slice(&[128, 0, 0, 128]);
        assert_eq!(difference(&a, &b), 1.);
        b.data_mut()[..4].copy_from_slice(&[64, 0, 0, 64]);
        assert_eq!(difference(&a, &b), 0.5);
        b.data_mut()[..4].copy_from_slice(&[0, 0, 128, 128]);
        assert_eq!(difference(&a, &b), 1.);
    }

    #[test]
    fn exact_reference_time_can_be_between_samples() {
        let svg = source(
            "<path d='M1 1H5V5Z'>
             <animate attributeName='opacity' values='0;1' dur='500ms' fill='freeze'/>
             </path>",
        );
        let reference = raster(&svg.frame(0.25).unwrap(), 24).unwrap().1;
        let exact = evaluate(&svg, 2, 24, true, Some((&reference, 0.25))).unwrap();
        assert_eq!((exact.score, exact.reference_error), (100, Some(0.)));
        let missed = evaluate(&svg, 2, 24, true, Some((&reference, 0.))).unwrap();
        assert_eq!((missed.score, missed.reference_error), (60, Some(1.)));
        assert!(missed.valid);
    }

    #[test]
    fn retries_must_improve_without_trading_defects_for_fidelity() {
        let candidate = |clipped_frames, self_intersections, reference_error| {
            let mut r = Report {
                frames: 100,
                clipped_frames,
                self_intersections,
                reference_at: Some(0.5),
                reference_error: Some(reference_error),
                ..Report::default()
            };
            r.finish();
            r
        };
        let best = candidate(1, 1, 0.02);
        assert!(!best.better_than(&best));
        assert!(!candidate(0, 2, 0.).better_than(&best));
        assert!(!candidate(0, 0, 0.021).better_than(&best));
        let closer = candidate(1, 1, 0.01);
        assert_eq!(closer.score, best.score);
        assert!(closer.better_than(&best));
        assert!(!best.better_than(&closer));
    }
}
