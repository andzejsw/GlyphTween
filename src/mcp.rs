//! Offline MCP over newline-delimited JSON-RPC on stdin and stdout.

mod assets;
mod projects;
mod short;
use crate::{
    Error,
    automation::{BoundedWriter, INPUT_LIMIT, OUTPUT_LIMIT},
};
use projects::Projects;
use serde_json::{Value, json};
use std::io::{self, BufRead, BufWriter, Read, Write};

const MAX_LINE: u64 = INPUT_LIMIT as u64;
const REQUEST_MEMORY: usize = 64 * 1024 * 1024;
const PROTOCOL: &str = "2025-11-25";
const TOOL: &str = "glyphtween";

pub(crate) enum Mode {
    Full,
    Compact,
    Icons,
}

pub fn serve(mode: Mode) -> Result<(), Error> {
    run(
        io::stdin().lock(),
        BufWriter::new(io::stdout().lock()),
        MAX_LINE,
        mode,
    )
    .map_err(|e| Error::invalid("MCP_IO", format!("MCP stream failed. {e}")))
}

// Estimate the parsed tree before allocating it. Tiny objects can consume
// much more than their wire size. Charge for a map node, initial Vec slots,
// extra keys and array growth. Ignore punctuation inside SVG/JSON strings.
fn fits_request_memory(payload: &[u8]) -> bool {
    const MAP_NODE: usize = 768;
    if payload.len() <= REQUEST_MEMORY / (MAP_NODE + 1) {
        return true;
    }
    let mut estimate = payload.len();
    let mut quoted = false;
    let mut bytes = payload.iter();
    while let Some(&byte) = bytes.next() {
        match byte {
            b'\\' if quoted => {
                bytes.next();
            }
            b'"' => quoted = !quoted,
            _ if quoted => continue,
            b'{' => estimate += MAP_NODE,
            b'[' => estimate += 4 * size_of::<Value>(),
            b':' => estimate += 2 * size_of::<String>(),
            b',' => estimate += 2 * size_of::<Value>(),
            _ => continue,
        }
        if estimate > REQUEST_MEMORY {
            return false;
        }
    }
    true
}

fn run(mut input: impl BufRead, mut output: impl Write, limit: u64, mode: Mode) -> io::Result<()> {
    let mut session = Session::new(!matches!(mode, Mode::Full));
    session.icons_only = matches!(mode, Mode::Icons);
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = input
            .by_ref()
            .take(limit + 2)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(());
        }
        let payload = line.strip_suffix(b"\n").unwrap_or(&line);
        let payload = payload.strip_suffix(b"\r").unwrap_or(payload);
        let response = if payload.len() as u64 > limit {
            // Discard the remainder without allocating or parsing it as another request.
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            Some(fault(
                &Value::Null,
                -32600,
                &format!("Request exceeds {limit} bytes."),
            ))
        } else if session.projects.is_some() && !fits_request_memory(payload) {
            Some(fault(
                &Value::Null,
                -32600,
                "Split the request. Estimated JSON memory exceeds 64 MiB.",
            ))
        } else {
            match crate::automation::parse(payload) {
                Ok(request) => session.dispatch(request),
                Err(_) => Some(fault(&Value::Null, -32700, "Invalid JSON.")),
            }
        };
        if let Some(reply) = response {
            serde_json::to_writer(&mut output, &reply).map_err(io::Error::other)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}

fn fault(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "error":{"code":code, "message":message}})
}

enum Phase {
    New,
    AwaitingReady,
    Ready,
}

struct Session {
    phase: Phase,
    icons_only: bool,
    projects: Option<Projects>,
    assets: assets::Assets,
}
impl Session {
    fn new(compact: bool) -> Self {
        Self {
            phase: Phase::New,
            icons_only: false,
            projects: compact.then(Projects::default),
            assets: assets::Assets::default(),
        }
    }

    fn execute(&mut self, mut args: Value, image: &mut bool) -> Result<Value, Error> {
        if let Some(store) = &mut self.projects {
            short::expand(&mut args)?;
            if let Some(flag) = args.as_object_mut().and_then(|o| o.remove("image")) {
                if args["command"] != "preview" || !flag.is_boolean() {
                    return Err(Error::invalid(
                        "INVALID_REQUEST",
                        "Use a boolean image only with preview.",
                    ));
                }
                *image = flag == true;
            }
            crate::api::expand_summary(&mut args)?;
            if matches!(args["command"].as_str(), Some("store_asset" | "drop_asset")) {
                self.assets.manage(&args)
            } else {
                let cached = self.assets.resolve(&mut args)?;
                store.execute_cached(args, cached)
            }
        } else {
            crate::execute(args)
        }
    }

