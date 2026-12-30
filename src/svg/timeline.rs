//! Version two uses one timeline for both SMIL output and offline sampling.
use super::{Error, Pair, header, parse_svg, pose::Pose, trim, write_path};
pub(crate) mod channel;
mod render;
use crate::timing::Easing;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub version: u32,
    pub duration_ms: u32,
    #[serde(default)]
    pub delay_ms: u32,
    #[serde(default, rename = "loop")]
    pub repeat: bool,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_svg: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mask: bool,
    #[serde(default)]
    pub start_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub channels: BTreeMap<String, Vec<channel::Key>>,
    pub keyframes: Vec<Keyframe>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keyframe {
    pub at: f64,
    pub svg: String,
    #[serde(default, skip_serializing_if = "Pose::is_default")]
    pub pose: Pose,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easing: Option<String>,
}

fn invalid(hint: &str) -> Error {
    Error::invalid("INVALID_TIMELINE", hint)
}

impl Spec {
    pub fn sequence(
        frames: Vec<String>,
        duration_ms: u32,
        delay_ms: u32,
        repeat: bool,
        reverse: bool,
        easing: Option<String>,
    ) -> Self {
        let intervals = frames.len() - 1;
        let keyframes = frames
            .into_iter()
            .enumerate()
            .map(|(i, svg)| Keyframe {
                at: i as f64 / intervals as f64,
                svg,
                pose: Pose::default(),
                easing: if i < intervals { easing.clone() } else { None },
            })
            .collect();
        Self {
            version: 2,
            duration_ms,
            delay_ms,
            repeat,
            tracks: vec![Track {
                channels: Default::default(),
                id: "icon".into(),
                parent: None,
                clip_svg: None,
                mask: false,
                start_ms: 0,
                duration_ms: None,
                reverse,
                keyframes,
            }],
        }
    }

    pub fn compile(&self) -> Result<Timeline, Error> {
        if self.version != 2
            || self.duration_ms == 0
            || self.tracks.is_empty()
            || self.tracks.len() > 128
        {
            return Err(invalid(
                "Use project version 2, a positive duration_ms and 1 to 128 tracks.",
            ));
        }
        let mut ids = BTreeSet::new();
        let mut tracks = Vec::new();
        let mut view = None;
        let mut total = 0;
        for track in &self.tracks {
            if track.id.trim().is_empty() || !ids.insert(&track.id) {
                return Err(invalid("Give each track a unique nonempty id."));
            }
            let t = track.compile(self.duration_ms)?;
            let pair = &t.intervals[0];
            if view
                .replace(pair.view_box)
                .is_some_and(|v| v != pair.view_box)
            {
                return Err(invalid("All tracks need the same viewBox."));
            }
            total += t
                .spans
                .iter()
                .map(|s| {
                    t.intervals[s.interval]
                        .paths
                        .iter()
                        .map(|p| p.from.stats().0)
                        .sum::<usize>()
                })
                .sum::<usize>();
            // Paint and dash animations are serialized once per path. Charge
            // them here even when a short morph has many independent keys.
            for (name, channel) in &t.channels {
                let copies = match name.as_str() {
                    "translate" | "scale" | "rotation" | "pivot" | "opacity" => 1,
                    _ => pair.paths.len(),
                };
                total += channel.poses.len() * copies;
            }
            if total > 131072 {
                return Err(invalid(
                    "Simplify the timeline to at most 131072 path commands and independent property samples.",
                ));
            }
            tracks.push(t);
        }
        let mut roots = Vec::new();
        for (i, spec) in self.tracks.iter().enumerate() {
            if let Some(parent) = &spec.parent {
                let j = self
                    .tracks
                    .iter()
                    .position(|t| t.id == *parent)
                    .ok_or_else(|| invalid("Parent must refer to an existing track id."))?;
                tracks[j].children.push(i);
            } else {
                roots.push(i);
            }
        }
        let mut reached = 0;
        let mut level = roots.clone();
        while !level.is_empty() {
            reached += level.len();
            level = level
                .into_iter()
                .flat_map(|i| tracks[i].children.iter().copied())
                .collect();
        }
        if reached != tracks.len() {
            return Err(invalid("Remove cycles from the parent relationships."));
        }
        if tracks.iter().all(|track| track.mask) {
            return Err(invalid(
                "Add a drawing track. Masks only clip their descendants.",
            ));
        }
        Ok(Timeline {
            roots,
            tracks,
            viewport: view.unwrap(),
            duration: self.duration_ms,
            delay: self.delay_ms,
            repeat: self.repeat,
        })
    }
}

