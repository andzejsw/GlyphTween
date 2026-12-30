//! Automatic two-icon transitions. Keep compatible output on the original
//! pair pipeline. Use one timeline track per matched path for richer motion.
use super::{
    Error, Pair, Path, Style, correspond, header,
    pose::Pose,
    timeline::{Keyframe, Spec, Track},
    write_path,
};

pub(crate) enum Motion {
    Pair(Pair),
    Layers(Vec<Track>),
}

impl Motion {
    pub fn sequence(
        self,
        duration_ms: u32,
        delay_ms: u32,
        repeat: bool,
        reverse: bool,
        easing: Option<String>,
    ) -> Spec {
        match self {
            Self::Pair(pair) => Spec::sequence(
                vec![pair.frame(0.), pair.frame(1.)],
                duration_ms,
                delay_ms,
                repeat,
                reverse,
                easing,
            ),
            Self::Layers(mut tracks) => {
                for track in &mut tracks {
                    track.reverse = reverse;
                    track.keyframes[0].easing.clone_from(&easing);
                }
                Spec {
                    version: 2,
                    duration_ms,
                    delay_ms,
                    repeat,
                    tracks,
                }
            }
        }
    }
}

pub(crate) struct Prepared {
    pub motion: Motion,
    pub warnings: Vec<String>,
    pub repairs: usize,
}

pub(crate) fn prepare(from: &str, to: &str, map: Option<&[usize]>) -> Result<Prepared, Error> {
    match Pair::repair(from, to, map) {
        Ok((pair, warnings)) => {
            // A successful classic repair operates on the whole icon pair.
            let repairs = usize::from(!warnings.is_empty() || Pair::parse(from, to).is_err());
            return Ok(Prepared {
                motion: Motion::Pair(pair),
                warnings,
                repairs,
            });
        }
        Err(e)
            if matches!(
                e.code,
                "STYLE_MISMATCH"
                    | "PATH_COUNT_MISMATCH"
                    | "SUBPATH_COUNT_MISMATCH"
                    | "UNSUPPORTED_SPLIT"
                    | "CLOSURE_MISMATCH"
            ) => {}
        Err(e) => return Err(e),
    }
    let correspond::Prepared {
        viewport,
        pairs,
        mut warnings,
    } = correspond::prepare(from, to, map)?;
    if pairs.len() > 128 {
        return Err(Error::unsupported(
            "MORPH_LIMIT",
            "Reduce the transition to 128 tracks or combine related outlines.",
        ));
    }
    let mut tracks = Vec::with_capacity(pairs.len());
    let mut painted = 0;
    let mut appearing = 0;
    let mut disappearing = 0;
    for (i, (a, b)) in pairs.into_iter().enumerate() {
        let key = |p: &Path, style: &Style, at: f64, pose: Pose| {
            let mut svg = header(viewport);
            write_path(&mut svg, &p.data.sample(&p.data, 0.), style);
            svg.push_str("/>\n</svg>\n");
            Keyframe {
                at,
                svg,
                pose,
                easing: None,
            }
        };
        let hidden = || Pose {
            opacity: 0.,
            ..Pose::default()
        };
        let keyframes = match (a, b) {
            (Some(a), Some(b)) => {
                painted += usize::from(a.style != b.style);
                let (base, start, end) =
                    styles(&a.style, &b.style).map_err(|e| e.at_path(i + 1))?;
                vec![key(&a, &base, 0., start), key(&b, &base, 1., end)]
            }
            (Some(a), None) => {
                disappearing += 1;
                vec![
                    key(&a, &a.style, 0., Pose::default()),
                    key(&a, &a.style, 1., hidden()),
                ]
            }
            (None, Some(b)) => {
                appearing += 1;
                vec![
                    key(&b, &b.style, 0., hidden()),
                    key(&b, &b.style, 1., Pose::default()),
                ]
            }
            (None, None) => {
                return Err(Error::invalid(
                    "INVALID_MORPH",
                    "A track needs at least one path.",
                ));
            }
        };
        tracks.push(Track {
            id: format!("path{}", i + 1),
            parent: None,
            clip_svg: None,
            mask: false,
            start_ms: 0,
            duration_ms: None,
            reverse: false,
            keyframes,
        });
    }
    if painted != 0 {
        warnings.push(format!("Animated paint on {painted} matched path(s)."));
    }
    if appearing + disappearing > 0 {
        warnings.push(format!("Faded {appearing} appearing and {disappearing} disappearing path(s). Inspect intermediate frames."));
    }
    Ok(Prepared {
        repairs: tracks.len(),
        motion: Motion::Layers(tracks),
        warnings,
    })
}