    fn icon(&mut self, args: Value) -> Result<Value, Error> {
        if !args
            .as_object()
            .is_some_and(|o| o.len() == 1 && (o.contains_key("pair") || o.contains_key("avd")))
        {
            return Err(projects::invalid("Use one pair or avd per icon."));
        }
        self.execute(args, &mut false)
    }

    // Asset IDs can expand to much more than the input line. Keep only the
    // current export and the bounded JSON text, never a second tree of results.
    fn icons(&mut self, jobs: Vec<Value>, limit: usize) -> io::Result<String> {
        let mut bytes = Vec::new();
        let mut writer = BoundedWriter {
            bytes: &mut bytes,
            limit,
        };
        writer.write_all(br#"{"results":["#)?;
        let mut ok = true;
        for (i, job) in jobs.into_iter().enumerate() {
            if i != 0 {
                writer.write_all(b",")?;
            }
            // One invalid pair must not discard successful exports. Reject nested
            // batches and session mutations before entering the command executor.
            let row = self.icon(job).unwrap_or_else(|e| crate::error_report(&e));
            ok &= row["ok"] == true;
            serde_json::to_writer(&mut writer, &row).map_err(io::Error::other)?;
        }
        write!(writer, r#"],"version":1,"ok":{ok}}}"#)?;
        String::from_utf8(bytes).map_err(io::Error::other)
    }

    fn call(&mut self, mut args: Value) -> Result<Value, Error> {
        let mut result = json!({"content":[{"type":"text"}],"isError":false});
        if self.projects.is_some()
            && let Some(list) = args.get_mut("jobs")
        {
            let Value::Array(jobs) = list.take() else {
                return Err(projects::invalid("Expected a jobs array."));
            };
            if jobs.is_empty() || args.as_object().unwrap().len() != 1 {
                return Err(projects::invalid("Send only a nonempty jobs array."));
            }
            let text = self.icons(jobs, OUTPUT_LIMIT).map_err(|_| {
                Error::invalid(
                    "BATCH_TOO_LARGE",
                    "Split jobs into smaller requests. The combined result must fit in 64 MiB.",
                )
            })?;
            result["content"][0]["text"] = text.into();
            return Ok(result);
        }
        let mut image = false;
        let mut value = if self.icons_only {
            self.icon(args)?
        } else {
            self.execute(args, &mut image)?
        };
        if image {
            let png = value
                .as_object_mut()
                .and_then(|o| o.remove("png_base64"))
                .ok_or_else(|| Error::invalid("RENDER_ERROR", "Missing preview."))?;
            value["mimeType"] = "image/png".into();
            let mut block = json!({"type":"image","mimeType":"image/png"});
            block["data"] = png;
            result["content"].as_array_mut().unwrap().push(block);
        }
        result["content"][0]["text"] = value.to_string().into();
        Ok(result)
    }

    fn dispatch(&mut self, mut request: Value) -> Option<Value> {
        let invalid = || Some(fault(&Value::Null, -32600, "Invalid JSON-RPC request."));
        if request["jsonrpc"] != "2.0" {
            return invalid();
        }
        let mut params = request
            .as_object_mut()?
            .remove("params")
            .unwrap_or_else(|| json!({}));
        let Some(method) = request["method"].as_str() else {
            return invalid();
        };
        let Some(id) = request.get("id") else {
            // Notifications never produce replies or invoke the tool.
            if method == "notifications/initialized" && matches!(self.phase, Phase::AwaitingReady) {
                self.phase = Phase::Ready;
            }
            return None;
        };
        if !(id.is_string() || id.is_i64() || id.is_u64()) {
            return invalid();
        }
        if !params.is_object() {
            return Some(fault(id, -32602, "Expected a params object."));
        }
        let result = match method {
            "ping" => json!({}),
            "initialize" => {
                if !matches!(self.phase, Phase::New) {
                    return Some(fault(id, -32600, "Session already initialized."));
                }
                let Some(version) = params["protocolVersion"].as_str() else {
                    return Some(fault(id, -32602, "Provide protocolVersion."));
                };
                let version = match version {
                    "2025-06-18" => version,
                    _ => PROTOCOL,
                };
                self.phase = Phase::AwaitingReady;
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": TOOL, "version": env!("CARGO_PKG_VERSION")}
                })
            }
            "tools/list" | "tools/call" if !matches!(self.phase, Phase::Ready) => {
                return Some(fault(
                    id,
                    -32002,
                    "Send initialize and notifications/initialized first.",
                ));
            }
            "tools/list" => {
                let (description, schema) = if self.icons_only {
                    (
                        r#"SVG pair or Android avd: [fromSVG,toSVG,ms?,easing?]. Defaults 300 linear. Group icons as jobs:[{pair:[...]},{avd:[...]}]. Check results in order."#,
                        json!({"type":"object","minProperties":1,"maxProperties":1,"additionalProperties":false,
                            "properties":{"avd":{"type":"array","items":{}},"pair":{"type":"array","items":{}},
                            "jobs":{"type":"array","minItems":1,"items":{"type":"object"}}}}),
                    )
                } else if self.projects.is_some() {
                    (
                        r#"Reuse SVG text or store_asset IDs. Send {"pair":[from,to]} for SVG or {"avd":[from,to,300,"linear"]} for Android. Group pairs in jobs. Check each result.
To edit, set remember:true on pair. Pass ref:[project_id,revision] to command validate or pipeline. Use the latest revision. Pipeline validates automatically. Double duration with ops:[{"op":"scale_time","factor":2}]. Use summary:false for details, image:true for previews, command spec with topic short for help."#,
                        crate::api::compact_schema(),
                    )
                } else {
                    (
                        "Inspect, repair and animate SVGs offline. Reuse this connection. Pass SVG text and projects inline on every call. Use formats for multiple outputs or pipeline for edits and export. For reusable IDs configure mcp --compact.",
                        crate::schema(),
                    )
                };
                json!({"tools": [{"name": TOOL, "description": description, "inputSchema": schema}]})
            }
            "tools/call" => {
                if params["name"] != TOOL {
                    return Some(fault(id, -32602, "Choose the glyphtween tool."));
                }
                if !params["arguments"].is_object() {
                    return Some(fault(
                        id,
                        -32602,
                        "Provide the command object in arguments.",
                    ));
                }
                match self.call(params["arguments"].take()) {
                    Ok(response) => response,
                    Err(error) => {
                        json!({"content":[{"type":"text","text":crate::error_report(&error).to_string()}],"isError":true})
                    }
                }
            }
            _ => return Some(fault(id, -32601, "Method not found.")),
        };
        let mut reply = json!({"jsonrpc":"2.0", "id":id});
        reply["result"] = result;
        Some(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exchange(input: &[u8], limit: u64) -> Vec<Value> {
        let mut output = Vec::new();
        run(input, &mut output, limit, Mode::Full).unwrap();
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect()
    }

    #[test]
    fn handshake_discovery_and_tool_call_share_the_library_contract() {
        let command = json!({
            "command":"inspect",
            "svg":"<svg viewBox='0 0 24 24'>\n<path d='M1 1L4 6'/></svg>"
        });
        let lines = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"unknown"}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":"list","method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
                "params":{"name":TOOL,"arguments":command}}),
        ];
        let input = lines.map(|v| v.to_string()).join("\r\n");
        let replies = exchange(input.as_bytes(), MAX_LINE);
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["result"]["protocolVersion"], PROTOCOL);
        assert_eq!(replies[1]["id"], "list");
        assert_eq!(
            replies[1]["result"]["tools"][0]["inputSchema"],
            crate::schema()
        );
        let result = &replies[2]["result"];
        assert_eq!(result["isError"], false);
        let value: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(value, crate::execute(command).unwrap());
    }

    #[test]
    fn tool_guidance_tracks_the_active_session_mode() {
        for compact in [false, true] {
            let mut session = Session::new(compact);
            session.phase = Phase::Ready;
            let listing = session
                .dispatch(json!({
                    "jsonrpc":"2.0", "id":1, "method":"tools/list"
                }))
                .unwrap();
            let tool = &listing["result"]["tools"][0];
            let guide = tool["description"].as_str().unwrap();
            assert!(guide.contains("Reuse"));
            let schema = &tool["inputSchema"];
            for key in ["pair", "avd", "ref"] {
                let prop = &schema["properties"][key];
                assert_eq!(prop.is_object(), compact);
                if compact {
                    assert_eq!(prop["type"], "array");
                    assert_eq!(prop["minItems"], 2);
                    assert_eq!(prop["maxItems"], if key == "ref" { 2 } else { 4 });
                }
            }
            if compact {
                assert_eq!(
                    schema["anyOf"],
                    json!([{"required":["command"]},{"required":["pair"]},{"required":["avd"]},{"required":["jobs"]}])
                );
            }
            for key in ["store_asset", "remember", "project_id", "revision"] {
                assert_eq!(guide.contains(key), compact, "{key}");
            }
            assert_eq!(
                tool["inputSchema"]["properties"]["revision"].is_object(),
                compact
            );
        }
    }

    #[test]
    fn icon_groups_are_ordered_and_isolate_errors() {
        fn group_result(s: &mut Session, group: Value) -> Value {
            let reply = s.call(group).unwrap();
            assert_eq!(reply["isError"], false);
            serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap()
        }
        let left = include_str!("../examples/play.svg");
        let right = include_str!("../examples/pause.svg");
        let mut s = Session::new(true);
        let svg = json!({"pair":[left,right]});
        let avd = json!({"avd":[left,right,200,"accelerate"]});
        let group = json!({"jobs":[svg,{"pair":[left,"bad"]},avd,svg]});
        let result = group_result(&mut s, group.clone());
        assert_eq!(result["ok"], false);
        assert_eq!(result["results"][0], s.icon(svg.clone()).unwrap());
        assert_eq!(result["results"][1]["ok"], false);
        assert!(result["results"][1]["code"].is_string());
        assert_eq!(result["results"][2], s.icon(avd.clone()).unwrap());
        assert_eq!(result["results"][3], result["results"][0]);
        assert!(Session::new(false).call(group).is_err());
        let id = s
            .assets
            .manage(&json!({"command":"store_asset","svg":left}))
            .unwrap()["asset_id"]
            .take();
        let result = group_result(
            &mut s,
            json!({"jobs":[{"pair":[id,right]},{"avd":[id,right,200,"accelerate"]}]}),
        );
        assert_eq!(result["ok"], true);
        assert_eq!(result["results"][1], s.icon(avd).unwrap());
        for bad in [
            json!({"jobs":[]}),
            json!({"jobs":null}),
            json!({"jobs":[svg],"command":"animate"}),
        ] {
            assert!(s.call(bad).is_err());
        }
        let invalid = group_result(
            &mut s,
            json!({"jobs":[{"command":"drop_asset","asset_id":id},{"jobs":[svg]},
            {"pair":[left,right],"remember":true}]}),
        );
        assert!(
            invalid["results"]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| v["ok"] == false)
        );
        assert!(s.icon(json!({"pair":[id,right]})).is_ok());
    }

    #[test]
    fn icon_budget_includes_envelope_and_separators_and_allows_retry() {
        let mut s = Session::new(true);
        let job = json!({"avd":[include_str!("../examples/play.svg"),include_str!("../examples/pause.svg")]});
        let jobs = vec![job; 4];
        let expected = s.icons(jobs.clone(), OUTPUT_LIMIT).unwrap();
        for limit in [expected.len() / 2, expected.len() - 1] {
            assert!(s.icons(jobs.clone(), limit).is_err());
        }
        assert_eq!(s.icons(jobs, expected.len()).unwrap(), expected);
    }

    #[test]
    fn dense_requests_are_rejected_before_parsing_but_quoted_markup_is_ignored() {
        let dense = format!("[{}0]", r#"{"k":[] },"#.repeat(80_000));
        assert!(dense.len() < INPUT_LIMIT);
        assert!(!fits_request_memory(dense.as_bytes()));
        let quoted = json!({"svg":format!("\\\"{dense}\\")}).to_string();
        assert!(fits_request_memory(quoted.as_bytes()));
        let lines = format!("{dense}\n{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}}\n");
        let mut output = Vec::new();
        run(lines.as_bytes(), &mut output, MAX_LINE, Mode::Icons).unwrap();
        let replies: Vec<Value> = serde_json::Deserializer::from_slice(&output)
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0]["error"]["code"], -32600);
        assert_eq!(replies[1]["result"], json!({}));
    }

    #[test]
    fn focused_discovery_advertises_only_the_icon_contract() {
        let mut s = Session::new(true);
        s.icons_only = true;
        s.phase = Phase::Ready;
        let list = s
            .dispatch(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
            .unwrap();
        let schema = &list["result"]["tools"][0]["inputSchema"];
        assert!(list["result"].to_string().len() < 650);
        assert_eq!(schema["properties"].as_object().unwrap().len(), 3);
        assert_eq!(schema["properties"]["jobs"]["minItems"], 1);
        assert!(schema["properties"]["jobs"].get("maxItems").is_none());
        assert!(s.call(json!({"command":"spec"})).is_err());
        assert!(s.call(json!({"command":"inspect","svg":"bad"})).is_err());
    }

    #[test]
    fn compact_edit_recipe_returns_the_latest_revision_and_duration() {
        let mut session = Session::new(true);
        let mut call = |request| -> Value {
            let reply = session.call(request).unwrap();
            serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap()
        };
        let created = call(json!({
            "command":"animate", "duration_ms":300, "remember":true,
            "from":include_str!("../examples/play.svg"),
            "to":include_str!("../examples/pause.svg")
        }));
        assert!(created.get("project").is_none());
        let edited = call(json!({
            "command":"pipeline", "summary":true,
            "project_id":created["project_id"], "revision":created["revision"],
            "ops":[{"op":"scale_time","factor":2}]
        }));
        assert_eq!(edited["valid"], true);
        assert_eq!(edited["revision"], 2);
        assert!(edited.get("svg").is_none());
        let details = call(json!({
            "command":"describe", "fields":["duration_ms"],
            "project_id":edited["project_id"], "revision":edited["revision"]
        }));
        assert_eq!(details["duration_ms"], 600);
    }

    #[test]
    fn invalid_and_oversized_lines_do_not_desynchronize_the_stream() {
        let mut bytes = b"\xff\n[]\n".to_vec();
        bytes.extend([b' '; 500]);
        bytes.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n");
        bytes.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n");
        let replies = exchange(&bytes, 80);
        assert_eq!(replies.len(), 4);
        assert_eq!(replies[0]["error"]["code"], -32700);
        assert_eq!(replies[1]["error"]["code"], -32600);
        assert_eq!(replies[2]["error"]["code"], -32600);
        assert_eq!(replies[3], json!({"jsonrpc":"2.0","id":2,"result":{}}));
    }

    #[test]
    fn a_full_line_accepts_crlf_and_notifications_have_no_reply() {
        let line = r#"{"jsonrpc":"2.0","id":"a","method":"ping"}"#;
        let input = format!("{line}\r\n{{\"jsonrpc\":\"2.0\",\"method\":\"ping\"}}\n");
        let replies = exchange(input.as_bytes(), line.len() as u64);
        assert_eq!(replies, [json!({"jsonrpc":"2.0","id":"a","result":{}})]);
    }

    #[test]
    fn negotiates_supported_versions_and_rejects_unknown_methods() {
        let mut session = Session::new(false);
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"protocolVersion":"2025-06-18"}});
        let response = session.dispatch(init.clone()).unwrap();
        assert_eq!(response["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(session.dispatch(init).unwrap()["error"]["code"], -32600);
        let request = json!({"jsonrpc":"2.0","id":7,"method":"unknown"});
        assert_eq!(session.dispatch(request).unwrap()["error"]["code"], -32601);
    }

    #[test]
    fn distinguishes_rpc_errors_from_tool_failures() {
        let call = |name, args| {
            json!({"jsonrpc":"2.0", "method":"tools/call", "id":7,
            "params":{"name": name, "arguments":args}})
        };
        let mut session = Session::new(false);
        let early = session.dispatch(call(TOOL, json!({}))).unwrap();
        assert_eq!(early["error"]["code"], -32002);
        session.phase = Phase::Ready;
        for request in [call("unknown", json!({})), call(TOOL, json!([]))] {
            let reply = session.dispatch(request).unwrap();
            assert_eq!(reply["error"]["code"], -32602);
            assert_eq!(reply["id"], 7);
        }
        let reply = session
            .dispatch(call(TOOL, json!({"command":"unknown"})))
            .unwrap();
        assert_eq!(reply["result"]["isError"], true);
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        let failure: Value = serde_json::from_str(text).unwrap();
        assert_eq!(failure["ok"], false);
        assert!(failure["hint"].is_string());
    }
}
