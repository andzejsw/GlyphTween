use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

type Obj = Map<String, Value>;

fn obj(v: &Value) -> &Obj {
    v.as_object().expect("validated project object")
}

fn arr(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn id(t: &Value) -> &str {
    t["id"].as_str().expect("validated track id")
}

fn positions(tracks: &[Value]) -> BTreeMap<&str, usize> {
    tracks.iter().enumerate().map(|(i, t)| (id(t), i)).collect()
}

fn changed_fields<'a>(before: &'a Obj, after: &'a Obj, skip: &[&str]) -> Vec<&'a str> {
    let mut names: Vec<&str> = before
        .keys()
        .chain(after.keys())
        .map(String::as_str)
        .filter(|k| !skip.contains(k) && before.get(*k) != after.get(*k))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

fn changed_indices(a: &[Value], b: &[Value]) -> Vec<usize> {
    (0..a.len().max(b.len()))
        .filter(|&i| a.get(i) != b.get(i))
        .map(|i| i + 1)
        .collect()
}

fn channels(a: Option<&Value>, b: Option<&Value>) -> Map<String, Value> {
    let (a, b) = (a.and_then(Value::as_object), b.and_then(Value::as_object));
    let mut names: Vec<&str> = a
        .into_iter()
        .chain(b)
        .flat_map(|m| m.keys().map(String::as_str))
        .collect();
    names.sort_unstable();
    names.dedup();
    let mut out = Map::new();
    for name in names {
        let idx = changed_indices(
            arr(a.and_then(|m| m.get(name))),
            arr(b.and_then(|m| m.get(name))),
        );
        if !idx.is_empty() {
            out.insert(name.to_owned(), json!(idx));
        }
    }
    out
}

pub(crate) fn summarize(before: &Value, after: &Value) -> Value {
    let (before, after) = (obj(before), obj(after));
    let (bt, at) = (arr(before.get("tracks")), arr(after.get("tracks")));
    let (bpos, apos) = (positions(bt), positions(at));
    let added: Vec<&str> = at
        .iter()
        .map(id)
        .filter(|tid| !bpos.contains_key(*tid))
        .collect();
    let removed: Vec<&str> = bt
        .iter()
        .map(id)
        .filter(|tid| !apos.contains_key(*tid))
        .collect();
    let timing: Vec<&str> = ["duration_ms", "delay_ms", "loop"]
        .into_iter()
        .filter(|f| before.get(*f) != after.get(*f))
        .collect();
    let mut updated = Vec::new();
    let (mut reordered, mut prev) = (false, None);
    for track in at {
        let Some(&bi) = bpos.get(id(track)) else {
            continue;
        };
        if let Some(p) = prev {
            reordered |= bi < p;
        }
        prev = Some(bi);
        let old = &bt[bi];
        let fields = changed_fields(obj(old), obj(track), &["id", "keyframes", "channels"]);
        let keys = changed_indices(arr(old.get("keyframes")), arr(track.get("keyframes")));
        let ch = channels(old.get("channels"), track.get("channels"));
        if fields.is_empty() && keys.is_empty() && ch.is_empty() {
            continue;
        }
        let mut entry = Map::new();
        entry.insert("track".into(), json!(id(track)));
        if !fields.is_empty() {
            entry.insert("fields".into(), json!(fields));
        }
        if !keys.is_empty() {
            entry.insert("keys".into(), json!(keys));
        }
        if !ch.is_empty() {
            entry.insert("channels".into(), Value::Object(ch));
        }
        updated.push(Value::Object(entry));
    }
    let mut out = Map::new();
    if !added.is_empty() {
        out.insert("added".into(), json!(added));
    }
    if !removed.is_empty() {
        out.insert("removed".into(), json!(removed));
    }
    if reordered {
        out.insert("reordered".into(), json!(true));
    }
    let opacity = changed_indices(arr(before.get("opacity")), arr(after.get("opacity")));
    if !opacity.is_empty() {
        out.insert("opacity".into(), json!(opacity));
    }
    if !timing.is_empty() {
        out.insert("timing".into(), json!(timing));
    }
    if !updated.is_empty() {
        out.insert("updated".into(), Value::Array(updated));
    }
    Value::Object(out)
}
