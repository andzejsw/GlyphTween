//! Compile each property on its own clock, independent of geometry keyframes.
use super::{Easing, Error, Pose, Track, invalid};
use crate::timing::{segments, segments_for_poses};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) const PROPERTIES: &[&str] = &[
    "translate",
    "translate_x",
    "translate_y",
    "scale",
    "scale_x",
    "scale_y",
    "rotation",
    "pivot",
    "pivot_x",
    "pivot_y",
    "opacity",
    "fill_opacity",
    "stroke_opacity",
    "fill",
    "stroke",
    "stroke_width",
    "trim_start",
    "trim_end",
    "trim_offset",
];

pub(crate) fn axis(name: &str) -> Option<(&str, usize)> {
    let (pair, component) = name.split_once('_')?;
    match (pair, component) {
        ("translate" | "scale" | "pivot", "x" | "y") => Some((pair, usize::from(component == "y"))),
        _ => None,
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub at: f64,
    pub value: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easing: Option<String>,
}

pub(super) struct Channel {
    pub(super) native: crate::timing::native::NativeTiming,
    pub(super) sampled_dash: bool,
    pub(super) approximations: crate::timing::Approximations,
    pub(super) times: Vec<f64>,
    pub(super) easings: Vec<Easing>,
    pub(super) poses: Vec<Pose>,
}

pub(super) fn compile(
    track: &Track,
    total: u32,
    duration: u32,
) -> Result<BTreeMap<String, Channel>, Error> {
    let mut channels = BTreeMap::new();
    for (name, keys) in &track.channels {
        if let Some((pair, _)) = axis(name)
            && track.channels.contains_key(pair)
        {
            return Err(invalid(&format!(
                "Track {:?} has conflicting channels {pair:?} and {name:?}. Choose the pair or individual axes.",
                track.id
            )));
        }
        let channel = Channel::compile(name, keys, total, duration, track.start_ms, track.reverse)
            .map_err(|mut err| {
                err.hint = format!("Track {:?}, channel {name:?}: {}", track.id, err.hint);
                err
            })?;
        channels.insert(name.clone(), channel);
    }
    Ok(channels)
}

fn at_key(index: usize, mut err: Error) -> Error {
    err.hint = format!("Key {}: {}", index + 1, err.hint);
    err
}

pub(crate) fn validate(name: &str, keys: &[Key]) -> Result<(), Error> {
    Channel::compile(name, keys, 1, 1, 0, false).map(|_| ())
}

impl Channel {
    pub(super) fn compile(
        name: &str,
        keys: &[Key],
        total: u32,
        duration: u32,
        start_ms: u32,
        reverse: bool,
    ) -> Result<Self, Error> {
        if !PROPERTIES.contains(&name) {
            return Err(invalid(&format!("Use one of {}.", PROPERTIES.join(", "))));
        }
        if !(2..=256).contains(&keys.len()) {
            return Err(invalid("Provide 2 to 256 keys for the property."));
        }
        let mut anchors = Vec::with_capacity(keys.len());
        for (i, key) in keys.iter().enumerate() {
            if key.easing.as_ref().is_some_and(|s| s.len() > 65536) {
                return Err(at_key(
                    i,
                    invalid("Use at most 64 KiB for one easing curve."),
                ));
            }
            if !(0.0..=1.0).contains(&key.at)
                || (i == 0 && key.at != 0.)
                || (i > 0 && key.at <= keys[i - 1].at)
                || (i + 1 == keys.len() && key.at != 1.)
            {
                return Err(at_key(
                    i,
                    invalid("Use strictly increasing times from at=0 to at=1."),
                ));
            }
            // Optional pose overrides still require a concrete value on every channel key.
            if key.value.is_null() {
                return Err(at_key(i, invalid("Provide a non-null property value.")));
            }
            // Store an axis in its existing pose slot, reusing validation and
            // interpolation. Only that component is read at render time.
            let data = if let Some((pair, index)) = axis(name) {
                let mut values = [if pair == "scale" { 1. } else { 0. }; 2];
                values[index] = key.value.as_f64().ok_or_else(|| {
                    at_key(
                        i,
                        Error::invalid("INVALID_POSE", "Use a number for an axis."),
                    )
                })?;
                json!({(pair): values})
            } else {
                json!({(name): key.value})
            };
            let pose: Pose = serde_json::from_value(data)
                .map_err(|e| at_key(i, Error::invalid("INVALID_POSE", e.to_string())))?;
            pose.validate().map_err(|e| at_key(i, e))?;
            let at = if reverse { 1. - key.at } else { key.at };
            let time = (start_ms as f64 + at * duration as f64) / total as f64;
            anchors.push((i, time, pose));
        }
        if let Some(easing) = &keys.last().unwrap().easing {
            segments(easing, false).map_err(|e| at_key(keys.len() - 1, e))?;
        }
        if reverse {
            anchors.reverse();
        }
        let mut times = vec![anchors[0].1];
        let mut poses = vec![anchors[0].2.clone()];
        let mut easings = Vec::new();
        let mut approximations = crate::timing::Approximations::default();
        let mut native = crate::timing::native::NativeTiming::default();
        for pair in anchors.windows(2) {
            let (a, start, from) = &pair[0];
            let (b, end, to) = &pair[1];
            // Easing always belongs to the earlier key in the authored order.
            let i = *a.min(b);
            let easing = keys[i].easing.as_deref().unwrap_or("linear");
            let pieces = segments_for_poses(easing, reverse, from, to).map_err(|e| at_key(i, e))?;
            if times.len() + pieces.len() > 256 {
                return Err(at_key(
                    i,
                    invalid(
                        "Use at most 256 keys per channel after sampling complex easing curves.",
                    ),
                ));
            }
            native.interval(easing, reverse, times.len() - 1, &pieces);
            for piece in pieces {
                approximations.include(piece.approximations);
                let t = if piece.end == 1. {
                    *end
                } else {
                    start + piece.end * (end - start)
                };
                if t <= *times.last().unwrap() {
                    return Err(at_key(i, invalid("Space the channel keys farther apart.")));
                }
                times.push(t);
                poses.push(from.sample_key(to, piece.to).map_err(|e| at_key(i, e))?);
                easings.push(piece.easing);
            }
        }
        Ok(Self {
            native,
            sampled_dash: false,
            approximations,
            times,
            easings,
            poses,
        })
    }

    pub(super) fn sample(&self, t: f64) -> Pose {
        let i = self
            .times
            .partition_point(|&s| s <= t)
            .saturating_sub(1)
            .min(self.easings.len() - 1);
        let x = ((t - self.times[i]) / (self.times[i + 1] - self.times[i])).clamp(0., 1.);
        self.poses[i].interpolate(&self.poses[i + 1], self.easings[i].sample(x))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(channels: Value) -> Track {
        serde_json::from_value(json!({
            "id": "meter", "start_ms": 250, "duration_ms": 500,
            "keyframes": [], "channels": channels
        }))
        .unwrap()
    }

    #[test]
    fn channels_hold_and_reverse_on_their_own_key_times() {
        let mut track = track(json!({
            "opacity": [
                {"at": 0, "value": 0},
                {"at": 0.25, "value": 0, "easing": "accelerate"},
                {"at": 1, "value": 1}
            ],
            "rotation": [{"at": 0, "value": 10}, {"at": 1, "value": 90}]
        }));
        let forward = compile(&track, 1000, 500).unwrap();
        assert_eq!(forward["opacity"].times, [0.25, 0.375, 0.75]);
        assert_eq!(forward["rotation"].times, [0.25, 0.75]);
        assert_eq!(forward["rotation"].sample(0.).rotation, 10.);
        assert_eq!(forward["rotation"].sample(1.).rotation, 90.);
        assert_eq!(forward["rotation"].sample(0.375).rotation, 30.);
        assert_eq!(forward["opacity"].sample(0.375).opacity, 0.);
        assert_eq!(forward["opacity"].sample(0.5625).opacity, 0.25);
        track.reverse = true;
        let reverse = compile(&track, 1000, 500).unwrap();
        assert_eq!(reverse["opacity"].times, [0.25, 0.625, 0.75]);
        for t in [0., 0.25, 0.375, 0.5625, 0.75, 1.] {
            let a = forward["opacity"].sample(t);
            let b = reverse["opacity"].sample(1. - t);
            assert!((a.opacity - b.opacity).abs() < 1e-12);
        }
    }

    #[test]
    fn all_supported_properties_sample_in_isolation() {
        let values = json!({
            "translate": [1., -2.], "scale": [2., 3.], "pivot": [4., 5.], "rotation": 10.,
            "translate_x": 1., "translate_y": -2., "scale_x": 2., "scale_y": 3.,
            "pivot_x": 4., "pivot_y": 5.,
            "opacity": 0.5, "fill_opacity": 0.2, "stroke_opacity": 0.8,
            "fill": "#ff0000", "stroke": "#abcdef", "stroke_width": 2.,
            "trim_start": 0.1, "trim_end": 0.9, "trim_offset": -1.
        });
        assert_eq!(PROPERTIES.len(), values.as_object().unwrap().len());
        for (name, value) in values.as_object().unwrap() {
            let track = track(json!({(name): [{"at":0, "value":value}, {"at":1, "value":value}]}));
            let channels = compile(&track, 1000, 500).unwrap();
            let pose = channels[name].sample(0.5);
            let data = serde_json::to_value(pose).unwrap();
            if let Some((pair, index)) = axis(name) {
                assert_eq!(&data[pair][index], value);
            } else {
                assert_eq!(data, json!({(name):value}));
            }
        }
    }

    #[test]
    fn complex_curves_clamp_and_count_expanded_keys() {
        let mut track = track(json!({
            "opacity": [{"at":0, "value":0, "easing":"overshoot"}, {"at":1, "value":1}]
        }));
        let channels = compile(&track, 1000, 500).unwrap();
        assert!(channels["opacity"].times.len() > 2);
        assert_eq!(channels["opacity"].sample(0.625).opacity, 1.);
        let keys = track.channels.get_mut("opacity").unwrap();
        *keys = (0..=255)
            .map(|n| Key {
                at: n as f64 / 255.,
                value: json!(0),
                easing: None,
            })
            .collect();
        assert_eq!(
            compile(&track, 1000, 500).unwrap()["opacity"].times.len(),
            256
        );
        track.channels.get_mut("opacity").unwrap()[0].easing = Some("accelerate-decelerate".into());
        let err = compile(&track, 1000, 500).err().unwrap();
        assert!(err.hint.contains("256"));
    }

    #[test]
    fn validation_reports_the_authored_key_even_when_reversed() {
        for (name, bad, good) in [
            ("opacity", json!(1.1), json!(0.5)),
            ("translate", json!([0]), json!([1, 2])),
            ("stroke_width", json!(-1), json!(2)),
            ("stroke", json!(null), json!("#abc")),
            ("fill", json!("red"), json!("#def")),
            ("trim_start", json!(-0.2), json!(0.1)),
        ] {
            let mut track = track(json!({(name): [{"at":0,"value":bad}, {"at":1,"value":good}]}));
            track.reverse = true;
            let err = compile(&track, 1000, 500).err().unwrap();
            assert!(err.hint.contains("meter") && err.hint.contains(name));
            assert!(err.hint.contains("Key 1"));
        }
        for channels in [
            json!({"unknown": [{"at":0,"value":1}, {"at":1,"value":2}]}),
            json!({"rotation": []}),
            json!({"rotation": [{"at":0.1,"value":1}, {"at":1,"value":2}]}),
            json!({"rotation": [{"at":0,"value":1}, {"at":0.9,"value":2}]}),
            json!({"rotation": [{"at":0,"value":1}, {"at":0,"value":2}, {"at":1,"value":3}]}),
            json!({"rotation": [{"at":0,"value":1}, {"at":1e-30,"value":2}, {"at":1,"value":3}]}),
            json!({"rotation": [{"at":0,"value":1}, {"at":1,"value":2,"easing":"invalid"}]}),
        ] {
            assert!(compile(&track(channels), 1000, 500).is_err());
        }
        assert!(serde_json::from_value::<Key>(json!({"at":0, "value":1, "extra":true})).is_err());
    }
}
