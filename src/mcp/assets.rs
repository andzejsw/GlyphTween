//! Immutable artwork and its normalized cubic geometry, scoped to one stdio session.
use super::projects::{IDLE, invalid};
use crate::{Error, api::Cached, svg::Icon};
use serde_json::{Map, Value, json};
use std::cell::Cell;
use std::time::Instant;

const MAX_ASSETS: usize = 32;
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Assets {
    pairs: crate::svg::PairCache,
    entries: Vec<Entry>,
    total: usize,
    next: u64,
}

struct Entry {
    id: String,
    svg: String,
    icon: Icon,
    bytes: usize,
    last_access: Cell<Instant>,
}

fn vector_artwork(input: &str) -> Result<(String, Vec<String>), Error> {
    let (spec, warnings) = crate::import::convert(input)?;
    let frame = spec.compile()?.frame(0.);
    // The imported project includes transparent parent tracks. They must not
    // become extra paths during matching. Only strip generated container paths.
    let doc = crate::svg::xml(&frame)?;
    let mut svg = String::with_capacity(frame.len());
    let mut start = 0;
    for node in doc
        .descendants()
        .filter(|n| crate::android::placeholder(*n))
    {
        let span = node.range();
        svg.push_str(&frame[start..span.start]);
        start = span.end;
    }
    svg.push_str(&frame[start..]);
    Ok((svg, warnings))
}

fn unknown() -> Error {
    Error::invalid("UNKNOWN_ASSET", "unknown or expired asset")
}
fn limit() -> Error {
    Error::invalid("ASSET_LIMIT", "asset limit exceeded")
}

impl Assets {
    fn expire(&mut self, now: Instant) {
        let mut freed = 0usize;
        self.entries.retain(|e| {
            let dead = now.saturating_duration_since(e.last_access.get()) >= IDLE;
            if dead {
                freed = freed.saturating_add(e.bytes);
            }
            !dead
        });
        self.total = self.total.saturating_sub(freed);
    }

