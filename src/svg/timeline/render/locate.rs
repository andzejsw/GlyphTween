use super::{Motion, Pose, Timeline};
use kurbo::Affine;

impl Timeline {
    pub(crate) fn locate(
        &self,
        source: &serde_json::Value,
        id: &str,
        at: f64,
    ) -> Result<(crate::svg::Icon, Affine), crate::Error> {
        let tracks = source
            .get("tracks")
            .and_then(|v| v.as_array())
            .ok_or_else(|| crate::Error::invalid("INVALID_REQUEST", "missing tracks"))?;
        let find = |id: &str| {
            tracks
                .iter()
                .position(|t| t.get("id").and_then(|v| v.as_str()) == Some(id))
        };
        let idx = find(id).ok_or_else(|| {
            crate::Error::invalid(
                "INVALID_REQUEST",
                "Choose an existing track id in the project.",
            )
        })?;
        let mut cur = Some(idx);
        let mut transform = Affine::IDENTITY;
        while let Some(i) = cur {
            transform = local(&self.tracks[i], at) * transform;
            cur = tracks[i]
                .get("parent")
                .and_then(|v| v.as_str())
                .and_then(find);
        }
        if transform.as_coeffs().iter().any(|v| !v.is_finite()) {
            return Err(crate::Error::invalid(
                "INVALID_COORDINATE",
                "non-finite transform",
            ));
        }
        let motion = &self.tracks[idx];
        let main = motion.sample(at);
        let text = motion.intervals[main.interval].frame(main.fraction);
        let icon = crate::svg::Icon::normalize(&text, None, true)?;
        Ok((icon, transform))
    }
}

fn local(motion: &Motion, at: f64) -> Affine {
    let samples = motion.samples(Some(at), "", false);
    let get = |name: &str, f: fn(&Pose) -> f64| {
        let c = samples.component(name, f);
        (c.get)(&c.source.keys[0].pose)
    };
    Pose {
        translate: [
            get("translate_x", |p| p.translate[0]),
            get("translate_y", |p| p.translate[1]),
        ],
        scale: [
            get("scale_x", |p| p.scale[0]),
            get("scale_y", |p| p.scale[1]),
        ],
        pivot: [
            get("pivot_x", |p| p.pivot[0]),
            get("pivot_y", |p| p.pivot[1]),
        ],
        rotation: get("rotation", |p| p.rotation),
        ..Pose::default()
    }
    .affine()
}
