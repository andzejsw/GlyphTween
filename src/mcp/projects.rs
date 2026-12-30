use crate::Error;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const MAX_ENTRIES: usize = 16;
const MAX_BYTES: usize = 16 * 1024 * 1024;
pub(super) const IDLE: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub(super) struct Projects {
    entries: Vec<Entry>,
    total: usize,
    next: u64,
}

struct Entry {
    id: String,
    revision: u64,
    data: Box<[u8]>,
    last_access: Instant,
}

impl Projects {
    fn expire(&mut self, now: Instant) {
        let mut freed = 0;
        self.entries.retain(|e| {
            if now.saturating_duration_since(e.last_access) >= IDLE {
                freed += e.data.len();
                false
            } else {
                true
            }
        });
        self.total -= freed;
    }

    fn touch(&mut self, id: &str) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.last_access = Instant::now();
        }
    }

    fn index(&self, id: &str, rev: u64) -> Result<usize, Error> {
        let index = self
            .entries
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(|| Error::invalid("UNKNOWN_PROJECT", "Unknown or expired project."))?;
        if self.entries[index].revision != rev {
            return Err(Error::invalid(
                "STALE_REVISION",
                "Use the latest project revision.",
            ));
        }
        Ok(index)
    }

    fn load(&self, id: &str, rev: u64) -> Result<Value, Error> {
        let entry = &self.entries[self.index(id, rev)?];
        serde_json::from_slice(&entry.data)
            .map_err(|e| Error::invalid("INVALID_PROJECT", e.to_string()))
    }

    fn get_project(&mut self, id: &str, rev: u64) -> Result<Value, Error> {
        let project = self.load(id, rev)?;
        self.touch(id);
        let mut result = json!({"ok":true,"version":1,"project_id":id,"revision":rev});
        result["project"] = project;
        Ok(result)
    }

    fn drop_project(&mut self, id: &str, rev: u64) -> Result<Value, Error> {
        let index = self.index(id, rev)?;
        self.total -= self.entries.swap_remove(index).data.len();
        Ok(json!({"ok":true,"version":1}))
    }

    fn insert_new(&mut self, data: Vec<u8>) -> Result<(String, u64), Error> {
        if self.entries.len() >= MAX_ENTRIES {
            return Err(Error::invalid(
                "PROJECT_LIMIT",
                "at most 16 projects can be stored",
            ));
        }
        let len = data.len();
        if len > MAX_BYTES || self.total > MAX_BYTES - len {
            return Err(Error::invalid(
                "PROJECT_LIMIT",
                "project storage limit exceeded",
            ));
        }
        self.next += 1;
        let id = format!("p{:x}", self.next);
        self.total += len;
        self.entries.push(Entry {
            id: id.clone(),
            revision: 1,
            data: data.into_boxed_slice(),
            last_access: Instant::now(),
        });
        Ok((id, 1))
    }

    fn replace(&mut self, id: &str, expected: u64, data: Vec<u8>) -> Result<u64, Error> {
        let index = self.index(id, expected)?;
        let entry = &mut self.entries[index];
        let base = self.total - entry.data.len();
        let len = data.len();
        if len > MAX_BYTES - base {
            return Err(Error::invalid(
                "PROJECT_LIMIT",
                "Project storage limit exceeded.",
            ));
        }
        entry.data = data.into_boxed_slice();
        entry.revision = expected + 1;
        entry.last_access = Instant::now();
        self.total = base + len;
        Ok(expected + 1)
    }

    #[cfg(test)]
    fn execute(&mut self, req: Value) -> Result<Value, Error> {
        self.execute_cached(req, crate::api::Cached::default())
    }

    pub(super) fn execute_cached(
        &mut self,
        mut req: Value,
        cached: crate::api::Cached<'_>,
    ) -> Result<Value, Error> {
        self.expire(Instant::now());
        let args = req
            .as_object_mut()
            .ok_or_else(|| invalid("Supply a request object."))?;
        let command = args
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let cmd = command.as_str();
        let management = matches!(cmd, "get_project" | "drop_project");
        let remember = match args.remove("remember") {
            None => false,
            Some(Value::Bool(b)) if !management => b,
            _ => return Err(invalid("Use remember on a project-producing command.")),
        };
        let reference = match (args.remove("project_id"), args.remove("revision")) {
            (None, None) if !management => None,
            (Some(Value::String(id)), Some(n)) if !remember && !args.contains_key("project") => {
                let rev = n
                    .as_u64()
                    .filter(|n| *n != 0)
                    .ok_or_else(|| invalid("Use a positive integer revision."))?;
                if management {
                    if args.len() != 1 {
                        return Err(invalid("Use only project_id and revision."));
                    }
                    return if cmd == "get_project" {
                        self.get_project(&id, rev)
                    } else {
                        self.drop_project(&id, rev)
                    };
                }
                args.insert("project".into(), self.load(&id, rev)?);
                Some((id, rev))
            }
            _ => {
                return Err(invalid(
                    "Supply project_id with revision, without project or remember.",
                ));
            }
        };
        let edit = match cmd {
            "timeline" => {
                args.get("dry_run") != Some(&Value::Bool(true))
                    && args.get("suggest") != Some(&Value::Bool(true))
            }
            "pipeline" => args.contains_key("ops"),
            _ => false,
        };
        if !remember && (reference.is_none() || !edit) {
            let result = crate::api::execute_cached(req, cached)?;
            if let Some((id, _)) = reference {
                self.touch(&id);
            }
            return Ok(result);
        }
        let defaults: &[&str] = match cmd {
            "describe" | "migrate" => &[],
            "animate" if args.contains_key("format") || args.contains_key("formats") => {
                &["warnings", "svg", "xml", "frames", "zip_base64", "outputs"]
            }
            "animate" | "import" => &["warnings"],
            "morph" if args.contains_key("format") || args.contains_key("formats") => &[
                "valid",
                "warnings",
                "repairs",
                "svg",
                "xml",
                "frames",
                "zip_base64",
                "outputs",
            ],
            "morph" => &["valid", "warnings", "repairs"],
            "pipeline" => &[
                "svg",
                "xml",
                "frames",
                "zip_base64",
                "validation",
                "preflight",
                "changes",
            ],
            "timeline" if edit => &["edits", "tracks", "changes"],
            _ => {
                return Err(invalid(
                    "Remember a project with describe, import, migrate, animate, morph, timeline or pipeline.",
                ));
            }
        };
        let mut keep = false;
        if !defaults.is_empty() {
            let fields = args.entry("fields").or_insert_with(|| json!(defaults));
            let list = fields
                .as_array_mut()
                .filter(|a| !a.is_empty())
                .ok_or_else(|| invalid("Choose a nonempty fields array."))?;
            keep = list.iter().any(|k| k == "project");
            if !keep {
                list.push("project".into());
            }
        }
        let input = if cmd == "describe" {
            Some(encode(&req["project"])?)
        } else {
            None
        };
        let mut result = crate::api::execute_cached(req, cached)?;
        if result["valid"] == false || result["compatible"] == false {
            if let Some((id, rev)) = reference {
                self.touch(&id);
                result["project_id"] = id.into();
                result["revision"] = rev.into();
            }
        } else {
            let data = match input {
                Some(bytes) => bytes,
                None => encode(
                    result
                        .get("project")
                        .ok_or_else(|| invalid("Missing output project."))?,
                )?,
            };
            let (id, rev) = if let Some((id, rev)) = reference {
                let updated = self.replace(&id, rev, data)?;
                (id, updated)
            } else {
                self.insert_new(data)?
            };
            result["project_id"] = id.into();
            result["revision"] = rev.into();
        }
        if !keep && cmd != "describe" {
            result
                .as_object_mut()
                .expect("operation result")
                .remove("project");
        }
        Ok(result)
    }
}