    fn get(&self, id: &str, now: Instant) -> Result<&Entry, Error> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(unknown)?;
        entry.last_access.set(now);
        Ok(entry)
    }

    pub(super) fn manage(&mut self, req: &Value) -> Result<Value, Error> {
        let now = Instant::now();
        self.expire(now);
        let obj = req
            .as_object()
            .ok_or_else(|| invalid("request must be an object"))?;
        let command = obj
            .get("command")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("command must be a string"))?;
        match command {
            "store_asset" => self.store(obj, now),
            "drop_asset" => self.drop_asset(obj),
            _ => Err(invalid("unsupported asset command")),
        }
    }

    fn store(&mut self, obj: &Map<String, Value>, now: Instant) -> Result<Value, Error> {
        for key in obj.keys() {
            if !matches!(key.as_str(), "command" | "svg" | "source") {
                return Err(invalid("unknown field"));
            }
        }
        let (input, is_source) = match (obj.get("svg"), obj.get("source")) {
            (Some(Value::String(s)), None) => (s.as_str(), false),
            (None, Some(Value::String(s))) => (s.as_str(), true),
            _ => {
                return Err(invalid(
                    "store_asset requires exactly one string svg or source",
                ));
            }
        };
        if self.entries.len() >= MAX_ASSETS {
            return Err(limit());
        }
        let (svg, warnings) = if is_source {
            let parsed = crate::svg::xml(input)?;
            if parsed.root_element().has_tag_name("svg") {
                (input.to_owned(), Vec::new())
            } else {
                vector_artwork(input)?
            }
        } else {
            (input.to_owned(), Vec::new())
        };
        let icon = Icon::normalize(&svg, None, true)?;
        let bytes = svg
            .len()
            .checked_add(icon.render().len())
            .ok_or_else(limit)?;
        let total = self.total.checked_add(bytes).ok_or_else(limit)?;
        if total > MAX_BYTES {
            return Err(limit());
        }
        let next = self.next.checked_add(1).ok_or_else(limit)?;
        let id = format!("a{next}");
        self.next = next;
        self.total = total;
        self.entries.push(Entry {
            id: id.clone(),
            svg,
            icon,
            bytes,
            last_access: Cell::new(now),
        });
        Ok(json!({"ok": true, "version": 1, "asset_id": id, "warnings": warnings}))
    }

    fn drop_asset(&mut self, obj: &Map<String, Value>) -> Result<Value, Error> {
        for key in obj.keys() {
            if !matches!(key.as_str(), "command" | "asset_id") {
                return Err(invalid("unknown field"));
            }
        }
        let id = obj
            .get("asset_id")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("asset_id must be a string"))?;
        let pos = self
            .entries
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(unknown)?;
        let entry = self.entries.remove(pos);
        self.total = self.total.saturating_sub(entry.bytes);
        Ok(json!({"ok": true, "version": 1}))
    }

    pub(super) fn resolve<'a>(&'a mut self, req: &mut Value) -> Result<Cached<'a>, Error> {
        let now = Instant::now();
        self.expire(now);
        let obj = req
            .as_object_mut()
            .ok_or_else(|| invalid("Supply a request object."))?;
        let mut resolve = |key: &str, field: &str| -> Result<Option<&'a Icon>, Error> {
            let Some(id) = obj.remove(key) else {
                return Ok(None);
            };
            if obj.contains_key(field) {
                return Err(invalid(
                    "Use an asset reference or inline artwork, never both.",
                ));
            }
            let entry = self.get(
                id.as_str()
                    .ok_or_else(|| invalid("Use a string asset ID."))?,
                now,
            )?;
            obj.insert(field.into(), Value::String(entry.svg.clone()));
            Ok(Some(&entry.icon))
        };
        Ok(Cached {
            pairs: Some(&self.pairs),
            from: resolve("from_id", "from")?,
            to: resolve("to_id", "to")?,
            svg: resolve("asset_id", "svg")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::Session;
    const A: &str = include_str!("../../examples/play.svg");
    const B: &str = include_str!("../../examples/pause.svg");

    fn call(s: &mut Session, r: Value) -> Value {
        let out = s.call(r).unwrap();
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn assets_are_immutable_session_local_and_match_inline_input() {
        let mut s = Session::new(true);
        let a = call(&mut s, json!({"command":"store_asset","svg":A}))["asset_id"].take();
        let other = B.replace("24 24", "36 36");
        let b = call(&mut s, json!({"command":"store_asset","source":other}))["asset_id"].take();
        for (from, to, x, y) in [(&a, &b, A, other.as_str()), (&b, &a, other.as_str(), A)] {
            let inline =
                crate::execute(json!({"command":"morph","from":x,"to":y,"format":"avd"})).unwrap();
            let req = json!({"command":"morph","from_id":from,"to_id":to,"format":"avd"});
            assert_eq!(call(&mut s, req.clone()), inline);
            assert_eq!(call(&mut s, req), inline);
        }
        let query = json!({"command":"measure","asset_id":a});
        assert_eq!(
            call(&mut s, query.clone()),
            crate::execute(json!({"command":"measure","svg":A})).unwrap()
        );
        assert_eq!(
            Session::new(true).call(query.clone()).unwrap_err().code,
            "UNKNOWN_ASSET"
        );
        assert!(Session::new(false).call(query.clone()).is_err());
        call(&mut s, json!({"command":"drop_asset","asset_id":a}));
        assert_eq!(s.call(query).unwrap_err().code, "UNKNOWN_ASSET");
    }

    #[test]
    fn explicit_outputs_and_project_handles_work_together() {
        let mut s = Session::new(true);
        let android = call(
            &mut s,
            json!({"command":"store_asset","source":include_str!("../../examples/needle.xml")}),
        );
        assert_eq!(
            call(
                &mut s,
                json!({"command":"inspect","asset_id":android["asset_id"]})
            )["paths"],
            3
        );
        let a = call(&mut s, json!({"command":"store_asset","svg":A}))["asset_id"].take();
        let b = call(&mut s, json!({"command":"store_asset","svg":B}))["asset_id"].take();
        let mut req = json!({"command":"morph","from_id":a,"to_id":b,"remember":true,"formats":["svg","avd"]});
        let response = call(&mut s, req.clone());
        assert!(response["outputs"]["avd"].is_string());
        assert!(response.get("project").is_none());
        let export = call(
            &mut s,
            json!({"command":"export","project_id":response["project_id"],
            "revision":1,"formats":["avd","svg"]}),
        );
        assert_eq!(export["outputs"], response["outputs"]);
        req["summary"] = true.into();
        let short = call(&mut s, req);
        assert!(short["project_id"].is_string());
        assert!(short.get("outputs").is_none());
        assert_eq!(short["valid"], true);
        for bad in [
            json!({"command":"morph","from_id":a,"from":A,"to":B}),
            json!({"command":"store_asset","source":B,"svg":A}),
            json!({"command":"store_asset","svg":A,"extra":false}),
            json!({"command":"inspect","asset_id":a,"svg":A}),
            json!({"command":"morph","from_id":false,"to_id":b}),
            json!({"command":"drop_asset","asset_id":a,"project_id":"p1"}),
        ] {
            assert_eq!(s.call(bad).unwrap_err().code, "INVALID_REQUEST");
        }
        assert_eq!(
            call(&mut s, json!({"command":"inspect","asset_id":a}))["paths"],
            1
        );
    }

    #[test]
    fn storage_is_bounded_and_expires_without_recycling_handles() {
        let mut assets = Assets::default();
        let req = json!({"command":"store_asset","svg":A});
        assert!(
            assets
                .manage(&json!({"command":"store_asset","svg":"malformed"}))
                .is_err()
        );
        for _ in 0..MAX_ASSETS {
            assets.manage(&req).unwrap();
        }
        assert_eq!(assets.manage(&req).unwrap_err().code, "ASSET_LIMIT");
        assets.expire(Instant::now() + IDLE);
        assert_eq!(assets.total, 0);
        assert_ne!(assets.manage(&req).unwrap()["asset_id"], "a1");
        assert!(assets.resolve(&mut json!({"from_id":"a1"})).is_err());
    }
}
