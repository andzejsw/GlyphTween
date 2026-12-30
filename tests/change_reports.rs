use glyphtween::execute;
use serde_json::{Value, json};
const SVG: &str = r#"<svg viewBox="0 0 24 24"><path d="M0 0L24 0L12 24Z"/></svg>"#;
fn kf(at: i32) -> Value {
    json!({"at": at, "svg": SVG})
}
fn project() -> Value {
    let t = |id: &str| json!({"id": id, "keyframes": [kf(0), kf(1)]});
    json!({"version": 2, "duration_ms": 1000, "tracks": [t("a"), t("b"), t("c")]})
}
fn resp(changes: Value) -> Value {
    json!({"ok": true, "version": 1, "changes": changes})
}
fn call(ops: Value, dry_run: bool) -> Value {
    let mut req =
        json!({"command": "timeline", "project": project(), "ops": ops, "fields": ["changes"]});
    if dry_run {
        req["dry_run"] = json!(true);
    }
    let out = execute(req).unwrap();
    let obj = out.as_object().unwrap();
    assert_eq!(out["ok"].as_bool(), Some(true));
    assert_eq!(out["version"].as_i64(), Some(1));
    assert!(out["changes"].is_object());
    assert_eq!(obj.len(), if dry_run { 4 } else { 3 });
    if dry_run {
        assert_eq!(out["dry_run"], true);
    }
    assert!(!obj.contains_key("project"));
    out
}
fn run(ops: Value) -> Value {
    call(ops, false)
}

#[test]
fn reports_reorder_and_updates_in_new_order() {
    let out = run(json!([
        {"op": "reorder_track", "track": "b", "index": 1},
        {"op": "set_visibility", "track": "a", "visible": false},
        {"op": "set_visibility", "track": "b", "visible": false}
    ]));
    assert_eq!(
        out,
        resp(json!({"reordered": true, "updated": [
            {"track": "b", "fields": ["hidden"]},
            {"track": "a", "fields": ["hidden"]}
        ]}))
    );
}

#[test]
fn reports_added_and_removed_without_spurious_reorder() {
    let out = run(json!([
        {"op": "duplicate_track", "track": "a", "new_id": "d"},
        {"op": "remove_track", "track": "b"}
    ]));
    assert_eq!(out, resp(json!({"added": ["d"], "removed": ["b"]})));
    let removed = run(json!([{"op": "remove_track", "track": "a"}]));
    assert_eq!(removed, resp(json!({"removed": ["a"]})));
}

#[test]
fn reports_changed_components_only() {
    let vis = run(json!([{"op": "set_visibility", "track": "a", "visible": false}]));
    assert_eq!(
        vis,
        resp(json!({"updated": [{"track": "a", "fields": ["hidden"]}]}))
    );
    let keys = json!([{"at": 0, "value": 1}, {"at": 1, "value": 0.6}]);
    let out =
        run(json!([{"op": "set_channel", "track": "a", "property": "opacity", "keys": keys}]));
    let u = &out["changes"]["updated"][0];
    assert_eq!(u["track"], "a");
    assert_eq!(u["channels"], json!({"opacity": [1, 2]}));
    assert!(!u.as_object().unwrap().contains_key("fields"));
}

#[test]
fn reports_project_timing_without_updated_assertion() {
    let out = run(json!([{"op": "scale_time", "factor": 2}]));
    assert_eq!(out["changes"]["timing"], json!(["duration_ms"]));
}

#[test]
fn canceled_ops_net_empty_and_dry_run_is_clean() {
    let out = run(json!([
        {"op": "duplicate_track", "track": "a", "new_id": "d"},
        {"op": "remove_track", "track": "d"},
        {"op": "set_channel", "track": "a", "property": "opacity",
         "keys": [{"at": 0, "value": 1}, {"at": 1, "value": 0.6}]},
        {"op": "clear_channel", "track": "a", "property": "opacity"}
    ]));
    assert_eq!(out, resp(json!({})));
    let dry = call(
        json!([{"op": "set_visibility", "track": "a", "visible": false}]),
        true,
    );
    let s = dry.to_string();
    assert!(!s.contains("<svg") && !s.contains("M0 0"));
}
