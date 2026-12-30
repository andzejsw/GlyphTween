//! Score an animation and optionally compare bounded, non-destructive repairs.
use crate::{
    Error, HELP, project,
    quality::{
        self, Source,
        key_samples::{self, Plan},
    },
    score,
    svg::{retry, timeline::Spec},
    usage,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use lexopt::prelude::*;
use resvg::tiny_skia::Pixmap;
use serde_json::{Value as Json, json};
use std::{io::Read, path::PathBuf};

const MAX_PNG: usize = 8 * 1024 * 1024;
fn bad_png() -> Error {
    Error::invalid(
        "INVALID_REFERENCE",
        "Provide a square PNG of 16 to 1024 pixels, at most 8 MiB. Use standard base64 in JSON.",
    )
}
pub fn reference(encoded: &str) -> Result<Pixmap, Error> {
    // Check IHDR before allowing the decoder to allocate the output buffer.
    if encoded.len() > MAX_PNG.div_ceil(3) * 4 {
        return Err(bad_png());
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| bad_png())?;
    if bytes.len() > MAX_PNG
        || bytes.len() < 33
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
    {
        return Err(bad_png());
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    if !(16..=1024).contains(&width) || bytes[16..20] != bytes[20..24] {
        return Err(bad_png());
    }
    Pixmap::decode_png(&bytes).map_err(|_| bad_png())
}

pub struct Settings {
    pub frames: u32,
    pub size: u32,
    pub allow_empty_ends: bool,
    pub key_aware: bool,
    pub reference: Option<Pixmap>,
    pub at: f64,
    pub retries: u32,
}

impl Settings {
    fn measure(&self, source: &Source, plan: &Plan) -> Result<score::Report, Error> {
        score::inspect(
            source,
            plan,
            self.size,
            self.allow_empty_ends,
            self.reference.as_ref().map(|p| (p, self.at)),
            None,
        )
    }

    pub fn run(
        &self,
        source: &Source,
        project: Option<&Json>,
        return_project: bool,
    ) -> Result<Json, Error> {
        if self.retries > 4 || ((self.retries > 0 || return_project) && project.is_none()) {
            return Err(Error::invalid(
                "INVALID_REQUEST",
                "Use a native project to request project output or up to four retries.",
            ));
        }
        let spec = if self.key_aware {
            Some(key_samples::spec(project)?)
        } else if self.retries > 0 {
            let spec: Spec =
                serde_json::from_str(&project::encode(project.unwrap())?).map_err(|_| {
                    Error::invalid(
                        "PROJECT_VERSION",
                        "Use migrate to create a version 2 project before retries.",
                    )
                })?;
            Some(spec)
        } else {
            None
        };
        // Every retry changes artwork only. Compare the exact same instants.
        let plan = if self.key_aware {
            Plan::keys(self.frames, self.size, spec.as_ref().unwrap())?
        } else {
            Plan::uniform(self.frames)
        };
        if self.retries > 0 {
            let n = spec
                .as_ref()
                .unwrap()
                .tracks
                .iter()
                .map(|t| t.keyframes.len())
                .sum::<usize>();
            let pixels = (plan.samples.len() as u64 + 1)
                * u64::from(self.size).pow(2)
                * u64::from(self.retries + 1);
            if n > 256 || pixels > 128 * 1024 * 1024 {
                return Err(Error::unsupported(
                    "RETRY_LIMIT",
                    "Use at most 256 keys across all tracks and reduce frames, retries or pixel size.",
                ));
            }
        }
        let mut best = self.measure(source, &plan)?;
        let original_score = best.score;
        let mut chosen = None;
        let mut selected = 0;
        let mut attempts = Vec::new();
        if let Some(original) = spec {
            for attempt in 1..=self.retries {
                if best.valid && best.reference_error.unwrap_or(0.) == 0. {
                    break;
                }
                let Some((candidate, method)) = retry::candidate(&original, attempt) else {
                    continue;
                };
                let Ok(timeline) = candidate.compile() else {
                    continue;
                };
                let Ok(report) =
                    self.measure(&Source::Project(project::Animation::Multi(timeline)), &plan)
                else {
                    continue;
                };
                let improves = report.better_than(&best);
                let safe = improves
                    && project::encode(&candidate).is_ok()
                    && same_artwork(&original, &candidate, self.size);
                let status = match (safe, improves) {
                    (true, _) => "improved",
                    (false, true) => "rejected",
                    _ => "no_gain",
                };
                attempts.push(json!({
                    "attempt":attempt, "method":method, "score":report.score, "status":status
                }));
                if safe {
                    best = report;
                    chosen = Some(candidate);
                    selected = attempt;
                }
            }
        }
        let mut result = json!(best);
        if self.retries > 0 {
            result["original_score"] = original_score.into();
            result["attempts"] = Json::Array(attempts);
            result["selected"] = selected.into();
            result["repaired"] = (selected != 0).into();
        }
        if return_project {
            result["project"] = match chosen {
                Some(spec) => json!(spec),
                None => project.unwrap().clone(),
            };
        }
        Ok(result)
    }
}

// Compare every changed key in isolation too. A good overall score must
// never hide a missing endpoint behind another opaque layer.
fn same_artwork(original: &Spec, candidate: &Spec, size: u32) -> bool {
    let size = size.clamp(128, 256);
    original.tracks.len() == candidate.tracks.len()
        && original.tracks.iter().zip(&candidate.tracks).all(|(a, b)| {
            a.keyframes.len() == b.keyframes.len()
                && a.keyframes.iter().zip(&b.keyframes).all(|(x, y)| {
                    if x.svg == y.svg {
                        return true;
                    }
                    let render =
                        |key| retry::artwork(key).and_then(|svg| quality::raster(&svg, size));
                    let (Ok((_, left)), Ok((_, right))) = (render(x), render(y)) else {
                        return false;
                    };
                    score::difference(&left, &right) <= 0.005
                })
        })
}

pub fn run(mut args: lexopt::Parser) -> Result<(), Error> {
    let mut request = json!({"command":"score"});
    let (mut file, mut out, mut reference) = (None, None, None);
    let (mut summary, mut force) = (false, false);
    while let Some(arg) = args.next()? {
        match arg {
            Value(s) if file.is_none() => file = Some(PathBuf::from(s)),
            Long("json") => (),
            Long("summary") if !summary => summary = true,
            Long("force") if !force => force = true,
            Long("allow-empty-ends") => request["allow_empty_ends"] = true.into(),
            Long("key-aware") if request.get("key_aware").is_none() => {
                request["key_aware"] = true.into()
            }
            Long(k @ ("frames" | "size" | "retries")) if request.get(k).is_none() => {
                let name = k.to_owned();
                request[name] = args.value()?.parse::<u32>()?.into();
            }
            Long("at") if request.get("at").is_none() => {
                request["at"] = args.value()?.parse::<f64>()?.into()
            }
            Long("reference") if reference.is_none() => {
                reference = Some(PathBuf::from(args.value()?))
            }
            Short('o') | Long("output") if out.is_none() => {
                out = Some(PathBuf::from(args.value()?))
            }
            Short('h') | Long("help") => {
                println!("{HELP}");
                return Ok(());
            }
            _ => return Err(arg.unexpected().into()),
        }
    }
    if force && out.is_none() || out.is_some() && request["retries"].as_u64().unwrap_or(0) == 0 {
        return Err(usage(
            "Use -o with --retries 1 to 4. Use --force only with -o.",
        ));
    }
    let file = file.ok_or_else(|| usage("Provide an SVG or project to score."))?;
    let data = project::asset(&file)?;
    if data.trim_start().starts_with('{') {
        request["project"] = serde_json::from_str(&data)
            .map_err(|e| Error::invalid("INVALID_PROJECT", e.to_string()))?;
    } else {
        request["svg"] = data.into();
    }
    if let Some(path) = reference {
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .and_then(|f| f.take(MAX_PNG as u64 + 1).read_to_end(&mut bytes))
            .map_err(|e| Error::file(&path, e))?;
        if bytes.len() > MAX_PNG {
            return Err(bad_png());
        }
        request["reference_png"] = STANDARD.encode(bytes).into();
    }
    let mut fields = vec![
        "score",
        "frames",
        "total_findings",
        "sampling",
        "reference_error",
        "original_score",
        "repaired",
        "selected",
    ];
    if !summary {
        fields.extend([
            "self_intersections",
            "clipped_frames",
            "unexpected_empty_frames",
            "findings",
            "attempts",
            "reference_at",
        ]);
    }
    if out.is_some() {
        fields.push("project");
    }
    request["fields"] = fields.into();
    let mut result = crate::execute(request)?;
    if let Some(dest) = out {
        let chosen = result.as_object_mut().unwrap().remove("project").unwrap();
        if result["repaired"] == true {
            project::write(&dest, &project::encode(&chosen)?, force)?;
            result["output"] = dest.to_string_lossy().into_owned().into();
        }
    }
    println!("{result}");
    Ok(())
}

#[test]
fn pose_paint_exposes_geometry_even_if_the_svg_alone_is_invisible() {
    let mut original: Spec = serde_json::from_str(include_str!("../docs/twist.json")).unwrap();
    let key = &mut original.tracks[0].keyframes[0];
    key.svg = key.svg.replace("#4f46e5", "none");
    key.pose.fill = Some("#abcdef".to_owned());
    let mut changed = original.clone();
    let key = &mut changed.tracks[0].keyframes[0];
    key.svg = key.svg.replace("M4 4", "M8 8");
    assert!(!same_artwork(&original, &changed, 64));
}
