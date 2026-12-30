//! Focused contract help generated from the live command and operation registries.

use super::{COMMANDS, issue};
use std::fmt::Write as _;

const CORE: &str = include_str!("core.txt");
const SESSION: &str = r#"Keep glyphtween mcp --compact open. Add "remember":true once to describe, animate, morph, migrate, import, timeline or pipeline. Then replace project and remember with project_id and revision. A saved edit advances revision. Example using the returned values
{"command":"timeline","project_id":"p1","revision":1,"ops":[{"op":"scale_time","factor":1.5}]}
IDs are automatic. Omit fields when remembering a project. Use describe with fields:["duration_ms"] to check timing. For get_project or drop_project send only the two reference fields. Add "image":true to preview. Handles expire after 15 idle minutes or on disconnect."#;

const TOPICS: &[(&str, &str)] = &[
    ("session", SESSION),
    ("android-client", include_str!("android-client.mjs")),
    (
        "short",
        r#"Use mcp --icons for compatible inline pairs. Use mcp --compact for asset IDs and edits. Group independent exports in jobs. Check each result. Split large batches to fit 16 MiB requests and 64 MiB results. Supply SVG text or stored IDs, never paths. Defaults 300 ms linear.
{"jobs":[{"pair":["a1","a2"]},{"avd":["a1","a2",200,"accelerate"]}]}
{"avd":["a1","a2"]}
{"avd":["a1","a2","fast-out-slow-in"]}
{"pair":["a1","a2",200,"accelerate"],"remember":true}
For edits use the returned project_id and latest revision in ref.
{"command":"validate","ref":["p1",1]}
With ref, validate and pipeline without format return summaries. Use summary:false for details or fields to select them. Use command morph for checked pairs.
Node.js: spec android-client prints the adapter. Use androidTool(client,jobs) with approved {files:Map,output} entries. Give exportIcons one array of actions like "avd play.svg pause.svg 300 linear". Use editIcon for one checked edit and export."#,
    ),
    (
        "batch",
        r#"CLI only. Run glyphtween batch requests.json or pipe the array to glyphtween batch -.
Use 1-256 independent request objects with inline SVG text. Example
[{"command":"inspect","svg":"<svg viewBox='0 0 8 8'><path d='M1 1L7 7'/></svg>"}]
Output is always JSON. Read results in input order. On exit 3 check each item's ok. Optional --jobs N uses 1-16 workers.
PowerShell example for all SVG files in the current folder
$requests = @(Get-ChildItem -File -Filter *.svg | ForEach-Object { @{command='inspect'; svg=(Get-Content -Raw -LiteralPath $_.FullName)} })
ConvertTo-Json -InputObject $requests -Compress | glyphtween batch -"#,
    ),
    (
        "windows",
        r#"For file inputs in Node.js on Windows, inherit stdin. Use stdio: 'inherit' for terminal output or if the host disallows pipes. This example captures stdout and stderr separately.
```js
const { spawnSync } = require('node:child_process');
const r = spawnSync('glyphtween', ['animate', 'a.svg', 'b.svg', '-o', 'icon.xml'], {
  windowsHide: true, stdio: ['inherit', 'pipe', 'pipe'], encoding: 'utf8'
});
if (r.error || r.status !== 0) throw r.error || new Error(r.stderr);
```
For a checked export use morph with --strict --json. The animate CLI writes the file directly.
For run - or batch - pass input and keep stdin piped. MCP needs pipes for stdin and stdout."#,
    ),
    (
        "avd",
        "glyphtween morph a.svg b.svg -o icon.xml\n300 ms linear. Override with --duration MS --easing NAME. Compact MCP animate shortcut {\"avd\":[from,to,ms,easing]}. See spec short.",
    ),
    (
        "svg",
        "glyphtween morph a.svg b.svg -o icon.svg\n300 ms linear. Add --strict --json to check before writing.",
    ),
    (
        "vector",
        "glyphtween morph a.svg b.svg -o icon.xml --format vector\nStatic start frame. For another time use export --format vector --at T.",
    ),
    (
        "sheet",
        "glyphtween morph a.svg b.svg -o sheet.svg --format sheet",
    ),
    ("zip", "glyphtween morph a.svg b.svg -o icons.zip"),
    (
        "web",
        "glyphtween morph a.svg b.svg -o web.zip --format web",
    ),
    (
        "svg-frames",
        "glyphtween morph a.svg b.svg -o frames --format svg-frames",
    ),
    (
        "png-frames",
        "glyphtween morph a.svg b.svg -o frames --format png-frames",
    ),
    (
        "assets",
        r#"In compact MCP send {"command":"store_asset","svg":"<svg viewBox='0 0 8 8'><path d='M1 1L7 7'/></svg>"} once per shared SVG. For a VectorDrawable use source. Reuse the returned asset_id in place of svg, or pass from_id and to_id in place of from and to. Example with two stored inputs
{"command":"animate","from_id":"a1","to_id":"a2","duration_ms":300,"remember":true}
To validate, pass the returned project_id and revision to validate.
drop_asset takes asset_id. IDs expire after 15 idle minutes or on disconnect."#,
    ),
    (
        "formats",
        r#"For animate, morph or export set format for one target or formats for several. Use {"formats":["svg","avd"]} for outputs.svg and outputs.avd. Use summary:true to omit payloads."#,
    ),
];

