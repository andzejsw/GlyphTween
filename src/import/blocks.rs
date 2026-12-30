//! Convert independently timed ShapeShifter properties to a shared layer timeline.
use crate::timing::curve::Curve;
use crate::{Error, svg, timing::Easing};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const KEY_LIMIT: usize = 256;
type Frame = (f64, Value, Option<String>);

fn invalid(hint: &str) -> Error {
    Error::invalid("INVALID_BLOCK", hint)
}

#[derive(PartialEq)]
enum Key {
    Number(f64),
    Color([u8; 4]), // Android ARGB, not SVG RGBA.
    Path(String),
}

pub(super) fn argb(value: &str) -> Result<[u8; 4], Error> {
    let bad = || invalid("Use Android hex colors such as #rgb, #argb, #rrggbb or #aarrggbb.");
    let raw = value.trim();
    let digits = raw.strip_prefix('#').unwrap_or(raw);
    if !matches!(digits.len(), 3 | 4 | 6 | 8) || !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(bad());
    }
    let mut channels = [255; 4];
    let width = if digits.len() <= 4 { 1 } else { 2 };
    let skip = 4 - digits.len() / width;
    for (i, c) in channels[skip..].iter_mut().enumerate() {
        let hex = &digits[i * width..(i + 1) * width];
        *c = u8::from_str_radix(hex, 16).map_err(|_| bad())? * if width == 1 { 17 } else { 1 };
    }
    Ok(channels)
}

impl Key {
    // A clip whose controls all lie on one horizontal or vertical line
    // hides everything, regardless of its position or command sequence.
    fn empty_clip(&self) -> bool {
        let Self::Path(d) = self else { return false };
        kurbo::BezPath::from_svg(d).is_ok_and(|path| {
            let bounds = path.control_box();
            bounds.width() == 0. || bounds.height() == 0.
        })
    }

    fn parse(kind: &str, value: &Value) -> Result<Self, Error> {
        match kind {
            "number" => value
                .as_f64()
                .filter(|v| v.abs() <= 1e12)
                .map(Self::Number)
                .ok_or_else(|| invalid("Use finite numeric endpoints between -1e12 and 1e12.")),
            "path" => {
                let d = value
                    .as_str()
                    .ok_or_else(|| invalid("Provide path data strings at both endpoints."))?;
                Ok(Self::Path(svg::sample_d(d, d, 0.)?))
            }
            "color" => argb(value.as_str().unwrap_or_default()).map(Self::Color),
            _ => Err(invalid("Use a number, color or path animation block.")),
        }
    }

    fn interpolate(&self, other: &Self, t: f64) -> Result<Value, Error> {
        let lerp = |a: f64, b: f64| {
            if t <= 0.5 {
                a + (b - a) * t
            } else {
                b + (a - b) * (1. - t)
            }
        };
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => Ok(lerp(*a, *b).into()),
            (Self::Color(a), Self::Color(b)) => {
                let [alpha, r, g, b] =
                    std::array::from_fn(|i| lerp(a[i].into(), b[i].into()).round() as u8);
                let rgb = format!("{r:02x}{g:02x}{b:02x}");
                Ok(Value::String(if alpha == 255 {
                    format!("#{rgb}")
                } else {
                    format!("#{alpha:02x}{rgb}")
                }))
            }
            (Self::Path(a), Self::Path(b)) => Ok(Value::String(match t {
                0. => a.clone(),
                1. => b.clone(),
                _ => svg::sample_d(a, b, t)?,
            })),
            _ => Err(invalid("Keep the block type consistent for a property.")),
        }
    }
}

struct Block<'a> {
    kind: &'a str,
    start: f64,
    end: f64,
    from: Key,
    to: Key,
    curve: Curve,
}

