//! Expand compact MCP arguments before the existing validation and cache paths.
use super::projects::invalid;
use crate::Error;
use serde_json::{Map, Value};

pub(super) fn expand(request: &mut Value) -> Result<(), Error> {
    let Some(args) = request.as_object_mut() else {
        return Ok(());
    };
    if let Some(reference) = args.remove("ref") {
        expand_reference(args, reference)?;
    }
    let android = args.contains_key("avd");
    let Some(mut pair) = args.remove(if android { "avd" } else { "pair" }) else {
        return Ok(());
    };
    if [
        "pair",
        "from",
        "to",
        "from_id",
        "to_id",
        "keyframes",
        "project_id",
    ]
    .iter()
    .any(|key| args.contains_key(*key))
    {
        return Err(invalid("Use one pair or avd array without other inputs."));
    }
    let command = args.entry("command").or_insert_with(|| "animate".into());
    if !matches!(command.as_str(), Some("animate" | "morph")) {
        return Err(invalid("Use pair or avd with animate or morph."));
    }
    let explicit = args.contains_key("format") || args.contains_key("formats");
    if android {
        if explicit {
            return Err(invalid("Use avd alone or pair with a format."));
        }
        args.insert("format".into(), "avd".into());
    } else if !explicit && args.get("remember") != Some(&Value::Bool(true)) {
        // Select SVG without serializing an additional copy of the project.
        args.insert("format".into(), "svg".into());
    }
    let Some([from, to, timing @ ..]) = pair.as_array_mut().map(Vec::as_mut_slice) else {
        return Err(invalid("Expected [from,to,ms?,easing?]."));
    };
    match timing {
        [] => {}
        [easing] if easing.is_string() => option(args, "easing", easing.take())?,
        [ms] => option(args, "duration_ms", ms.take())?,
        [ms, easing] => {
            option(args, "duration_ms", ms.take())?;
            option(args, "easing", easing.take())?;
        }
        _ => return Err(invalid("Expected [from,to,ms?,easing?].")),
    }
    // Android resource names use underscores. Normalize only preset names,
    // then let the usual timing parser validate the result.
    if let Some(Value::String(name)) = args.get_mut("easing")
        && name.contains('_')
        && name.bytes().all(|c| c.is_ascii_lowercase() || c == b'_')
    {
        *name = name.replace('_', "-");
    }
    for (key, id_key, input) in [("from", "from_id", from), ("to", "to_id", to)] {
        let s = input
            .as_str()
            .ok_or_else(|| invalid("Expected SVG text or an asset ID."))?;
        let id = s
            .strip_prefix('a')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        args.insert(if id { id_key } else { key }.into(), input.take());
    }
    Ok(())
}

fn expand_reference(args: &mut Map<String, Value>, mut reference: Value) -> Result<(), Error> {
    let Some([id, revision]) = reference.as_array_mut().map(Vec::as_mut_slice) else {
        return Err(invalid("Expected ref:[project_id,revision]."));
    };
    if args.contains_key("project_id") || args.contains_key("revision") {
        return Err(invalid("Use ref or project_id and revision."));
    }
    args.insert("project_id".into(), id.take());
    args.insert("revision".into(), revision.take());
    if matches!(
        args.get("command").and_then(Value::as_str),
        Some("validate" | "pipeline")
    ) && !args.contains_key("fields")
        && !args.contains_key("format")
    {
        args.entry("summary").or_insert(Value::Bool(true));
    }
    Ok(())
}

