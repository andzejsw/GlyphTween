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
    Layers {
        tracks: Vec<Track>,
        generated_fades: bool,
    },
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
            Self::Layers {
                mut tracks,
                generated_fades,
            } => {
                for track in &mut tracks {
                    track.reverse = reverse;
                    for key in track.keyframes.iter_mut().rev().skip(1) {
                        key.easing.clone_from(&easing);
                    }
                }
                Spec {
                    generated_fades,
                    opacity: None,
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
mod harmonize;
mod states;
pub(crate) use harmonize::harmonize;
impl Prepared {
    pub(crate) fn require_fidelity(self, strict: bool) -> Result<Self, Error> {
        if strict
            && matches!(
                self.motion,
                Motion::Layers {
                    generated_fades: true,
                    ..
                }
            )
        {
            return Err(Error::unsupported(
                "FIDELITY_LOSS",
                "Automatic correspondence needs a fade. Match path counts and contours or allow fades.",
            ));
        }
        Ok(self)
    }
}
pub(crate) use states::many;

/// Cubic geometry for the exact SVG inputs resolved by the current session.
#[derive(Default, Clone, Copy)]
pub(crate) struct Cached<'a> {
    pub pairs: Option<&'a super::PairCache>,
    pub from: Option<&'a super::Icon>,
    pub to: Option<&'a super::Icon>,
    pub svg: Option<&'a super::Icon>,
}

pub(crate) fn prepare(
    from: &str,
    to: &str,
    map: Option<&[usize]>,
    guide: &super::Guidance,
) -> Result<Prepared, Error> {
    prepare_cached(from, to, map, guide, Cached::default())
}

pub(crate) fn prepare_cached(
    from: &str,
    to: &str,
    map: Option<&[usize]>,
    guide: &super::Guidance,
    cached: Cached<'_>,
) -> Result<Prepared, Error> {
    match Pair::repair_cached(from, to, map, guide, cached) {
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
    } = correspond::guided(from, to, map, guide)?;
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
            channels: Default::default(),
            hidden: false,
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
        motion: Motion::Layers {
            tracks,
            generated_fades: appearing + disappearing > 0,
        },
        warnings,
    })
}

// An absent paint inherits the other endpoint's hue at zero alpha. This
// prevents a dark fringe when a stroke or fill is added to an icon.
fn channel(
    styles: &[&Style],
    poses: &mut [Pose],
    base: &mut Style,
    name: &'static str,
    alpha: &'static str,
    default: &str,
) -> Result<(), Error> {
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
    let colors: Vec<_> = styles.iter().map(|s| extract(s)).collect();
    base.remove(alpha);
    let Some((first, _)) = colors.iter().find(|(h, _)| h != "none") else {
        return Ok(());
    };
    let varying = colors.iter().any(|(h, _)| h != "none" && h != first);
    if varying {
        if colors.iter().any(|(h, _)| h == "currentColor") {
            return Err(Error::unsupported(
                "UNRESOLVED_COLOR",
                format!(
                    "Set an explicit {name} color on each icon before interpolating currentColor."
                ),
            ));
        }
        base.remove(name);
    } else {
        base.insert(name, first.clone());
    }
    for (i, (h, a)) in colors.iter().enumerate() {
        let hue = varying.then(|| {
            if h != "none" {
                return h.clone();
            }
            colors
                .iter()
                .enumerate()
                .filter(|(_, c)| c.0 != "none")
                .min_by_key(|(j, _)| i.abs_diff(*j))
                .unwrap()
                .1
                .0
                .clone()
        });
        if name == "fill" {
            poses[i].fill = hue;
            poses[i].fill_opacity = *a;
        } else {
            poses[i].stroke = hue;
            poses[i].stroke_opacity = *a;
        }
    }
    Ok(())
}

fn numeric(style: &Style, key: &str) -> f64 {
    style.get(key).and_then(|v| v.parse().ok()).unwrap_or(1.)
}

fn paints(styles: &[&Style]) -> Result<(Style, Vec<Pose>), Error> {
    let a = styles[0];
    let mut poses = vec![Pose::default(); styles.len()];
    let mut base = a.clone();
    if styles.iter().all(|s| *s == a) {
        return Ok((base, poses));
    }
    for key in [
        "fill-rule",
        "stroke-linecap",
        "stroke-linejoin",
        "stroke-miterlimit",
    ] {
        let mut visible = styles.iter().filter(|s| {
            if key == "fill-rule" {
                !s.get("fill").is_some_and(|v| v == "none")
            } else {
                s.contains_key("stroke")
            }
        });
        if let Some(first) = visible.next() {
            if visible.any(|s| s.get(key) != first.get(key)) {
                return Err(Error::unsupported(
                    "STYLE_MISMATCH",
                    format!("Use the same {key} on all visible paints."),
                ));
            }
            base.remove(key);
            if let Some(value) = first.get(key) {
                base.insert(key, value.clone());
            }
        }
    }
    channel(
        styles,
        &mut poses,
        &mut base,
        "fill",
        "fill-opacity",
        "#000000",
    )?;
    channel(
        styles,
        &mut poses,
        &mut base,
        "stroke",
        "stroke-opacity",
        "none",
    )?;
    base.remove("opacity");
    let width_changes = styles
        .iter()
        .any(|s| s.get("stroke-width") != a.get("stroke-width"));
    if width_changes {
        base.remove("stroke-width");
    }
    for (pose, s) in poses.iter_mut().zip(styles) {
        pose.stroke_width = width_changes.then(|| numeric(s, "stroke-width"));
        pose.opacity = numeric(s, "opacity");
    }
    Ok((base, poses))
}

pub(super) fn styles(a: &Style, b: &Style) -> Result<(Style, Pose, Pose), Error> {
    let (base, mut poses) = paints(&[a, b])?;
    let end = poses.pop().unwrap();
    Ok((base, poses.pop().unwrap(), end))
}