impl<'a> Block<'a> {
    fn parse(raw: &'a Value, duration: u32) -> Result<Self, Error> {
        let time = |name: &str| {
            raw[name]
                .as_f64()
                .filter(|&n| n.fract() == 0. && (0.0..=f64::from(duration)).contains(&n))
                .ok_or_else(|| {
                    invalid("Use integer startTime and endTime within the animation duration.")
                })
        };
        let start = time("startTime")?;
        let end = time("endTime")?;
        if start >= end {
            return Err(invalid("Each block must start before its endTime."));
        }
        let kind = raw["type"]
            .as_str()
            .ok_or_else(|| invalid("Specify the block type."))?;
        let from = Key::parse(kind, &raw["fromValue"])?;
        let to = Key::parse(kind, &raw["toValue"])?;
        if let (Key::Path(a), Key::Path(b)) = (&from, &to) {
            svg::sample_d(a, b, 0.)?;
        }
        let preset = match raw.get("interpolator") {
            None => "FAST_OUT_SLOW_IN",
            Some(value) => value.as_str().ok_or_else(|| {
                invalid("Use an interpolator name or a custom easing path string.")
            })?,
        };
        Ok(Self {
            kind,
            start,
            end,
            from,
            to,
            curve: Curve::parse(preset)?,
        })
    }

    fn millis(&self, x: f64) -> f64 {
        self.start + (self.end - self.start) * x
    }

    fn fraction(&self, time: f64) -> f64 {
        // Avoid losing a joint to round-off when subtracting a large delay.
        self.curve
            .joints()
            .find(|&x| self.millis(x) == time)
            .unwrap_or_else(|| {
                (time.clamp(self.start, self.end) - self.start) / (self.end - self.start)
            })
    }

    fn joints(&self, name: &str, times: &mut Vec<f64>) {
        times.extend([self.start, self.end]);
        if self.from == self.to {
            return;
        }
        let mut joints: Vec<_> = self.curve.joints().collect();
        let mut limit = |from: f64, to: f64, bound: f64| {
            if from != to {
                self.curve
                    .crossings((bound - from) / (to - from), &mut joints);
            }
        };
        match (&self.from, &self.to) {
            (Key::Color(a), Key::Color(b)) => {
                for (&from, &to) in a.iter().zip(b) {
                    limit(from.into(), to.into(), 0.);
                    limit(from.into(), to.into(), 255.);
                }
            }
            (Key::Number(a), Key::Number(b)) => match name {
                "alpha" | "fillAlpha" | "strokeAlpha" | "trimPathStart" | "trimPathEnd"
                | "trimPathOffset" => {
                    limit(*a, *b, 0.);
                    limit(*a, *b, 1.);
                }
                "strokeWidth" => limit(*a, *b, 0.),
                _ => {}
            },
            _ => {}
        }
        times.extend(joints.into_iter().map(|x| self.millis(x)));
    }

    fn at(&self, name: &str, time: f64) -> Result<Value, Error> {
        let t = self.curve.sample(self.fraction(time));
        let value = self.from.interpolate(&self.to, t)?;
        // ShapeShifter applies property constraints after interpolation.
        // Preserve the full range on transforms and path data.
        if !(0.0..=1.0).contains(&t)
            && let Some(n) = value.as_f64()
        {
            return Ok(match name {
                "alpha" | "fillAlpha" | "strokeAlpha" | "trimPathStart" | "trimPathEnd"
                | "trimPathOffset" => n.clamp(0., 1.).into(),
                "strokeWidth" => n.max(0.).into(),
                _ => value,
            });
        }
        Ok(value)
    }
}

fn check_continuity(
    layer: &Value,
    name: &str,
    blocks: &mut Vec<Block<'_>>,
    times: &mut Vec<f64>,
    warnings: &mut Vec<String>,
) -> Result<(), Error> {
    blocks.sort_by(|a, b| a.start.total_cmp(&b.start));
    let jump = || {
        Error::unsupported(
            "DISCONTINUOUS_BLOCKS",
            format!(
                "Match each {name} block's fromValue to the previous endpoint or initial layer value."
            ),
        )
    };
    for pair in blocks.windows(2) {
        if pair[0].end > pair[1].start {
            return Err(Error::unsupported(
                "OVERLAPPING_BLOCKS",
                format!("Separate overlapping {name} blocks."),
            ));
        }
        if pair[0].to != pair[1].from {
            return Err(jump());
        }
    }
    let first = &blocks[0];
    if first.start > 0. {
        // Default-valued properties are omitted from saved projects.
        let base = match layer.get(name) {
            Some(value) => Key::parse(first.kind, value)?,
            None if first.kind == "number" => Key::Number(match name {
                "alpha" | "fillAlpha" | "strokeAlpha" | "scaleX" | "scaleY" | "trimPathEnd" => 1.,
                _ => 0.,
            }),
            None => return Ok(()),
        };
        if base != first.from
            && !(layer["type"] == "mask" && base.empty_clip() && first.from.empty_clip())
        {
            let (Key::Number(_), Key::Number(target)) = (&base, &first.from) else {
                return Err(jump());
            };
            // Hold the original value up to the last whole millisecond before
            // ShapeShifter switches to the first block's fromValue.
            let end = first.start;
            times.push(end - 1.);
            blocks.insert(
                0,
                Block {
                    kind: "number",
                    start: end - 1.,
                    end,
                    from: base,
                    to: Key::Number(*target),
                    curve: Curve::Exact("linear".into(), Easing::default()),
                },
            );
            let id = layer["id"].as_str().unwrap_or("?");
            warnings.push(format!(
                "Layer {id} approximates the initial {name} jump at {} ms with a 1 ms linear transition.", end
            ));
        }
    }
    Ok(())
}

