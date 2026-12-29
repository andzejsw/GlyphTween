use super::{Error, Node, invalid, unsupported};
use crate::{svg, timing::Easing};
use svgtypes::Color;

#[derive(PartialEq)]
pub(super) struct Clock {
    duration: u32,
    delay: u32,
    repeat: bool,
}

fn clock(node: Node<'_, '_>) -> Result<Clock, Error> {
    let ms = |s: &str| {
        s.strip_suffix("ms")
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| unsupported("Use whole milliseconds for dur and begin."))
    };
    let duration = ms(node.attribute("dur").unwrap_or(""))?;
    let delay = ms(node.attribute("begin").unwrap_or("0ms"))?;
    let repeat = node.attribute("repeatCount");
    if duration == 0
        || !matches!(repeat, None | Some("indefinite"))
        || node.attribute("fill") != Some("freeze")
    {
        return Err(unsupported(
            "Use a positive animation duration, fill=freeze and optional indefinite repetition.",
        ));
    }
    Ok(Clock {
        duration,
        delay,
        repeat: repeat.is_some(),
    })
}

pub(super) fn number(s: &str) -> Result<f64, Error> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
        .ok_or_else(|| invalid("Expected a finite animation value."))
}

fn list(value: &str) -> Result<Vec<&str>, Error> {
    // At most 256 keys plus initial and final holds.
    let items = value
        .split(';')
        .take(259)
        .map(str::trim)
        .collect::<Vec<_>>();
    if items.len() > 258 || items.iter().any(|s| s.is_empty()) {
        return Err(invalid("Supply at most 258 nonempty animation values."));
    }
    Ok(items)
}

fn interval(node: Node<'_, '_>, n: usize, t: f64) -> Result<(usize, f64), Error> {
    let times = if let Some(keys) = node.attribute("keyTimes") {
        list(keys)?
            .into_iter()
            .map(number)
            .collect::<Result<Vec<_>, _>>()?
    } else {
        (0..n).map(|i| i as f64 / (n - 1) as f64).collect()
    };
    if times.len() != n
        || times[0] != 0.
        || times[n - 1] != 1.
        || times.windows(2).any(|p| p[0] >= p[1])
    {
        return Err(invalid(
            "Match values to strictly increasing keyTimes from 0 to 1.",
        ));
    }
    let i = (times.partition_point(|&key| key <= t) - 1).min(n - 2);
    let x = (t - times[i]) / (times[i + 1] - times[i]);
    match (
        node.attribute("calcMode").unwrap_or("linear"),
        node.attribute("keySplines"),
    ) {
        ("linear", None) => Ok((i, x)),
        ("spline", Some(text)) => {
            let curves = list(text)?;
            if curves.len() != n - 1 {
                return Err(invalid("Supply one keySpline per interval."));
            }
            let mut easing = Easing::default();
            for (j, curve) in curves.into_iter().enumerate() {
                let controls = curve.split_ascii_whitespace().take(5).collect::<Vec<_>>();
                if controls.len() != 4 {
                    return Err(invalid("Use four control values per spline."));
                }
                let parsed = Easing::parse(&format!("cubic-bezier({})", controls.join(",")))?;
                if j == i {
                    easing = parsed;
                }
            }
            Ok((i, easing.sample(x)))
        }
        _ => Err(unsupported(
            "Use linear timing or spline timing with keySplines.",
        )),
    }
}

pub(super) fn property(name: &str) -> bool {
    matches!(
        name,
        "fill"
            | "stroke"
            | "opacity"
            | "stroke-opacity"
            | "fill-opacity"
            | "stroke-width"
            | "stroke-dasharray"
            | "stroke-dashoffset"
    )
}

