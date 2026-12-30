#[derive(Default, Clone)]
pub(crate) struct NativeTiming {
    remaining: super::Approximations,
    spans: Vec<(usize, usize, &'static str)>,
}

impl NativeTiming {
    pub(crate) fn has_presets(&self) -> bool {
        !self.spans.is_empty()
    }

    pub(crate) fn interval(
        &mut self,
        name: &str,
        reverse: bool,
        index: usize,
        pieces: &[super::segments::Segment],
    ) {
        if name == "linear" {
            return;
        }
        let (name, reverse) = match name
            .trim()
            .strip_prefix("reversed(")
            .and_then(|s| s.strip_suffix(')'))
        {
            Some(inner) => (inner.trim(), !reverse),
            None => (name.trim(), reverse),
        };
        let before = self.spans.len();
        self.record(name, reverse, index, pieces.len());
        if self.spans.len() == before {
            for piece in pieces {
                self.remaining.include(piece.approximations);
            }
        }
    }

    pub(crate) fn for_format(
        &self,
        format: &str,
        original: super::Approximations,
    ) -> super::Approximations {
        if format == "avd" {
            self.remaining
        } else {
            original
        }
    }

    fn record(&mut self, name: &str, reverse: bool, index: usize, len: usize) {
        if len == 0 {
            return;
        }
        let Some(preset) = preset_for(name, reverse) else {
            return;
        };
        self.spans.push((index, len, preset));
    }

    pub(crate) fn compact(&self, times: &mut Vec<f64>, splines: &mut Vec<String>) {
        for &(index, len, preset) in self.spans.iter().rev() {
            let end = index + len;
            times.drain(index + 1..end);
            splines[index] = preset.to_owned();
            splines.drain(index + 1..end);
        }
    }
}

pub(crate) fn whitelisted(s: &str) -> bool {
    matches!(
        s,
        "@android:anim/accelerate_decelerate_interpolator"
            | "@android:anim/bounce_interpolator"
            | "@android:anim/accelerate_interpolator"
            | "@android:anim/decelerate_interpolator"
            | "@android:interpolator/fast_out_slow_in"
            | "@android:interpolator/fast_out_linear_in"
            | "@android:interpolator/linear_out_slow_in"
    )
}

fn preset_for(name: &str, reverse: bool) -> Option<&'static str> {
    match name {
        "accelerate-decelerate" => Some("@android:anim/accelerate_decelerate_interpolator"),
        "bounce" if !reverse => Some("@android:anim/bounce_interpolator"),
        "accelerate" => Some(if reverse {
            "@android:anim/decelerate_interpolator"
        } else {
            "@android:anim/accelerate_interpolator"
        }),
        "decelerate" => Some(if reverse {
            "@android:anim/accelerate_interpolator"
        } else {
            "@android:anim/decelerate_interpolator"
        }),
        "fast-out-slow-in" if !reverse => Some("@android:interpolator/fast_out_slow_in"),
        "fast-out-linear-in" if !reverse => Some("@android:interpolator/fast_out_linear_in"),
        "linear-out-slow-in" if !reverse => Some("@android:interpolator/linear_out_slow_in"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_only_mapped_presets_with_direction() {
        let mut timing = NativeTiming::default();

        timing.record("accelerate-decelerate", true, 0, 2);
        timing.record("bounce", true, 2, 1);
        timing.record("bounce", false, 3, 1);
        timing.record("accelerate", false, 4, 1);
        timing.record("accelerate", true, 5, 1);
        timing.record("decelerate", false, 6, 1);
        timing.record("decelerate", true, 7, 1);
        timing.record("fast-out-slow-in", false, 8, 1);
        timing.record("fast-out-linear-in", false, 9, 1);
        timing.record("linear-out-slow-in", false, 10, 1);
        timing.record("fast-out-slow-in", true, 11, 1);
        timing.record("linear", false, 12, 1);
        timing.record("bounce", false, 13, 0);

        assert_eq!(
            timing.spans.as_slice(),
            &[
                (0, 2, "@android:anim/accelerate_decelerate_interpolator"),
                (3, 1, "@android:anim/bounce_interpolator"),
                (4, 1, "@android:anim/accelerate_interpolator"),
                (5, 1, "@android:anim/decelerate_interpolator"),
                (6, 1, "@android:anim/decelerate_interpolator"),
                (7, 1, "@android:anim/accelerate_interpolator"),
                (8, 1, "@android:interpolator/fast_out_slow_in"),
                (9, 1, "@android:interpolator/fast_out_linear_in"),
                (10, 1, "@android:interpolator/linear_out_slow_in"),
            ]
        );
    }

    #[test]
    fn compact_collapses_spans_in_reverse_order() {
        let mut timing = NativeTiming::default();
        timing.record("accelerate", false, 1, 2);
        timing.record("bounce", false, 4, 3);

        let mut times = vec![0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875];
        let mut splines = vec![
            "s0".to_owned(),
            "s1".to_owned(),
            "s2".to_owned(),
            "s3".to_owned(),
            "s4".to_owned(),
            "s5".to_owned(),
            "s6".to_owned(),
        ];

        timing.compact(&mut times, &mut splines);

        assert!(times.iter().copied().eq([0.0, 0.125, 0.375, 0.5, 0.875]));
        assert_eq!(
            splines,
            vec![
                "s0".to_owned(),
                "@android:anim/accelerate_interpolator".to_owned(),
                "s3".to_owned(),
                "@android:anim/bounce_interpolator".to_owned(),
            ]
        );
    }

    #[test]
    fn whitelists_only_supported_resources() {
        assert!(whitelisted("@android:anim/accelerate_interpolator"));
        assert!(whitelisted("@android:interpolator/fast_out_linear_in"));
        assert!(!whitelisted("@android:anim/linear_interpolator"));
        assert!(!whitelisted("bounce"));
    }
}