// Each output interval has one easing shared by every animated property.
// When another property inserts a joint, restrict each Bézier to the new
// interval before checking whether the shared timing is representable.
fn easing<'a>(
    active: impl Iterator<Item = &'a Block<'a>>,
    start: f64,
    end: f64,
) -> Result<Option<String>, ()> {
    let mut css = None;
    for block in active {
        if block.start > start || block.end < end || block.from == block.to {
            continue;
        }
        let name = block
            .curve
            .exact(block.fraction(start), block.fraction(end))
            .ok_or(())?;
        if css.as_ref().is_some_and(|prev| *prev != name) {
            return Err(());
        }
        css = Some(name);
    }
    Ok(css)
}

// Match the cosine and its derivative at both ends of each interval.
// The cubic Hermite error in normalized progress is at most π⁴ h⁴ / 768
// for a step h measured as a fraction of the source block.
fn cosine_spline(a: f64, b: f64) -> String {
    let pi = std::f64::consts::PI;
    // cos(a)-cos(b) as a product avoids cancellation near the endpoints.
    let height = (pi * (a + b) * 0.5).sin() * (pi * (b - a) * 0.5).sin();
    let control = |t: f64| ((pi * t).sin() * pi * (b - a) / (6. * height)).clamp(0., 1.);
    let (left, right) = (control(a), 1. - control(b));
    format!("cubic-bezier(0.3333333333333333,{left},0.6666666666666666,{right})")
}

// Keep the most samples where a straight chord misses the source curve.
// Check quarter points too, since an S curve can cross its chord at halfway.
fn sample_times(active: &[&Block], start: f64, end: f64, steps: usize) -> Vec<f64> {
    let error = |a: f64, b: f64| {
        let mut worst = 0_f64;
        for block in active {
            let value = |t| block.curve.sample(block.fraction(t));
            let (left, right) = (value(a), value(b));
            for u in [0.25, 0.5, 0.75] {
                let source = value(a + (b - a) * u);
                worst = worst.max((source - (left + (right - left) * u)).abs());
            }
        }
        worst
    };
    let mut spans = vec![(start, end, error(start, end))];
    let mut times = Vec::new();
    while spans.len() < steps {
        let (i, &(a, b, worst)) = spans
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.2.total_cmp(&b.2))
            .unwrap();
        if worst < 0.0001 {
            break;
        }
        let mid = a + (b - a) * 0.5;
        if mid == a || mid == b {
            break;
        }
        times.push(mid);
        spans[i] = (a, mid, error(a, mid));
        spans.push((mid, b, error(mid, b)));
    }
    times
}

