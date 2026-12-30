use super::{Budget, Error, Value, invalid};
use std::ops::RangeInclusive;

pub(super) fn span(
    keys: &[Value],
    index: usize,
    data: &Value,
) -> Result<RangeInclusive<usize>, Error> {
    match data.get("linked") {
        None | Some(Value::Bool(false)) => Ok(index..=index),
        Some(Value::Bool(true)) => {
            let Some(svg) = keys[index].get("svg").and_then(Value::as_str) else {
                return Ok(index..=index);
            };
            let mut start = index;
            while start > 0 && keys[start - 1].get("svg").and_then(Value::as_str) == Some(svg) {
                start -= 1;
            }
            let mut end = index;
            while end + 1 < keys.len()
                && keys[end + 1].get("svg").and_then(Value::as_str) == Some(svg)
            {
                end += 1;
            }
            Ok(start..=end)
        }
        Some(_) => Err(invalid("linked must be a boolean")),
    }
}

pub(super) fn propagate(
    keys: &mut [Value],
    index: usize,
    range: RangeInclusive<usize>,
    budget: &mut Budget,
) -> Result<(), Error> {
    for i in range {
        if i == index {
            continue;
        }
        keys[i]["svg"] = budget.copy(&keys[index]["svg"])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn span_expands_only_contiguous_matching_svg() {
        let keys = vec![
            json!({"svg": "a", "pose": 1}),
            json!({"svg": "b", "pose": 2}),
            json!({"svg": "b", "pose": 3, "easing": "linear"}),
            json!({"svg": "b", "pose": 4, "hold": true}),
            json!({"svg": "c", "pose": 5}),
        ];
        assert_eq!(span(&keys, 2, &json!({"linked": true})).unwrap(), 1..=3);
        assert_eq!(span(&keys, 0, &json!({})).unwrap(), 0..=0);
        assert_eq!(span(&keys, 4, &json!({"linked": false})).unwrap(), 4..=4);
        assert!(span(&keys, 0, &json!({"linked": "yes"})).is_err());
    }

    #[test]
    fn propagate_updates_only_svg_in_range() {
        let mut keys = vec![
            json!({"svg": "edited", "pose": 1}),
            json!({"svg": "old", "pose": 2, "easing": "linear"}),
            json!({"svg": "old", "pose": 3, "hold": true}),
            json!({"svg": "other", "pose": 4}),
        ];
        let mut budget = Budget(1 << 20);
        propagate(&mut keys, 0, 0..=2, &mut budget).unwrap();

        assert_eq!(keys[0], json!({"svg": "edited", "pose": 1}));
        assert_eq!(
            keys[1],
            json!({"svg": "edited", "pose": 2, "easing": "linear"})
        );
        assert_eq!(keys[2], json!({"svg": "edited", "pose": 3, "hold": true}));
        assert_eq!(keys[3], json!({"svg": "other", "pose": 4}));
    }
}