type Fields = (&'static str, &'static str, &'static str);

fn timeline_ops() -> &'static [Fields] {
    crate::timeline_edit::OPS
}

fn edit_ops() -> &'static [Fields] {
    crate::svg::edit_rules()
}

fn signature(name: &str, required: &str, optional: &str) -> String {
    let mut out = String::from(name);
    if !required.is_empty() {
        out.push(' ');
        out.push_str(required);
    }
    if !optional.is_empty() {
        out.push_str(" [");
        out.push_str(optional);
        out.push(']');
    }
    out
}

/// Return a short reference for one or more commands or operations.
pub fn spec(topic: &str) -> Result<String, crate::Error> {
    if topic.chars().count() > 512 {
        return Err(issue("Use at most 512 characters of spec topics."));
    }
    let lower = topic.to_ascii_lowercase();
    let mut names: Vec<_> = lower
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    if names.is_empty() {
        return Ok(CORE.to_owned());
    }
    let all = names.as_slice() == ["all"];
    if all {
        names = vec!["core"];
        names.extend(TOPICS.iter().map(|t| t.0));
        names.extend(COMMANDS.iter().map(|cmd| cmd.0));
    }
    let groups = [("timeline", timeline_ops()), ("edit", edit_ops())];
    let mut selected = Vec::new();
    let mut operations = Vec::new();
    let mut scope = "";
    for name in names {
        let known = COMMANDS.iter().any(|cmd| cmd.0 == name);
        let key = if name == "core"
            || TOPICS.iter().any(|t| t.0 == name)
            || (known && !(scope == "edit" && name == "reverse"))
        {
            name
        } else if let Some((parent, _)) = groups
            .iter()
            .find(|(_, ops)| ops.iter().any(|o| o.0 == name))
        {
            operations.push(name);
            parent
        } else {
            let hint = COMMANDS
                .iter()
                .map(|c| c.0)
                .chain(TOPICS.iter().map(|t| t.0))
                .chain(groups.iter().flat_map(|(_, ops)| ops.iter().map(|op| op.0)))
                .find(|n| n.starts_with(name))
                .map_or_else(|| "all".to_owned(), |t| format!("{t} or spec all"));
            return Err(issue(format!(
                "Unknown spec topic {name}. Try glyphtween spec {hint}."
            )));
        };
        scope = key;
        if !selected.contains(&key) {
            selected.push(key);
        }
    }
    let mut out = String::new();
    for key in selected {
        if key == "core" {
            out.push_str(CORE);
            continue;
        }
        if let Some((_, text)) = TOPICS.iter().find(|t| t.0 == key) {
            let _ = writeln!(out, "{text}");
            continue;
        }
        let cmd = COMMANDS.iter().find(|c| c.0 == key).expect("known command");
        let _ = writeln!(out, "{}", signature(cmd.0, cmd.1, cmd.2));
        if let Some(note) = advice(key) {
            let _ = writeln!(out, "{note}");
        }
        if let Some((_, ops)) = groups.iter().find(|(k, _)| *k == key) {
            let focused = ops.iter().any(|o| operations.contains(&o.0));
            if !all && !focused {
                out.push_str("ops");
                for op in *ops {
                    out.push(' ');
                    out.push_str(op.0);
                }
                out.push('\n');
            } else {
                for &(op, req, opt) in *ops {
                    if all || operations.contains(&op) {
                        let _ = writeln!(out, "{key} op {}", signature(op, req, opt));
                        if let Some(note) = advice(op) {
                            let _ = writeln!(out, "{note}");
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}

fn advice(name: &str) -> Option<&'static str> {
    Some(match name {
        "inspect" => {
            "For several files use one glyphtween batch - call with an array of inspect requests. See spec batch. Each result includes viewBox and paths."
        }
        "morph" => {
            r#"glyphtween morph a.svg b.svg --duration 300 --strict -o icon.svg --json
For MCP send SVG text in from and to. For repeated inputs see spec assets. Checks 13 frames at 128 px by default. Check valid and warnings. Request project explicitly in fields."#
        }
        "timeline" => {
            r#"Apply ordered ops to v2. Use dry_run for a preview. Track IDs are strings and key indices start at 1.
glyphtween timeline work.json --ops ops.json --changes -o edited.json --json"#
        }
        "scale_time" => {
            r#"{"op":"scale_time","factor":1.5} scales duration and track boundaries, rounded to milliseconds. Delay stays fixed."#
        }
        "set_key" => {
            r#"{"op":"set_key","track":"upper","index":2,"at":0.4} replaces a key property. Use repair or linked only with svg."#
        }
        "set_timing" => r#"{"op":"set_timing","track":"lower","start_ms":150,"duration_ms":1200}"#,
        "edit" => {
            "Use an ordered ops array. Optional path and subpath indices start at 1. Use dry_run to preview."
        }
        "validate" => {
            "Provide project or svg. Check valid even when ok is true. Use key_aware for v2."
        }
        "preview" => {
            "Provide project or svg. Use image in compact MCP or glyphtween preview work.json -o sheet.png."
        }
        "export" => "Preflight with matching options. Choose frames or fps. Use at for vector.",
        "pipeline" => {
            "Put only timeline edits in ops. Validation and preflight run automatically before export. Use frames and size for validation, export_frames and export_size for output. Check valid, compatible and stage."
        }
        "migrate" => "Only for version 1. Run glyphtween migrate old.json -o v2.json.",
        "animate" => {
            "Supply SVG text in from and to, or a keyframes array. Use auto for alignment. In compact MCP reuse shared inputs via store_asset and from_id/to_id. Set remember:true once for editable projects. See spec assets session."
        }
        "spec" => {
            r#"Use a command or space-separated operations. Brackets mean optional fields. Use all for every signature. For exact rules send {"command":"spec","topic":"timeline scale_time","schema":true}."#
        }
        _ => return None,
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_topic_is_core() {
        assert_eq!(spec("").unwrap(), CORE);
        assert_eq!(spec(" , ").unwrap(), CORE);
    }

    #[test]
    fn all_lists_registry_signatures_and_session() {
        let text = spec("all").unwrap();
        for cmd in COMMANDS {
            assert!(text.contains(&signature(cmd.0, cmd.1, cmd.2)));
        }
        for op in timeline_ops() {
            assert!(text.contains(&signature(op.0, op.1, op.2)));
        }
        for op in edit_ops() {
            assert!(text.contains(&signature(op.0, op.1, op.2)));
        }
        assert!(text.contains("project_id"));
        assert!(text.contains("\"image\":true"));
        assert!(text.contains("pipeline project"));
        assert!(text.contains("spec [topic schema]"));
    }

    #[test]
    fn multiple_topics_dedup_parent_guidance() {
        let text = spec("morph, timeline scale_time set_key").unwrap();
        assert!(text.contains("morph from to"));
        assert!(text.contains("timeline op scale_time factor"));
        assert!(text.contains("timeline op set_key track index"));
        assert_eq!(text.matches("Apply ordered ops").count(), 1);
    }

    #[test]
    fn reverse_command_vs_edit_operation() {
        let command = spec("reverse").unwrap();
        assert!(command.starts_with("reverse "));
        assert!(!command.contains("edit op reverse"));

        let edit = spec("edit reverse").unwrap();
        assert!(edit.contains("edit op reverse"));
        assert!(!edit.contains("reverse svg path"));
    }

    #[test]
    fn no_subop_lists_names_and_subop_skips_list() {
        let parent = spec("timeline").unwrap();
        assert!(parent.contains("ops "));
        assert!(parent.contains("scale_time"));

        let focused = spec("timeline scale_time").unwrap();
        assert!(!focused.contains("\nops "));
    }

    #[test]
    fn scale_time_lookup_is_tight() {
        let text = spec("scale_time").unwrap();
        assert!(text.contains("timeline op scale_time factor"));
        assert!(text.split_whitespace().count() < 160);
    }

    #[test]
    fn session_topic_mentions_session_contract() {
        let text = spec("session").unwrap();
        assert!(text.contains("remember"));
        assert!(text.contains("project_id"));
        assert!(text.contains("and revision"));
        assert!(text.contains("get_project"));
        assert!(text.contains("drop_project"));
        assert!(text.contains("\"image\":true"));
    }

    #[test]
    fn unknown_topic_is_actionable() {
        let error = spec("scale_tim").unwrap_err();
        let message = error.hint;
        assert!(message.contains("scale_tim"));
        assert!(message.contains("scale_time"));
        assert!(message.contains("all"));
    }
}