struct Motion {
    channels: BTreeMap<String, channel::Channel>,
    times: Vec<f64>,
    easings: Vec<Easing>,
    spans: Vec<Span>,
    intervals: Vec<Pair>,
    poses: Vec<Pose>,
    clip: Option<String>,
    mask: bool,
    lengths: Vec<f64>,
    children: Vec<usize>,
}

// Multiple timing segments can share the same pair of source geometries.
struct Span {
    interval: usize,
    from: f64,
    to: f64,
}

impl Track {
    fn compile(&self, total: u32) -> Result<Motion, Error> {
        let duration = self
            .duration_ms
            .unwrap_or_else(|| total.saturating_sub(self.start_ms));
        if duration == 0 || self.start_ms > total || duration > total - self.start_ms {
            return Err(invalid(
                "Place each positive track duration within the project duration.",
            ));
        }
        let frames = &self.keyframes;
        if !(2..=256).contains(&frames.len())
            || frames[0].at != 0.0
            || frames.last().unwrap().at != 1.0
            || frames.windows(2).any(|p| p[0].at >= p[1].at)
        {
            return Err(invalid(
                "Provide 2 to 256 strictly increasing keyframes from at=0 to at=1.",
            ));
        }
        if let Some(value) = &frames.last().unwrap().easing {
            crate::timing::segments(value, false)?;
        }
        let mut ordered: Vec<_> = frames.iter().collect();
        if self.reverse {
            ordered.reverse();
        }
        let mut anchors = Vec::new();
        let mut easings = Vec::new();
        let mut intervals = Vec::new();
        for f in &ordered {
            let at = if self.reverse { 1.0 - f.at } else { f.at };
            let t = (self.start_ms as f64 + at * duration as f64) / total as f64;
            if anchors.last().is_some_and(|&prev| prev >= t) {
                return Err(invalid("Keyframes are too close to resolve."));
            }
            anchors.push(t);
        }
        let initial = &ordered[0].pose;
        for key in &ordered {
            key.pose.validate()?;
            key.pose.compatible(initial)?;
        }
        let mut poses = vec![initial.clone()];
        let mut spans = Vec::new();
        let mut times = vec![anchors[0]];
        for (i, pair) in ordered.windows(2).enumerate() {
            let f = if self.reverse { pair[1] } else { pair[0] };
            let pieces = crate::timing::segments_for_poses(
                f.easing.as_deref().unwrap_or("linear"),
                self.reverse,
                &pair[0].pose,
                &pair[1].pose,
            )?;
            if times.len() + pieces.len() > 256 {
                return Err(invalid(
                    "Use at most 256 keys per track after sampling complex easing curves.",
                ));
            }
            let geometry = Pair::parse(&pair[0].svg, &pair[1].svg)?;
            for piece in pieces {
                let at = if piece.end == 1. {
                    anchors[i + 1]
                } else {
                    anchors[i] + piece.end * (anchors[i + 1] - anchors[i])
                };
                if at <= *times.last().unwrap() {
                    return Err(invalid("Easing keys are too close to resolve."));
                }
                let pose = pair[0].pose.sample_key(&pair[1].pose, piece.to)?;
                if !(0.0..=1.0).contains(&piece.to) {
                    for path in &geometry.paths {
                        path.from.check_fraction(&path.to, piece.to)?;
                    }
                }
                times.push(at);
                poses.push(pose);
                easings.push(piece.easing);
                spans.push(Span {
                    interval: i,
                    from: piece.from,
                    to: piece.to,
                });
            }
            intervals.push(geometry);
        }
        let first = &intervals[0];
        let channels = channel::compile(self, total, duration)?;
        let field = |name: &str| {
            channels
                .get(name)
                .map_or(poses.as_slice(), |c| c.poses.as_slice())
        };
        // Dash lengths depend on both ends, and dash phase combines start
        // and offset. A shared spline is exact if either operand is constant
        // or both use the same time grid and easing.
        if channels.keys().any(|k| k.starts_with("trim_")) {
            let grid = |name: &str| {
                channels
                    .get(name)
                    .map_or((&times, &easings), |c| (&c.times, &c.easings))
            };
            let start = field("trim_start");
            let end = field("trim_end");
            if start.iter().any(|p| p.trim_start != start[0].trim_start) {
                for (name, get) in &TRIM[1..] {
                    let values = field(name);
                    if values.iter().any(|p| get(p) != get(&values[0]))
                        && grid(name) != grid("trim_start")
                    {
                        return Err(invalid(&format!(
                            "Track {:?} needs matching key times and easing for trim_start and {name}, or a constant trim_start.",
                            self.id
                        )));
                    }
                }
            }
            for i in 0..start.len().max(end.len()) {
                if start[i.min(start.len() - 1)].trim_start > end[i.min(end.len() - 1)].trim_end {
                    return Err(invalid(&format!(
                        "Track {:?} needs trim_start at or below trim_end throughout the track.",
                        self.id
                    )));
                }
            }
        }
        let mut lengths = Vec::new();
        if field("trim_start").iter().any(|p| p.trim_start != 0.)
            || field("trim_end").iter().any(|p| p.trim_end != 1.)
            || field("trim_offset").iter().any(|p| p.trim_offset != 0.)
        {
            for (i, path) in first.paths.iter().enumerate() {
                if field("stroke")[0].stroke.is_none() && !path.style.contains_key("stroke") {
                    return Err(invalid(
                        "Path trimming needs a visible stroke on every path of the track.",
                    ));
                }
                let d = path.from.sample(&path.to, 0.);
                if intervals.iter().any(|pair| {
                    let p = &pair.paths[i];
                    p.from.sample(&p.to, 1.) != d
                }) {
                    return Err(invalid(
                        "Use a separate track for trimming. The underlying stroke must remain the same shape.",
                    ));
                }
                lengths.push(trim::length(&d)?);
            }
        }
        if self.mask && self.clip_svg.is_some() {
            return Err(invalid("Use mask or clip_svg on a track, not both."));
        }
        let clip = if let Some(source) = &self.clip_svg {
            let (viewport, paths) = parse_svg(source)?;
            if viewport != first.view_box {
                return Err(invalid("Clip and track must share a viewBox."));
            }
            let mut xml = String::new();
            for p in paths {
                let rule = p.style.get("fill-rule").map_or("nonzero", String::as_str);
                xml.push_str(&format!(
                    r#"<path d="{}" clip-rule="{rule}"/>"#,
                    p.data.sample(&p.data, 0.)
                ));
            }
            Some(xml)
        } else {
            None
        };
        Ok(Motion {
            channels,
            poses,
            spans,
            lengths,
            clip,
            mask: self.mask,
            children: Vec::new(),
            times,
            easings,
            intervals,
        })
    }
}

type TrimField = (&'static str, fn(&Pose) -> f64);
const TRIM: [TrimField; 3] = [
    ("trim_start", |p| p.trim_start),
    ("trim_end", |p| p.trim_end),
    ("trim_offset", |p| p.trim_offset),
];

pub struct Timeline {
    roots: Vec<usize>,
    tracks: Vec<Motion>,
    viewport: [f64; 4],
    duration: u32,
    delay: u32,
    repeat: bool,
}

impl Timeline {
    pub(crate) fn timing(&self) -> (u32, u32, bool) {
        (self.duration, self.delay, self.repeat)
    }
}