// An absent paint inherits the other endpoint's hue at zero alpha. This
// prevents a dark fringe when a stroke or fill is added to an icon.
fn channel(
    a: &Style,
    b: &Style,
    base: &mut Style,
    name: &'static str,
    alpha: &'static str,
    default: &str,
) -> Result<[(Option<String>, f64); 2], Error> {
    let extract = |style: &Style| -> (String, f64) {
        let value = style.get(name).map(String::as_str).unwrap_or(default);
        let opacity = numeric(style, alpha);
        match value {
            "none" => ("none".into(), 0.),
            // Normalization has already canonicalized RGB and RGBA to hex.
            v if v.starts_with('#') && v.len() == 9 => (
                v[..7].to_owned(),
                opacity * f64::from(u8::from_str_radix(&v[7..], 16).unwrap()) / 255.,
            ),
            v => (v.to_owned(), opacity),
        }
    };
    let (mut x, ax) = extract(a);
    let (mut y, ay) = extract(b);
    base.remove(alpha);
    if x == "none" && y == "none" {
        return Ok([(None, 1.), (None, 1.)]);
    }
    if x == "none" {
        x.clone_from(&y);
    }
    if y == "none" {
        y.clone_from(&x);
    }
    if x == y {
        base.insert(name, x);
        return Ok([(None, ax), (None, ay)]);
    }
    if x == "currentColor" || y == "currentColor" {
        return Err(Error::unsupported(
            "UNRESOLVED_COLOR",
            format!(
                "Set an explicit {name} color on both icons before interpolating currentColor."
            ),
        ));
    }
    base.remove(name);
    Ok([(Some(x), ax), (Some(y), ay)])
}

fn numeric(style: &Style, key: &str) -> f64 {
    style.get(key).and_then(|v| v.parse().ok()).unwrap_or(1.)
}

pub(super) fn styles(a: &Style, b: &Style) -> Result<(Style, Pose, Pose), Error> {
    if a == b {
        return Ok((a.clone(), Pose::default(), Pose::default()));
    }
    let mut base = a.clone();
    for key in [
        "fill-rule",
        "stroke-linecap",
        "stroke-linejoin",
        "stroke-miterlimit",
    ] {
        if a.get(key) == b.get(key) {
            continue;
        }
        let visible = |style: &Style| {
            if key == "fill-rule" {
                !style.get("fill").is_some_and(|v| v == "none")
            } else {
                style.contains_key("stroke")
            }
        };
        if visible(a) && visible(b) {
            return Err(Error::unsupported(
                "STYLE_MISMATCH",
                format!("Use the same {key} on both visible paints."),
            ));
        }
        if visible(b) {
            base.remove(key);
            if let Some(value) = b.get(key) {
                base.insert(key, value.clone());
            }
        }
    }
    let fills = channel(a, b, &mut base, "fill", "fill-opacity", "#000000")?;
    let strokes = channel(a, b, &mut base, "stroke", "stroke-opacity", "none")?;
    base.remove("opacity");
    let width_changes = a.get("stroke-width") != b.get("stroke-width");
    if width_changes {
        base.remove("stroke-width");
    }
    let pose = |s: &Style, i: usize| Pose {
        fill: fills[i].0.clone(),
        fill_opacity: fills[i].1,
        stroke: strokes[i].0.clone(),
        stroke_opacity: strokes[i].1,
        stroke_width: width_changes.then(|| numeric(s, "stroke-width")),
        opacity: numeric(s, "opacity"),
        ..Pose::default()
    };
    Ok((base, pose(a, 0), pose(b, 1)))
}
