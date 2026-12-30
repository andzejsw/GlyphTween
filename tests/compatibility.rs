use glyphtween::{error_report, execute};
use serde_json::{Value, json};

const SVG1: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M0 0 L10 0 L5 10 Z"/></svg>"#;
const SVG2: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M0 0 L20 0 L10 20 Z"/></svg>"#;

fn v1_project() -> Value {
    json!({"version": 1, "duration_ms": 300, "from": SVG1, "to": SVG2})
}

fn v2_fixture() -> Value {
    json!({
        "version": 2,
        "duration_ms": 300,
        "tracks": [{
            "id": "mark",
            "keyframes": [
                {"at": 0, "svg": SVG1},
                {"at": 1, "svg": SVG2}
            ]
        }]
    })
}

fn frame(project: Value) -> String {
    execute(json!({"command":"frame","project":project,"at":0.5})).unwrap()["svg"]
        .as_str()
        .expect("frame svg")
        .to_owned()
}

fn measure(svg: &str) -> Value {
    let bounds = execute(json!({"command": "measure", "svg": svg})).unwrap()["bounds"].clone();
    assert!(bounds.is_array(), "bounds must be an array");
    bounds
}

#[test]
fn migrate_v1_to_v2() {
    let migrated = execute(json!({"command": "migrate", "project": v1_project()})).unwrap();
    assert_eq!(migrated["ok"].as_bool(), Some(true));
    assert_eq!(migrated["version"], 1);
    assert_eq!(migrated["project"]["version"], 2);
    assert_eq!(migrated["project"]["duration_ms"], 300);
    assert!(migrated["project"]["tracks"].is_array());
}

#[test]
fn v1_and_migrated_v2_measure_the_same() {
    let migrated = execute(json!({"command": "migrate", "project": v1_project()})).unwrap();
    let v1_bounds = measure(&frame(v1_project()));
    let v2_bounds = measure(&frame(migrated["project"].clone()));
    assert_eq!(v1_bounds, v2_bounds);
}

#[test]
fn native_v2_track_mark_measures_like_v1() {
    let fixture_bounds =
        execute(json!({"command":"measure","track":"mark","project":v2_fixture(),"at":0.5}))
            .unwrap()["bounds"]
            .clone();
    let v1_bounds = measure(&frame(v1_project()));
    assert_eq!(fixture_bounds, v1_bounds);
}

#[test]
fn unknown_command_reports_structured_error() {
    let err = execute(json!({"command": "does-not-exist"})).unwrap_err();
    let report = error_report(&err);
    assert_eq!(report["version"], 1);
    assert_eq!(report["ok"].as_bool(), Some(false));
    assert_eq!(report["code"], "INVALID_REQUEST");
}

#[test]
fn public_interfaces_remain_available() {
    use glyphtween::Error;

    let _: fn(Value) -> Result<Value, Error> = execute;
    let _: fn(&Error) -> Value = error_report;
    let _: fn() -> std::process::ExitCode = glyphtween::run_cli;
    let _: fn() -> Value = glyphtween::schema;
    let _: fn() -> Value = glyphtween::project_schema;
    let schema_for: fn(&str) -> Result<Value, Error> = glyphtween::command_schema;
    let caps = execute(json!({"command":"capabilities"})).unwrap();
    assert_eq!(caps["version"], 1);
    assert_eq!(caps["mcp"], cfg!(feature = "mcp"));
    for version in [1, 2] {
        assert!(
            caps["project_versions"]
                .as_array()
                .unwrap()
                .contains(&json!(version))
        );
    }
    // Permit additive changes and reordering, but catch removed or renamed operations.
    let baseline = [
        (
            "commands",
            "capabilities project-schema describe preflight inspect points measure edit \
            timeline normalize boolean outline check fix morph reverse shift animate \
            frame validate score preview export migrate import",
        ),
        (
            "edit_ops",
            "move handle corner bend duplicate append add_contour fit simplify insert \
            delete straighten smooth reverse open close split merge combine separate \
            transform",
        ),
        (
            "timeline_ops",
            "add_track import_tracks remove_track duplicate_track separate_track \
            duplicate_group set_visibility reparent_track edit_paths outline_track \
            morph_tracks morph_sets boolean_tracks align_tracks distribute_tracks \
            group_track convert_track flatten_group reorder_track set_timing scale_time \
            set_opacity clear_opacity stagger_tracks add_key set_key remove_key \
            copy_keys move_keys retime_keys add_hold remove_hold property set_channel \
            set_channel_key insert_channel_key remove_channel_key clear_channel \
            copy_channel reverse_channel",
        ),
        (
            "formats",
            "svg png-frames svg-frames sheet vector avd web zip",
        ),
        (
            "properties",
            "translate translate_x translate_y scale scale_x scale_y rotation pivot \
            pivot_x pivot_y opacity fill_opacity stroke_opacity fill stroke stroke_width \
            trim_start trim_end trim_offset",
        ),
    ];
    for (field, names) in baseline {
        let advertised = caps[field].as_array().unwrap();
        for name in names.split_whitespace() {
            assert!(advertised.iter().any(|v| v == name), "{field} lost {name}");
            if field == "commands" {
                assert!(schema_for(name).unwrap().is_object(), "{name}");
            }
        }
    }
}