fn option(args: &mut Map<String, Value>, key: &str, value: Value) -> Result<(), Error> {
    if args.contains_key(key) || value.is_null() {
        return Err(invalid("Supply each timing option once, without nulls."));
    }
    args.insert(key.into(), value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::Session;
    use serde_json::json;

    const A: &str = include_str!("../../examples/play.svg");
    const B: &str = include_str!("../../examples/pause.svg");

    fn call(session: &mut Session, args: Value) -> Value {
        let reply = session.call(args).unwrap();
        serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn short_exports_preserve_output_and_checks() {
        let mut s = Session::new(true);
        for (pair, ms, easing) in [
            (json!([A, B]), 300, "linear"),
            (json!([A, B, 120]), 120, "linear"),
            (json!([A, B, "fast-out-slow-in"]), 300, "fast-out-slow-in"),
            (
                json!([A, B, 300, "fast_out_slow_in"]),
                300,
                "fast-out-slow-in",
            ),
            (json!([A, B, 200, "accelerate"]), 200, "accelerate"),
        ] {
            for command in ["animate", "morph"] {
                for (key, format) in [("avd", "avd"), ("pair", "svg")] {
                    let mut request = json!({(key):pair});
                    if command == "morph" {
                        request["command"] = command.into();
                    }
                    let expected = crate::execute(json!({"command":command,"format":format,
                        "from":A,"to":B,"duration_ms":ms,"easing":easing}))
                    .unwrap();
                    assert_eq!(call(&mut s, request), expected);
                }
            }
        }
        let q = json!({"pair":[A,B],"formats":["svg","avd"]});
        assert_eq!(
            call(&mut s, q),
            crate::execute(json!({"command":"animate","from":A,"to":B,"formats":["svg","avd"]}))
                .unwrap()
        );
        let strict = json!({"pair":[A,B,"bounce"],"strict_fidelity":true,"summary":true});
        assert_eq!(s.call(strict).unwrap_err().code, "FIDELITY_LOSS");
    }

    #[test]
    fn short_references_keep_validation_and_revision_guards() {
        let mut s = Session::new(true);
        let id = call(&mut s, json!({"command":"store_asset","svg":A}))["asset_id"].take();
        let remembered = call(&mut s, json!({"pair":[id,B],"remember":true}));
        assert_eq!(remembered["warnings"], json!([]));
        assert!(remembered.get("svg").is_none() && remembered.get("project").is_none());
        let first = json!([remembered["project_id"], remembered["revision"]]);
        let edit = call(
            &mut s,
            json!({"command":"pipeline","ref":first,"ops":[{"op":"scale_time","factor":2}]}),
        );
        assert!(edit.get("svg").is_none());
        assert_eq!(edit["valid"], true);
        assert_eq!(edit["revision"], 2);
        assert_eq!(
            s.call(json!({"command":"validate","ref":first}))
                .unwrap_err()
                .code,
            "STALE_REVISION"
        );
        let latest = json!([edit["project_id"], edit["revision"]]);
        let brief = call(
            &mut s,
            json!({"command":"validate","ref":latest,"key_aware":true}),
        );
        let full = call(
            &mut s,
            json!({"command":"validate","ref":latest,"key_aware":true,"summary":false}),
        );
        assert!(brief.to_string().len() < full.to_string().len());
        for key in ["ok", "valid", "warnings", "frames", "total_findings"] {
            assert_eq!(brief.get(key).unwrap(), &full[key]);
        }
        let exported = call(
            &mut s,
            json!({"command":"pipeline","ref":latest,"format":"avd"}),
        );
        assert!(
            exported["xml"]
                .as_str()
                .unwrap()
                .contains("duration=\"600\"")
        );
        let detailed = call(
            &mut s,
            json!({"command":"describe","ref":latest,"fields":["duration_ms"]}),
        );
        assert_eq!(detailed["duration_ms"], 600);
        assert_eq!(
            Session::new(true)
                .call(json!({"command":"validate","ref":latest}))
                .unwrap_err()
                .code,
            "UNKNOWN_PROJECT"
        );
        call(&mut s, json!({"command":"drop_asset","asset_id":id}));
        assert_eq!(
            s.call(json!({"avd":[id,B]})).unwrap_err().code,
            "UNKNOWN_ASSET"
        );
    }

    #[test]
    fn invalid_or_mixed_short_forms_are_rejected() {
        let mut s = Session::new(true);
        for q in [
            json!({"pair":[A]}),
            json!({"avd":[A,B,300,"linear",1]}),
            json!({"pair":null}),
            json!({"avd":[7,B]}),
            json!({"pair":[A,B,0]}),
            json!({"avd":[A,B,null]}),
            json!({"avd":[A,B,"unknown_curve"]}),
            json!({"pair":[A,B,300,null]}),
            json!({"avd":[A,B],"format":"svg"}),
            json!({"avd":[A,B],"pair":[A,B]}),
            json!({"pair":[A,B],"command":"inspect"}),
            json!({"pair":[A,B],"from":A}),
            json!({"pair":[A,B,300],"duration_ms":500}),
            json!({"pair":[A,B,"linear"],"easing":"linear"}),
            json!({"command":"validate","ref":["p1",1],"revision":1}),
            json!({"command":"validate","ref":["p1"]}),
            json!({"command":"validate","ref":["p1",0]}),
            json!({"avd":["play.svg","pause.svg"]}),
        ] {
            assert!(s.call(q.clone()).is_err(), "accepted {q}");
        }
        let q = json!({"avd":[A,B]});
        assert!(Session::new(false).call(q.clone()).is_err());
        assert!(crate::execute(q).is_err());
    }
}
