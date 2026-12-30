//! Per-keyframe transforms, paint overrides and stroke trimming.

use super::{Style, number, valid_number};
use crate::Error;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pose {
    #[serde(skip_serializing_if = "at_origin")]
    pub translate: [f64; 2],
    #[serde(skip_serializing_if = "unit_scale")]
    pub scale: [f64; 2],
    #[serde(skip_serializing_if = "zero")]
    pub rotation: f64,
    #[serde(skip_serializing_if = "at_origin")]
    pub pivot: [f64; 2],
    #[serde(skip_serializing_if = "one")]
    pub opacity: f64,
    #[serde(skip_serializing_if = "one")]
    pub fill_opacity: f64,
    #[serde(skip_serializing_if = "one")]
    pub stroke_opacity: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<f64>,
    #[serde(skip_serializing_if = "zero")]
    pub trim_start: f64,
    #[serde(skip_serializing_if = "one")]
    pub trim_end: f64,
    #[serde(skip_serializing_if = "zero")]
    pub trim_offset: f64,
}

fn at_origin(p: &[f64; 2]) -> bool {
    *p == [0.; 2]
}

fn unit_scale(p: &[f64; 2]) -> bool {
    *p == [1.; 2]
}

fn zero(n: &f64) -> bool {
    *n == 0.
}

fn one(n: &f64) -> bool {
    *n == 1.
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            translate: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
            pivot: [0.; 2],
            opacity: 1.,
            fill_opacity: 1.,
            stroke_opacity: 1.,
            fill: None,
            stroke: None,
            stroke_width: None,
            trim_start: 0.,
            trim_end: 1.,
            trim_offset: 0.,
        }
    }
}

