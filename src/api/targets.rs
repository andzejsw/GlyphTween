//! Render explicit targets from one compiled timeline, without project round trips.
use super::{EXPORT_OPTIONS, Error, Request, issue, project};
use serde_json::{Value, json};

pub(super) fn key(format: &str) -> &'static str {
    match format {
        "avd" | "vector" => "xml",
        "web" | "zip" => "zip_base64",
        "svg-frames" | "png-frames" => "frames",
        _ => "svg",
    }
}

impl Request {
    pub(super) fn created(
        &self,
        animation: &project::Animation,
        svg: Option<String>,
        include: impl Fn(&str) -> bool,
        result: &mut Value,
    ) -> Result<(), Error> {
        // Morph's frames/size describe validation. Do not pass them to encoders.
        let strict = self.flag("strict_fidelity")?;
        if self.has("formats") {
            return self.multiple(animation, svg, include("outputs"), result);
        }
        let format = if self.has("format") {
            self.text("format")?
        } else {
            "svg"
        };
        if format == "svg" {
            animation.require_fidelity(strict, format)?;
            if include("svg") {
                result["svg"] = svg.unwrap_or_else(|| animation.animate()).into();
            }
        } else {
            let encoder = Request(json!({"format":format,"strict_fidelity":strict}));
            let name = key(format);
            let mut payload = encoder.export(animation, !include(name))?;
            if include(name) {
                result[name] = payload[name].take();
            }
        }
        Ok(())
    }

    pub(super) fn export_selected(
        &self,
        animation: &project::Animation,
        include: impl Fn(&str) -> bool,
    ) -> Result<Value, Error> {
        if self.has("formats") {
            if EXPORT_OPTIONS.iter().any(|(option, _)| self.has(option)) {
                return Err(issue("Use a single format to customize export options."));
            }
            let mut out = json!({});
            self.multiple(animation, None, include("outputs"), &mut out)?;
            if self.has("fields") && include("formats") {
                out["formats"] = self.0["formats"].clone();
            }
            return Ok(out);
        }
        let format = if self.has("format") {
            self.text("format")?
        } else {
            "svg"
        };
        let mut out = self.export(animation, !include(key(format)))?;
        if self.has("fields") && include("format") {
            out["format"] = format.into();
        }
        Ok(out)
    }

    fn multiple(
        &self,
        animation: &project::Animation,
        mut svg: Option<String>,
        keep: bool,
        result: &mut Value,
    ) -> Result<(), Error> {
        let formats = self.0["formats"].as_array().expect("checked formats");
        let strict = self.flag("strict_fidelity")?;
        let mut bytes = 0;
        for item in formats {
            let format = item.as_str().expect("checked format");
            let data = if format == "svg" {
                animation.require_fidelity(strict, format)?;
                if !keep {
                    continue;
                }
                Value::String(svg.take().unwrap_or_else(|| animation.animate()))
            } else {
                let encoder = Request(json!({"format":format,"strict_fidelity":strict}));
                let mut payload = encoder.export(animation, !keep)?;
                if !keep {
                    continue;
                }
                payload[key(format)].take()
            };
            bytes += match &data {
                Value::String(s) => s.len(),
                Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::len).sum(),
                _ => return Err(issue("Missing export data.")),
            };
            if bytes > 32 * 1024 * 1024 {
                return Err(issue(
                    "Combined payload exceeds 32 MiB. Request fewer formats.",
                ));
            }
            result["outputs"][format] = data;
        }
        Ok(())
    }
}