pub(super) fn frames(
    layer: &Value,
    blocks: &[&Value],
    duration: u32,
    warnings: &mut Vec<String>,
) -> Result<Vec<Frame>, Error> {
    if duration == 0 || !layer.is_object() {
        return Err(invalid("Provide a layer object and a positive duration."));
    }
    let mut tracks = BTreeMap::<&str, Vec<Block>>::new();
    // Bézier extrema can fall between microseconds. Preserve their times
    // as fractional milliseconds until converting to project key fractions.
    let total = f64::from(duration);
    let mut times = vec![0., total];
    let mut bounce = BTreeSet::new();
    let limit = || {
        Error::unsupported(
            "IMPORT_KEY_LIMIT",
            "Simplify this layer to at most 256 keyframes.",
        )
    };
    let check_limit = |times: &mut Vec<f64>| {
        times.sort_by(f64::total_cmp);
        times.dedup();
        if times.len() > KEY_LIMIT {
            Err(limit())
        } else {
            Ok(())
        }
    };
    for raw in blocks {
        let name = raw["propertyName"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| invalid("Each block needs a propertyName."))?;
        let block = Block::parse(raw, duration).map_err(|mut err| {
            err.hint = format!("Layer {} ({name}): {}", layer["id"], err.hint);
            err
        })?;
        block.joints(name, &mut times);
        if raw["interpolator"] == "BOUNCE" && block.from != block.to {
            bounce.insert(name);
        }
        if times.len() > KEY_LIMIT {
            check_limit(&mut times)?;
        }
        tracks.entry(name).or_default().push(block);
    }
    for (name, blocks) in &mut tracks {
        check_continuity(layer, name, blocks, &mut times, warnings)?;
    }
    check_limit(&mut times)?;
    let id = layer["id"].as_str().unwrap_or("?");
    if !bounce.is_empty() {
        warnings.push(format!(
            "Approximated BOUNCE on layer {id} ({}) by smoothing the last millionth of the block before each jump and the endpoint.",
            bounce.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    let mut keys = Vec::new();
    let mut sampled = Vec::new();
    let mut sampled_properties = BTreeSet::new();
    for interval in times.windows(2) {
        let (start, end) = (interval[0], interval[1]);
        match easing(tracks.values().flatten(), start, end) {
            Ok(css) => {
                keys.push((start, css));
            }
            Err(()) => {
                let mut active = Vec::new();
                for (&name, blocks) in &tracks {
                    if let Some(block) = blocks
                        .iter()
                        .find(|b| b.start <= start && end <= b.end && b.from != b.to)
                    {
                        active.push((name, block));
                    }
                }
                sampled.push((keys.len(), start, end, active));
                keys.push((start, None));
            }
        }
    }
    keys.push((total, None));
    if !sampled.is_empty() {
        let steps = ((KEY_LIMIT - keys.len()) / sampled.len() + 1).min(64);
        if steps < 2 {
            return Err(limit());
        }
        let mut cosines = BTreeSet::new();
        let pieces = steps.min(16);
        for (index, start, end, active) in sampled {
            let first = active[0].1;
            if active.iter().all(|(_, b)| {
                matches!(b.curve, Curve::Cosine) && b.start == first.start && b.end == first.end
            }) {
                cosines.extend(active.iter().map(|(name, _)| *name));
                let mut a = start;
                for i in 1..=pieces {
                    let b = if i == pieces {
                        end
                    } else {
                        start + (end - start) * i as f64 / pieces as f64
                    };
                    if b <= a {
                        continue;
                    }
                    let (u, v) = (first.fraction(a), first.fraction(b));
                    let spline = (v > u).then(|| cosine_spline(u, v));
                    if a == start {
                        keys[index].1 = spline;
                    } else {
                        keys.push((a, spline));
                    }
                    a = b;
                }
            } else {
                sampled_properties.extend(active.iter().map(|(name, _)| *name));
                let blocks: Vec<_> = active.into_iter().map(|(_, b)| b).collect();
                for time in sample_times(&blocks, start, end, steps) {
                    keys.push((time, None));
                }
            }
        }
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        if !cosines.is_empty() {
            warnings.push(format!(
                "Approximated ACCELERATE_DECELERATE on layer {id} ({}) with up to {pieces} cubic intervals per segment.",
                cosines.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
        if !sampled_properties.is_empty() {
            warnings.push(format!(
            "Approximated easing on layer {id} ({}) with up to {steps} linear intervals per segment. Check intermediate frames.",
            sampled_properties.into_iter().collect::<Vec<_>>().join(", ")
        ));
        }
    }
    let mut out = Vec::with_capacity(keys.len());
    let mut bytes = 0;
    for (time, ease) in keys {
        let mut frame = layer.clone();
        for (&name, blocks) in &tracks {
            let index = blocks
                .partition_point(|b| b.start <= time)
                .saturating_sub(1);
            frame[name] = blocks[index].at(name, time)?;
        }
        bytes += frame.to_string().len();
        if bytes > 16 * 1024 * 1024 {
            return Err(Error::unsupported(
                "IMPORT_LAYER_LIMIT",
                "Reduce geometry or keyframes to fit the 16 MiB layer limit.",
            ));
        }
        out.push((time, frame, ease));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rotation(start: u32, end: u32, from: u32, to: u32) -> Value {
        json!({"propertyName":"rotation","type":"number","startTime":start,"endTime":end,
            "fromValue":from,"toValue":to,"interpolator":"FAST_OUT_SLOW_IN"})
    }

    #[test]
    fn out_of_order_blocks_preserve_gaps_and_material_timing() {
        let a = rotation(100, 300, 0, 45);
        let b = rotation(400, 500, 45, 90);
        let mut warnings = Vec::new();
        let keys = frames(&json!({"rotation":0}), &[&b, &a], 600, &mut warnings).unwrap();
        let values: Vec<_> = keys
            .iter()
            .map(|(ms, key, _)| (*ms as u32, key["rotation"].as_f64().unwrap()))
            .collect();
        assert_eq!(
            values,
            [
                (0, 0.),
                (100, 0.),
                (300, 45.),
                (400, 45.),
                (500, 90.),
                (600, 90.)
            ]
        );
        assert_eq!(keys[1].2.as_deref(), Some("cubic-bezier(0.4,0,0.2,1)"));
        assert_eq!(keys[2].2, None);
        assert_eq!(keys[5].2, None);
        assert!(warnings.is_empty());
    }

    #[test]
    fn mixed_curves_sample_geometry_and_android_colors_at_shared_times() {
        let shape = json!({"propertyName":"pathData","type":"path","startTime":0,"endTime":240,
            "fromValue":"M0 0 H10","toValue":"M0 0 H20","interpolator":"LINEAR"});
        let paint = json!({"propertyName":"fillColor","type":"color","startTime":0,"endTime":240,
            "fromValue":"#0000","toValue":"#fff","interpolator":"LINEAR"});
        let mut turn = rotation(0, 240, 0, 80);
        turn["interpolator"] = json!("ACCELERATE");
        let mut warnings = Vec::new();
        let keys = frames(&json!({}), &[&shape, &paint, &turn], 240, &mut warnings).unwrap();
        assert!(keys.len() <= 256 && !warnings.is_empty());
        let (_, mid, ease) = keys.iter().find(|k| k.0 == 120.).unwrap();
        assert_eq!(mid["pathData"], "M0 0 L15 0");
        assert_eq!(mid["fillColor"], "#80808080");
        assert!((mid["rotation"].as_f64().unwrap() - 20.).abs() < 1e-8);
        assert_eq!(*ease, None);
    }

    #[test]
    fn color_continuity_compares_channels_not_notation() {
        let a = json!({"type":"color","propertyName":"fillColor","startTime":5,"endTime":10,
            "fromValue":"#ffAABBCC","toValue":"#123"});
        let b = json!({"type":"color","propertyName":"fillColor","startTime":10,"endTime":15,
            "fromValue":"#112233","toValue":"#789"});
        let keys = frames(&json!({"fillColor":"#abc"}), &[&a, &b], 15, &mut vec![]).unwrap();
        assert_eq!(keys[2].1["fillColor"], "#112233");
        assert_eq!(keys[2].2.as_deref(), Some("cubic-bezier(0.4,0,0.2,1)"));
    }

    #[test]
    fn delayed_numeric_jump_holds_base_until_previous_millisecond() {
        let alpha = json!({"type":"number","propertyName":"alpha","startTime":500,"endTime":900,
            "fromValue":0.4,"toValue":1.0});
        let mut warnings = Vec::new();
        let keys = frames(&json!({"id":"93","alpha":1}), &[&alpha], 900, &mut warnings).unwrap();
        let values = keys
            .iter()
            .map(|(ms, key, _)| (*ms as u32, key["alpha"].as_f64().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(values, [(0, 1.), (499, 1.), (500, 0.4), (900, 1.)]);
        assert_eq!(keys[1].2.as_deref(), Some("linear"));
        assert_eq!(keys[2].2.as_deref(), Some("cubic-bezier(0.4,0,0.2,1)"));
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("1 ms"));
        let omitted_default = frames(&json!({"id":"93"}), &[&alpha], 900, &mut vec![]).unwrap();
        assert_eq!(omitted_default, keys);
    }

    #[test]
    fn overshoot_extends_geometry_but_respects_paint_constraints() {
        let mut shape = json!({"propertyName":"pathData","type":"path","startTime":0,"endTime":480,
            "fromValue":"M0 0 H10","toValue":"M0 0 H18","interpolator":"ANTICIPATE_OVERSHOOT"});
        let mut alpha = json!({"propertyName":"fillAlpha","type":"number","startTime":0,"endTime":480,
            "fromValue":0,"toValue":1,"interpolator":"ANTICIPATE_OVERSHOOT"});
        let width = json!({"propertyName":"strokeWidth","type":"number","startTime":0,"endTime":480,
            "fromValue":0,"toValue":8,"interpolator":"ANTICIPATE_OVERSHOOT"});
        let keys = frames(&json!({}), &[&shape, &alpha, &width], 480, &mut vec![]).unwrap();
        let key = |time| &keys.iter().find(|k| k.0 == time).unwrap().1;
        assert_eq!(key(120.)["pathData"], "M0 0 L9 0");
        assert_eq!(key(120.)["fillAlpha"], 0.);
        assert_eq!(key(120.)["strokeWidth"], 0.);
        assert_eq!(key(360.)["pathData"], "M0 0 L19 0");
        assert_eq!(key(360.)["fillAlpha"], 1.);
        assert_eq!(key(360.)["strokeWidth"], 9.);

        shape["interpolator"] = json!("M0 0 C0 0 0 1 1 1");
        alpha["interpolator"] = json!("LINEAR");
        let keys = frames(&json!({}), &[&shape, &alpha], 480, &mut vec![]).unwrap();
        let (_, values, _) = keys.iter().find(|k| k.0 == 60.).unwrap();
        assert_eq!(values["pathData"], "M0 0 L14 0");
        assert_eq!(values["fillAlpha"], 0.125);
    }

    #[test]
    fn only_empty_masks_can_exchange_different_flat_paths() {
        let shape = json!({"propertyName":"pathData","type":"path","startTime":1,"endTime":20,
            "fromValue":"M0 2 C1 2 3 2 4 2 Z","toValue":"M0 2 C1 1 3 1 4 2 Z"});
        let key = |kind, path| {
            frames(
                &json!({"type":kind,"pathData":path}),
                &[&shape],
                20,
                &mut vec![],
            )
        };
        let flat = "M0 1 H4 Z";
        assert!(key("mask", flat).is_ok());
        assert_eq!(key("path", flat).unwrap_err().code, "DISCONTINUOUS_BLOCKS");
        assert_eq!(
            key("mask", "M0 1 H4 V2 Z").unwrap_err().code,
            "DISCONTINUOUS_BLOCKS"
        );
    }

    #[test]
    fn rejects_discontinuities_conflicts_and_invalid_data() {
        let a = rotation(5, 10, 0, 20);
        let b = rotation(10, 15, 21, 30);
        let c = rotation(9, 15, 20, 30);
        let error = |blocks: &[&Value]| {
            frames(&json!({}), blocks, 20, &mut vec![])
                .unwrap_err()
                .code
        };
        assert_eq!(error(&[&a, &b]), "DISCONTINUOUS_BLOCKS");
        assert_eq!(error(&[&a, &c]), "OVERLAPPING_BLOCKS");
        let shape = json!({"propertyName":"pathData","type":"path","startTime":1,"endTime":20,
            "fromValue":"M0 0 H10","toValue":"M0 0 H20"});
        assert_eq!(
            frames(&json!({"pathData":"M0 0 H30"}), &[&shape], 20, &mut vec![])
                .unwrap_err()
                .code,
            "DISCONTINUOUS_BLOCKS"
        );
        for (field, bad) in [
            ("startTime", json!(10)),
            ("endTime", json!(21)),
            ("startTime", json!(-1)),
            ("endTime", json!(9.5)),
            ("toValue", json!("20")),
        ] {
            let mut item = a.clone();
            item[field] = bad;
            assert_eq!(error(&[&item]), "INVALID_BLOCK");
        }
    }

    #[test]
    fn protects_the_keyframe_budget() {
        let data: Vec<_> = (0..256).map(|i| rotation(i, i + 1, i, i + 1)).collect();
        let blocks = data.iter().collect::<Vec<_>>();
        let err = frames(&json!({}), &blocks, 256, &mut vec![]).unwrap_err();
        assert_eq!(err.code, "IMPORT_KEY_LIMIT");
        // A 1 ms transition also counts toward the layer's key budget.
        let err = frames(&json!({"rotation":0}), &blocks[2..], 256, &mut vec![]).unwrap_err();
        assert_eq!(err.code, "IMPORT_KEY_LIMIT");
    }
}
