//! Additional validation probes use source keys so diagnostics keep authored
//! indices even when playback runs backwards or the renderer splits an easing.
use crate::{Error, project, svg::timeline::Spec, timing};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Context {
    #[serde(skip_serializing_if = "Option::is_none")]
    track_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    track: Option<String>,
    property: String,
    key: usize,
    kind: &'static str,
}

#[derive(Debug, Serialize)]
pub(crate) struct Sampling {
    base_frames: u32,
    added_frames: u32,
    skipped_neighbors: usize,
}

pub(crate) struct Plan {
    pub samples: Vec<(f64, Option<Context>)>,
    pub duration_ms: Option<u32>,
    base_frames: u32,
    pub(super) skipped_neighbors: usize,
}

pub(super) fn native_only() -> Error {
    Error::invalid(
        "INVALID_REQUEST",
        "Key-aware sampling requires a version 2 project. Migrate version 1 first.",
    )
}

pub(crate) fn spec(project: Option<&serde_json::Value>) -> Result<Spec, Error> {
    let data = project
        .filter(|p| p["version"] == 2)
        .ok_or_else(native_only)?;
    serde_json::from_str(&project::encode(data)?).map_err(|_| native_only())
}

impl Plan {
    pub fn uniform(frames: u32) -> Self {
        Self {
            samples: (0..frames)
                .map(|i| (f64::from(i) / f64::from(frames - 1), None))
                .collect(),
            base_frames: frames,
            duration_ms: None,
            skipped_neighbors: 0,
        }
    }

    pub fn sampling(&self) -> Option<Sampling> {
        self.duration_ms.map(|_| Sampling {
            base_frames: self.base_frames,
            added_frames: self.samples.len() as u32 - self.base_frames,
            skipped_neighbors: self.skipped_neighbors,
        })
    }

    pub fn keys(frames: u32, size: u32, spec: &Spec) -> Result<Self, Error> {
        // All times are finite and nonnegative. Their bits sort in timeline
        // order and preserve distinct adjacent keys without an epsilon.
        let limit = (128 * 1024 * 1024 / size.pow(2)).min(512) as usize;
        let overflow = || {
            Error::unsupported(
                "ANALYSIS_LIMIT",
                format!(
                    "Key-aware analysis allows {limit} frames at {size}px. Reduce size, uniform frames or distinct key times."
                ),
            )
        };
        let mut points = BTreeMap::new();
        let mut midpoints = BTreeMap::new();
        let mut clock = |owner: Option<(usize, &crate::svg::timeline::Track)>,
                         property: &str,
                         keys: &[(f64, Option<&str>)]|
         -> Result<(), Error> {
            let (start, span, reverse) = owner.map_or((0, spec.duration_ms, false), |(_, t)| {
                (
                    t.start_ms,
                    t.duration_ms.unwrap_or(spec.duration_ms - t.start_ms),
                    t.reverse,
                )
            });
            let time = |at: f64| {
                let t = if reverse { 1. - at } else { at };
                (f64::from(start) + t * f64::from(span)) / f64::from(spec.duration_ms)
            };
            for (j, &(at, easing)) in keys.iter().enumerate() {
                let context = |kind| Context {
                    track_index: owner.map(|(i, _)| i + 1),
                    // Keep findings compact even if a project uses very long IDs.
                    track: owner
                        .and_then(|(_, track)| (track.id.len() <= 256).then(|| track.id.clone())),
                    property: property.into(),
                    key: j + 1,
                    kind,
                };
                let t = time(at);
                let slot = points.entry(t.to_bits()).or_insert_with(|| context("key"));
                if slot.kind != "key" {
                    *slot = context("key");
                }
                if let Some((end, _)) = keys.get(j + 1) {
                    let u = time(*end);
                    let inside = |fraction| t.min(u) + fraction * (u - t).abs();
                    // Keep this clock's midpoint even when another clock
                    // (such as an opacity key) subdivides the same interval.
                    midpoints
                        .entry(inside(0.5).to_bits())
                        .or_insert_with(|| context("midpoint"));
                    if let Some(easing) = easing {
                        let pieces = timing::segments(easing, reverse)?;
                        for pair in pieces.windows(2) {
                            let (a, b) = (&pair[0], &pair[1]);
                            if (a.to - a.from).signum() != (b.to - b.from).signum() {
                                points
                                    .entry(inside(a.end).to_bits())
                                    .or_insert_with(|| context("extremum"));
                            }
                        }
                    }
                }
                if points.len() > limit || midpoints.len() > limit {
                    return Err(overflow());
                }
            }
            Ok(())
        };
        if let Some(keys) = &spec.opacity {
            clock(
                None,
                "project.opacity",
                &keys
                    .iter()
                    .map(|k| (k.at, k.easing.as_deref()))
                    .collect::<Vec<_>>(),
            )?;
        }
        let tracks: BTreeMap<_, _> = spec.tracks.iter().map(|t| (t.id.as_str(), t)).collect();
        for (i, track) in spec.tracks.iter().enumerate() {
            let mut ancestors =
                std::iter::successors(Some(track), |t| t.parent.as_deref().map(|id| tracks[id]));
            if ancestors.any(|t| t.hidden) {
                continue;
            }
            clock(
                Some((i, track)),
                "keyframes",
                &track
                    .keyframes
                    .iter()
                    .map(|k| (k.at, k.easing.as_deref()))
                    .collect::<Vec<_>>(),
            )?;
            for (name, keys) in &track.channels {
                clock(
                    Some((i, track)),
                    name,
                    &keys
                        .iter()
                        .map(|k| (k.at, k.easing.as_deref()))
                        .collect::<Vec<_>>(),
                )?;
            }
        }
        let mut plan = Self::uniform(frames);
        plan.duration_ms = Some(spec.duration_ms);
        let mut grid: BTreeMap<_, _> = plan
            .samples
            .drain(..)
            .map(|(at, context)| (at.to_bits(), context))
            .collect();
        grid.extend(midpoints.into_iter().map(|(at, hint)| (at, Some(hint))));
        let mut neighbors = Vec::new();
        let mut previous: Option<(f64, Context)> = None;
        for (bits, key) in points {
            let at = f64::from_bits(bits);
            grid.insert(bits, Some(key.clone()));
            if let Some((start, prior)) = previous {
                let width = at - start;
                let mid = start + width / 2.;
                grid.entry(mid.to_bits())
                    .or_default()
                    .get_or_insert_with(|| Context {
                        kind: "midpoint",
                        ..prior.clone()
                    });
                // Probe both sides of interior keys, including short holds.
                if start > 0. {
                    neighbors.push((
                        width,
                        start + width / 8.,
                        Context {
                            kind: "after",
                            ..prior
                        },
                    ));
                }
                if at < 1. {
                    neighbors.push((
                        width,
                        at - width / 8.,
                        Context {
                            kind: "before",
                            ..key.clone()
                        },
                    ));
                }
            }
            previous = Some((at, key));
        }
        if grid.len() > limit {
            return Err(overflow());
        }
        neighbors.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, at, context) in neighbors {
            if grid.len() >= limit && !grid.contains_key(&at.to_bits()) {
                plan.skipped_neighbors += 1;
            } else {
                grid.entry(at.to_bits()).or_default().get_or_insert(context);
            }
        }
        plan.samples = grid
            .into_iter()
            .map(|(bits, hint)| (f64::from_bits(bits), hint))
            .collect();
        Ok(plan)
    }
}