fn rgb(value: &str) -> Option<[u8; 3]> {
    let digits = value.strip_prefix('#')?;
    if !matches!(digits.len(), 3 | 6) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let c = value.parse::<svgtypes::Color>().ok()?;
    Some([c.red, c.green, c.blue])
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub(crate) fn sin_cos(degrees: f64) -> (f64, f64) {
    match degrees.rem_euclid(360.) {
        0. => (0., 1.),
        90. => (1., 0.),
        180. => (0., -1.),
        270. => (-1., 0.),
        angle => angle.to_radians().sin_cos(),
    }
}

impl Pose {
    pub(crate) fn affine(&self) -> kurbo::Affine {
        use kurbo::Affine;
        let [x, y] = self.pivot;
        let [dx, dy] = self.translate;
        let [sx, sy] = self.scale;
        let (sin, cos) = sin_cos(self.rotation);
        Affine::translate((x + dx, y + dy))
            * Affine::new([cos * sx, sin * sx, -sin * sy, cos * sy, 0., 0.])
            * Affine::translate((-x, -y))
    }

    pub(super) fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub(crate) fn validate(&self) -> Result<(), Error> {
        for (name, values) in [
            ("translate", self.translate.as_slice()),
            ("scale", &self.scale),
            ("pivot", &self.pivot),
            ("rotation", &[self.rotation]),
            ("trim_offset", &[self.trim_offset]),
        ] {
            if !values.iter().copied().all(valid_number) {
                return Err(Error::invalid(
                    "INVALID_POSE",
                    format!("Use finite {name} values between -1e12 and 1e12."),
                ));
            }
        }
        if [self.opacity, self.fill_opacity, self.stroke_opacity]
            .iter()
            .any(|a| !(0.0..=1.0).contains(a))
        {
            return Err(Error::invalid(
                "INVALID_POSE",
                "Keep opacity between 0 and 1.",
            ));
        }
        if !(0.0..=1.0).contains(&self.trim_start)
            || !(self.trim_start..=1.0).contains(&self.trim_end)
        {
            return Err(Error::invalid(
                "INVALID_POSE",
                "Use 0 <= trim_start <= trim_end <= 1. Use trim_offset to move the visible segment.",
            ));
        }
        if self
            .stroke_width
            .is_some_and(|n| !valid_number(n) || n < 0.)
        {
            return Err(Error::invalid(
                "INVALID_POSE",
                "Use a finite stroke_width between 0 and 1e12.",
            ));
        }
        for (name, color) in [("fill", &self.fill), ("stroke", &self.stroke)] {
            if color.as_deref().is_some_and(|s| rgb(s).is_none()) {
                return Err(Error::invalid(
                    "INVALID_POSE",
                    format!("Use an opaque #rgb or #rrggbb color for {name}."),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn compatible(&self, other: &Self) -> Result<(), Error> {
        for (name, a, b) in [
            ("fill", self.fill.is_some(), other.fill.is_some()),
            ("stroke", self.stroke.is_some(), other.stroke.is_some()),
            (
                "stroke_width",
                self.stroke_width.is_some(),
                other.stroke_width.is_some(),
            ),
        ] {
            if a != b {
                return Err(Error::invalid(
                    "INVALID_POSE",
                    format!("Specify {name} on every keyframe of the track or omit it throughout."),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn sample_key(&self, other: &Self, t: f64) -> Result<Self, Error> {
        if t == 1. {
            return Ok(other.clone());
        }
        let mut pose = self.interpolate(other, t);
        pose.opacity = pose.opacity.clamp(0., 1.);
        pose.fill_opacity = pose.fill_opacity.clamp(0., 1.);
        pose.stroke_opacity = pose.stroke_opacity.clamp(0., 1.);
        pose.stroke_width = pose.stroke_width.map(|w| w.max(0.));
        pose.trim_start = pose.trim_start.clamp(0., 1.);
        pose.trim_end = pose.trim_end.clamp(pose.trim_start, 1.);
        pose.validate()?;
        Ok(pose)
    }

    pub(crate) fn interpolate(&self, other: &Self, t: f64) -> Self {
        // Interpolate from the nearer endpoint to preserve both endpoints exactly.
        let lerp = |a: f64, b: f64| {
            if t <= 0.5 {
                a + (b - a) * t
            } else {
                b + (a - b) * (1. - t)
            }
        };
        let pair = |a: [f64; 2], b: [f64; 2]| [lerp(a[0], b[0]), lerp(a[1], b[1])];
        let color = |a: &Option<String>, b: &Option<String>| {
            let a = rgb(a.as_deref()?)?;
            let b = rgb(b.as_deref()?)?;
            Some(hex(std::array::from_fn(|i| {
                lerp(a[i].into(), b[i].into()).round() as u8
            })))
        };
        Self {
            translate: pair(self.translate, other.translate),
            scale: pair(self.scale, other.scale),
            rotation: lerp(self.rotation, other.rotation),
            pivot: pair(self.pivot, other.pivot),
            opacity: lerp(self.opacity, other.opacity),
            fill_opacity: lerp(self.fill_opacity, other.fill_opacity),
            stroke_opacity: lerp(self.stroke_opacity, other.stroke_opacity),
            fill: color(&self.fill, &other.fill),
            stroke: color(&self.stroke, &other.stroke),
            stroke_width: self
                .stroke_width
                .zip(other.stroke_width)
                .map(|(a, b)| lerp(a, b)),
            trim_start: lerp(self.trim_start, other.trim_start),
            trim_end: lerp(self.trim_end, other.trim_end),
            trim_offset: lerp(self.trim_offset, other.trim_offset),
        }
    }

    pub(super) fn apply(&self, style: &mut Style) {
        for (key, color) in [("fill", &self.fill), ("stroke", &self.stroke)] {
            if let Some(channels) = color.as_deref().and_then(rgb) {
                style.insert(key, hex(channels));
            }
        }
        if let Some(width) = self.stroke_width {
            let mut s = String::new();
            number(&mut s, width);
            style.insert("stroke-width", s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn identity_pose_round_trips_as_an_empty_object() {
        let pose: Pose = serde_json::from_str("{}").unwrap();
        assert!(pose.is_default());
        assert_eq!(pose.scale, [1., 1.]);
        assert_eq!((pose.opacity, pose.trim_end), (1., 1.));
        assert_eq!(serde_json::to_value(&pose).unwrap(), json!({}));
        let data = json!({"translate": [4., 7.], "opacity": 0., "trim_end": 0.});
        let pose: Pose = serde_json::from_value(data.clone()).unwrap();
        assert_eq!(serde_json::to_value(pose).unwrap(), data);
        assert!(serde_json::from_value::<Pose>(json!({"rotate": 10})).is_err());
    }

    #[test]
    fn interpolation_includes_turns_signed_offsets_and_rounded_rgb_channels() {
        let from = Pose {
            fill: Some("#F00".into()),
            stroke: Some("#001122".into()),
            stroke_width: Some(0.),
            trim_offset: -1.,
            ..Pose::default()
        };
        let to = Pose {
            translate: [-8., 4.],
            scale: [2., -1.],
            rotation: 720.,
            pivot: [8., 16.],
            opacity: 0.,
            fill_opacity: 0.5,
            stroke_opacity: 0.25,
            fill: Some("#0000ff".into()),
            stroke: Some("#345".into()),
            stroke_width: Some(3.),
            trim_start: 0.5,
            trim_end: 0.75,
            trim_offset: 2.,
        };
        from.validate().unwrap();
        to.validate().unwrap();
        from.compatible(&to).unwrap();
        let mid = from.interpolate(&to, 0.5);
        mid.validate().unwrap();
        assert_eq!(mid.translate, [-4., 2.]);
        assert_eq!(mid.scale, [1.5, 0.]);
        assert_eq!(mid.rotation, 360.);
        assert_eq!(mid.pivot, [4., 8.]);
        assert_eq!(mid.opacity, 0.5);
        assert_eq!((mid.fill_opacity, mid.stroke_opacity), (0.75, 0.625));
        assert_eq!(mid.fill.as_deref(), Some("#800080"));
        assert_eq!(mid.stroke.as_deref(), Some("#1a2b3c"));
        assert_eq!(mid.stroke_width, Some(1.5));
        assert_eq!(
            (mid.trim_start, mid.trim_end, mid.trim_offset),
            (0.25, 0.875, 0.5)
        );
    }

    #[test]
    fn exact_endpoints_and_paint_overrides_preserve_other_attributes() {
        let pose = Pose {
            translate: [1e-8, 1e12],
            fill: Some("#AbC".into()),
            stroke: Some("#000000".into()),
            stroke_width: Some(1.),
            opacity: 0.2,
            ..Pose::default()
        };
        let other = Pose {
            translate: [1e12, 1e-8],
            ..pose.clone()
        };
        assert_eq!(pose.interpolate(&other, 0.).translate, pose.translate);
        assert_eq!(pose.interpolate(&other, 1.).translate, other.translate);
        let mut style = Style::from([
            ("fill", "none".into()),
            ("stroke-width", "3".into()),
            ("opacity", "0.5".into()),
            ("stroke-linejoin", "round".into()),
        ]);
        pose.apply(&mut style);
        assert_eq!(style["fill"], "#aabbcc");
        assert_eq!(style["stroke"], "#000000");
        assert_eq!(style["stroke-width"], "1");
        assert_eq!(style["opacity"], "0.5");
        assert_eq!(style["stroke-linejoin"], "round");
        let snapshot = style.clone();
        Pose::default().apply(&mut style);
        assert_eq!(style, snapshot);
    }

    #[test]
    fn optional_overrides_must_be_present_on_every_frame_or_none() {
        for value in [
            json!({"fill":"#abc"}),
            json!({"stroke":"#abc"}),
            json!({"stroke_width":0}),
        ] {
            let pose: Pose = serde_json::from_value(value).unwrap();
            assert!(pose.compatible(&Pose::default()).is_err());
            assert!(Pose::default().compatible(&pose).is_err());
        }
    }

    #[test]
    fn rejects_invalid_colors_trim_ranges_and_unbounded_values() {
        for value in [
            json!({"fill":"red"}),
            json!({"stroke":"#ffff"}),
            json!({"fill":"#112233ff"}),
            json!({"fill":"#abc   "}),
            json!({"stroke":"#0g0"}),
            json!({"stroke":"url(#pattern)"}),
            json!({"opacity":1.1}),
            json!({"trim_start":-0.1}),
            json!({"trim_end":1.1}),
            json!({"trim_start":0.8,"trim_end":0.2}),
            json!({"trim_offset":1e13}),
            json!({"stroke_width":-1}),
            json!({"translate":[0,1e13]}),
            json!({"scale":[-1e13,1]}),
            json!({"pivot":[0,1e13]}),
        ] {
            let pose: Pose = serde_json::from_value(value).unwrap();
            assert_eq!(pose.validate().unwrap_err().exit, 2, "{pose:?}");
        }
        let bad = Pose {
            rotation: f64::NAN,
            ..Pose::default()
        };
        assert!(bad.validate().is_err());
    }
}