pub(super) fn invalid(hint: &str) -> Error {
    Error::invalid("INVALID_REQUEST", hint)
}
fn encode(v: &Value) -> Result<Vec<u8>, Error> {
    serde_json::to_vec(v).map_err(|e| Error::invalid("INVALID_PROJECT", e.to_string()))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn references_update_only_on_commit_and_never_cross_sessions() {
        let mut p = Projects::default();
        let data: Value = serde_json::from_str(include_str!("../../docs/two-tracks.json")).unwrap();
        let info = p
            .execute(json!({"command":"describe","project":data,"remember":true}))
            .unwrap();
        let id = &info["project_id"];
        assert_eq!(info["revision"], 1);
        let get = json!({"command":"get_project","project_id":id,"revision":1});
        assert_eq!(
            Projects::default().execute(get.clone()).unwrap_err().code,
            "UNKNOWN_PROJECT"
        );
        for bad in [
            json!({"command":"get_project","project_id":id}),
            json!({"command":"describe","revision":1}),
            json!({"command":"describe","project_id":id,"project":data,"revision":1}),
            json!({"command":"timeline","project_id":id,"revision":1,"ops":[]}),
            json!({"command":"drop_project","project_id":id,"revision":1,"bogus":true}),
            json!({"command":"timeline","project_id":id,"revision":1,"ops":[{"op":"scale_time","factor":2}],"fields":[]}),
        ] {
            assert!(p.execute(bad).is_err());
        }
        let ops = json!([{"op":"scale_time","factor":1.5}]);
        let mut edit =
            json!({"command":"timeline","project_id":id,"revision":1,"ops":ops,"dry_run":true});
        assert_eq!(p.execute(edit.clone()).unwrap()["dry_run"], true);
        let blocked=p.execute(json!({"command":"pipeline","project_id":id,"revision":1,"ops":ops,"format":"avd","fields":["xml"]})).unwrap();
        assert_eq!(blocked["compatible"], false);
        assert_eq!(blocked["revision"], 1);
        assert_eq!(
            blocked["preflight"]["diagnostic"]["code"],
            "UNSUPPORTED_ANDROID"
        );
        assert_eq!(p.execute(get.clone()).unwrap()["project"], data);
        edit["dry_run"] = false.into();
        let changed = p.execute(edit.clone()).unwrap();
        assert_eq!(changed["revision"], 2);
        assert!(changed.get("project").is_none());
        assert!(changed["changes"].is_object());
        assert_eq!(p.execute(edit).unwrap_err().code, "STALE_REVISION");
        let done=p.execute(json!({"command":"pipeline","project_id":id,"revision":2,"ops":ops,"fields":["project","svg"]})).unwrap();
        assert_eq!(done["revision"], 3);
        assert_eq!(done["project"]["duration_ms"], 2250);
        assert!(done["svg"].is_string());
    }

    #[test]
    fn remember_created_projects_without_inline_artifacts() {
        let mut p = Projects::default();
        for cmd in ["animate", "morph"] {
            let created = p
            .execute(
                json!({"command":cmd,"remember":true,"from":include_str!("../../examples/play.svg"),
                "to":include_str!("../../examples/pause.svg")}),
            )
            .unwrap();
            assert!(created.get("project").is_none() && created.get("svg").is_none());
            assert!(created["warnings"].is_array());
            let get = p
            .execute(
                json!({"command":"get_project","project_id":created["project_id"],"revision":1}),
            )
            .unwrap();
            let expected=crate::execute(json!({"command":cmd,"fields":["project"],
        "from":include_str!("../../examples/play.svg"),"to":include_str!("../../examples/pause.svg")})).unwrap();
            assert_eq!(get["project"], expected["project"]);
        }
    }

    fn project(n: u8) -> Vec<u8> {
        serde_json::to_vec(&json!({ "n": n })).unwrap()
    }

    #[test]
    fn entry_bound_is_atomic_and_ids_are_not_reused() {
        let mut p = Projects::default();
        let mut ids = Vec::new();
        for _ in 0..MAX_ENTRIES {
            ids.push(p.insert_new(b"{}".to_vec()).unwrap());
        }
        let next = p.next;
        assert!(p.insert_new(b"{}".to_vec()).is_err());
        assert_eq!(p.entries.len(), MAX_ENTRIES);
        assert_eq!(p.next, next);

        let first = ids[0].0.clone();
        p.drop_project(&first, 1).unwrap();
        let (id, rev) = p.insert_new(b"{}".to_vec()).unwrap();
        assert_eq!(rev, 1);
        assert_ne!(id, first);
        assert_eq!(p.entries.len(), MAX_ENTRIES);
    }

    #[test]
    fn byte_bound_is_atomic_for_insert_and_replace() {
        let mut p = Projects::default();
        let (id, rev) = p.insert_new(b"{}".to_vec()).unwrap();
        let before = p.entries[0].data.clone();
        p.total = MAX_BYTES;

        assert!(p.insert_new(b"{}".to_vec()).is_err());
        assert_eq!(p.entries.len(), 1);

        assert!(p.replace(&id, rev, project(1)).is_err());
        let entry = &p.entries[0];
        assert_eq!(entry.revision, rev);
        assert_eq!(entry.data, before);
        assert_eq!(p.total, MAX_BYTES);
    }

    #[test]
    fn expires_idle_projects_before_access() {
        let mut p = Projects::default();
        let (id, rev) = p.insert_new(project(2)).unwrap();
        p.expire(Instant::now() + IDLE);
        let err = p
            .execute(json!({"command":"get_project","project_id":id,"revision":rev}))
            .unwrap_err();
        assert_eq!(err.code, "UNKNOWN_PROJECT");
        assert_eq!(p.total, 0);
    }

    #[test]
    fn stale_revisions_error() {
        let mut p = Projects::default();
        let (id, rev) = p.insert_new(project(1)).unwrap();

        assert!(
            p.execute(json!({
                "command": "get_project",
                "project_id": id.clone(),
                "revision": rev + 1
            }))
            .is_err()
        );

        let got = p
            .execute(json!({
                "command": "get_project",
                "project_id": id.clone(),
                "revision": rev
            }))
            .unwrap();
        assert_eq!(got["project"]["n"], 1);

        let new_rev = p.replace(&id, rev, project(2)).unwrap();
        assert!(
            p.execute(json!({
                "command": "get_project",
                "project_id": id.clone(),
                "revision": rev
            }))
            .is_err()
        );
        assert!(
            p.execute(json!({
                "command": "drop_project",
                "project_id": id.clone(),
                "revision": rev
            }))
            .is_err()
        );
        assert_eq!(p.entries.len(), 1);

        let got = p
            .execute(json!({
                "command": "get_project",
                "project_id": id.clone(),
                "revision": new_rev
            }))
            .unwrap();
        assert_eq!(got["project"]["n"], 2);

        assert_eq!(
            p.execute(json!({
                "command": "drop_project",
                "project_id": id.clone(),
                "revision": new_rev
            }))
            .unwrap(),
            json!({"ok":true,"version":1})
        );
        assert!(
            p.execute(json!({
                "command": "get_project",
                "project_id": id.clone(),
                "revision": new_rev
            }))
            .is_err()
        );
        assert_eq!(p.total, 0);
    }
}
