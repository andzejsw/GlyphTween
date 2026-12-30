//! Change individual authored keys without rebuilding unrelated channels.
use super::{Budget, Error, Value, channel, index, invalid, property_name};
use serde::Deserialize;

pub(super) fn edit(track: &mut Value, data: &Value, budget: &mut Budget) -> Result<(), Error> {
    let name = property_name(data)?;
    let keys = track
        .get_mut("channels")
        .and_then(|v| v.get_mut(name))
        .and_then(Value::as_array_mut)
        .ok_or_else(|| invalid("Choose an existing channel or create it with set_channel."))?;
    if !keys.iter().all(Value::is_object) {
        return Err(invalid("Use named channel keys with at and value."));
    }
    if data["op"] == "remove_channel_key" {
        let i = index(&data["index"], keys.len())?;
        if i == 0 || i + 1 == keys.len() {
            return Err(invalid(
                "Keep the keys at 0 and 1, or clear the whole channel.",
            ));
        }
        keys.remove(i);
    } else {
        let i = if data["op"] == "insert_channel_key" {
            if keys.len() >= 256 {
                return Err(invalid("Use at most 256 keys per channel."));
            }
            let at = data["at"]
                .as_f64()
                .ok_or_else(|| invalid("Provide a numeric key time."))?;
            let i = keys.partition_point(|k| super::time(k) < at);
            keys.insert(i, serde_json::json!({}));
            i
        } else {
            index(&data["index"], keys.len())?
        };
        let key = keys[i]
            .as_object_mut()
            .ok_or_else(|| invalid("Use named channel keys."))?;
        for field in ["at", "value", "easing"] {
            if let Some(v) = data.get(field) {
                if field == "easing" && v.is_null() {
                    key.remove("easing");
                } else {
                    key.insert(field.into(), budget.copy(v)?);
                }
            }
        }
    }
    let mut typed_keys = Vec::with_capacity(keys.len());
    for (position, key) in keys.iter().enumerate() {
        let typed = channel::Key::deserialize(key).map_err(|error| {
            invalid(&format!(
                "Track {}, channel {name}, key {}: {error}",
                data["track"],
                position + 1
            ))
        })?;
        typed_keys.push(typed);
    }
    channel::validate(name, &typed_keys).map_err(|mut err| {
        err.hint = format!("Track {}, channel {name}: {}", data["track"], err.hint);
        err
    })
}
