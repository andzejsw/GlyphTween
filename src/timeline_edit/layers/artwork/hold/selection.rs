pub(super) fn interval<T>(
    keys: &[T],
    time: impl Fn(&T) -> f64,
    same: impl Fn(&T, &T) -> bool,
    requested: Option<f64>,
) -> Option<(f64, f64)> {
    let mut trailing = None;
    let mut longest_internal = None;

    let mut i = 0;
    while i < keys.len() {
        let mut j = i + 1;
        while j < keys.len() && same(&keys[j - 1], &keys[j]) {
            j += 1;
        }

        if j - i > 1 {
            let hold_start = time(&keys[i]);
            let hold_end = time(&keys[j - 1]);
            let contains_requested =
                requested.is_none_or(|r| r.is_finite() && (hold_start..hold_end).contains(&r));

            if hold_start.is_finite()
                && hold_end.is_finite()
                && hold_start < hold_end
                && contains_requested
            {
                if j == keys.len() {
                    trailing = Some((hold_start, hold_end));
                } else if longest_internal.is_none_or(|(s, e)| hold_end - hold_start > e - s) {
                    longest_internal = Some((hold_start, hold_end));
                }
            }
        }

        i = j;
    }

    let (hold_start, hold_end, is_trailing) = if let Some((s, e)) = trailing {
        (s, e, true)
    } else {
        let (s, e) = longest_internal?;
        (s, e, false)
    };

    let start = requested.unwrap_or(hold_start);
    if !start.is_finite() {
        return None;
    }

    let outward_end = if is_trailing {
        1.0
    } else {
        start + (hold_end - start) * 0.5
    };

    ((is_trailing || outward_end < hold_end) && start < outward_end).then_some((start, outward_end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy)]
    struct Key {
        t: f64,
        glyph: char,
    }

    fn query(items: &[(f64, char)], requested: Option<f64>) -> Option<(f64, f64)> {
        let keys: Vec<Key> = items.iter().map(|&(t, glyph)| Key { t, glyph }).collect();
        interval(&keys, |k| k.t, |a, b| a.glyph == b.glyph, requested)
    }

    #[test]
    fn prefers_trailing_hold_over_longer_internal_hold() {
        let result = query(
            &[
                (0.0, 'A'),
                (0.25, 'A'),
                (0.5, 'B'),
                (0.625, 'B'),
                (0.75, 'B'),
                (0.875, 'C'),
                (1.0, 'C'),
            ],
            None,
        );
        assert_eq!(result, Some((0.875, 1.0)));
    }

    #[test]
    fn picks_longest_internal_hold_with_earliest_tie_break() {
        let result = query(
            &[
                (0.0, 'A'),
                (0.25, 'A'),
                (0.5, 'B'),
                (0.75, 'B'),
                (0.875, 'C'),
                (1.0, 'D'),
            ],
            None,
        );
        assert_eq!(result, Some((0.0, 0.125)));

        let longer_later = query(
            &[
                (0.0, 'A'),
                (0.125, 'A'),
                (0.25, 'B'),
                (0.625, 'B'),
                (1.0, 'C'),
            ],
            None,
        );
        assert_eq!(longer_later, Some((0.25, 0.4375)));
    }

    #[test]
    fn requested_start_restricts_holds_and_uses_remaining_hold_midpoint() {
        let keys = [
            (0.0, 'A'),
            (0.25, 'A'),
            (0.5, 'B'),
            (0.75, 'B'),
            (0.875, 'C'),
            (1.0, 'C'),
        ];

        assert_eq!(query(&keys, Some(0.125)), Some((0.125, 0.1875)));
        assert_eq!(query(&keys, Some(0.5)), Some((0.5, 0.625)));
        assert_eq!(query(&keys, Some(0.625)), Some((0.625, 0.6875)));
        assert_eq!(query(&keys, Some(0.875)), Some((0.875, 1.0)));
        assert_eq!(query(&keys, Some(0.9375)), Some((0.9375, 1.0)));
    }

    #[test]
    fn requested_start_must_be_before_hold_end() {
        let keys = [
            (0.0, 'A'),
            (0.25, 'A'),
            (0.5, 'B'),
            (0.75, 'B'),
            (0.875, 'C'),
            (1.0, 'C'),
        ];

        assert_eq!(query(&keys, Some(0.25)), None);
        assert_eq!(query(&keys, Some(0.75)), None);
        assert_eq!(query(&keys, Some(1.0)), None);
        assert_eq!(query(&keys, Some(-0.1)), None);
        assert_eq!(query(&keys, Some(0.4)), None);
        assert_eq!(query(&keys, Some(f64::NAN)), None);
    }

    #[test]
    fn trailing_hold_ends_at_one_even_if_last_key_is_earlier() {
        let result = query(&[(0.0, 'A'), (0.125, 'A'), (0.25, 'B'), (0.5, 'B')], None);
        assert_eq!(result, Some((0.25, 1.0)));
    }

    #[test]
    fn returns_none_without_a_usable_hold() {
        assert_eq!(query(&[], None), None);
        assert_eq!(query(&[(0.0, 'A')], None), None);
        assert_eq!(query(&[(0.0, 'A'), (0.5, 'B'), (1.0, 'C')], None), None);
        assert_eq!(query(&[(0.25, 'A'), (0.25, 'A')], None), None);
        assert_eq!(query(&[(f64::NAN, 'A'), (0.25, 'A')], None), None);
    }
}