pub(super) fn sample(
    node: Node<'_, '_>,
    t: f64,
    common: &mut Option<Clock>,
) -> Result<String, Error> {
    if node.children().any(|n| n.is_element())
        || node.attributes().any(|a| {
            !matches!(
                a.name(),
                "attributeName"
                    | "type"
                    | "dur"
                    | "begin"
                    | "repeatCount"
                    | "fill"
                    | "values"
                    | "from"
                    | "to"
                    | "keyTimes"
                    | "calcMode"
                    | "keySplines"
            )
        })
    {
        return Err(unsupported(
            "Unsupported animation attribute or nested element.",
        ));
    }
    let name = node.attribute("attributeName").unwrap_or("");
    let kind = node.attribute("type");
    let valid = if node.has_tag_name("animateTransform") {
        name == "transform" && kind.is_some()
    } else {
        kind.is_none() && (name == "d" || property(name))
    };
    if !valid {
        return Err(unsupported(
            "Use GlyphTween path, paint, opacity or transform animations.",
        ));
    }
    let timing = clock(node)?;
    if common.as_ref().is_some_and(|c| *c != timing) {
        return Err(unsupported(
            "All animations must share a duration, delay and repeat setting.",
        ));
    }
    *common = Some(timing);
    let values = match (
        node.attribute("values"),
        node.attribute("from"),
        node.attribute("to"),
    ) {
        (Some(text), None, None) => list(text)?,
        (None, Some(a), Some(b)) => vec![a, b],
        _ => return Err(invalid("Use a values list or a from and to pair.")),
    };
    if values.len() < 2 {
        return Err(invalid("An animation needs at least two values."));
    }
    let (i, f) = interval(node, values.len(), t)?;
    interpolate(name, kind, &values, i, f)
}

fn vector(name: &str, kind: Option<&str>, text: &str) -> Result<Vec<f64>, Error> {
    let v = text
        .split_ascii_whitespace()
        .take(4)
        .map(number)
        .collect::<Result<Vec<_>, _>>()?;
    let valid = match (name, kind, v.as_slice()) {
        ("transform", Some("translate" | "scale"), [_] | [_, _])
        | ("transform", Some("rotate"), [_] | [_, _, _]) => v.iter().all(|n| n.abs() <= 1e12),
        ("opacity" | "stroke-opacity" | "fill-opacity", None, [n]) => (0.0..=1.0).contains(n),
        ("stroke-width", None, [n]) => (0.0..=1e12).contains(n),
        ("stroke-dasharray", None, [a, b]) => {
            *a >= 0. && *b >= 0. && *a + *b > 0. && *a + *b <= 1e18
        }
        ("stroke-dashoffset", None, [n]) => n.abs() <= 1e30,
        _ => false,
    };
    if !valid {
        return Err(invalid(&format!(
            "Unsupported or out-of-range {name} value."
        )));
    }
    Ok(v)
}

pub(super) fn interpolate(
    name: &str,
    kind: Option<&str>,
    values: &[&str],
    i: usize,
    t: f64,
) -> Result<String, Error> {
    let j = (i + 1).min(values.len() - 1);
    let lerp = |a: f64, b: f64| {
        if t <= 0.5 {
            a + (b - a) * t
        } else {
            b + (a - b) * (1. - t)
        }
    };
    if name == "d" {
        // Validate every interval, including keys outside the sampled time.
        let mut active = String::new();
        for (k, pair) in values.windows(2).enumerate() {
            let d = svg::sample_d(pair[0], pair[1], t)?;
            if k == i {
                active = d;
            }
        }
        return Ok(active);
    }
    if matches!(name, "fill" | "stroke") {
        let colors = values
            .iter()
            .map(|s| {
                s.parse::<Color>().map_err(|_| {
                    unsupported("Use solid colors for paint. External references are unsupported.")
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let (a, b) = (colors[i], colors[j]);
        let channel = |x: u8, y: u8| lerp(x.into(), y.into()).round() as u8;
        let mut hex = format!(
            "#{:02x}{:02x}{:02x}",
            channel(a.red, b.red),
            channel(a.green, b.green),
            channel(a.blue, b.blue)
        );
        let alpha = channel(a.alpha, b.alpha);
        if alpha != 255 {
            hex.push_str(&format!("{alpha:02x}"));
        }
        return Ok(hex);
    }
    let vectors = values
        .iter()
        .map(|text| vector(name, kind, text))
        .collect::<Result<Vec<_>, _>>()?;
    if vectors.iter().any(|v| v.len() != vectors[0].len()) {
        return Err(invalid("Keep the number of animation components constant."));
    }
    let text = vectors[i]
        .iter()
        .zip(&vectors[j])
        .map(|(&x, &y)| lerp(x, y).to_string())
        .collect::<Vec<_>>()
        .join(" ");
    Ok(match kind {
        Some(kind) => format!("{kind}({text})"),
        None => text,
    })
}
