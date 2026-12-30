//! Offline SVG icon preparation, animation, sampling, and asset export.
//! [`execute`] takes the same in-memory JSON requests as the CLI's `run` command.
//! It never opens a file from a request, starts a process, or accesses the network.
//!
//! ```
//! let request = serde_json::json!({
//!     "command": "inspect",
//!     "svg": "<svg viewBox='0 0 24 24'><path d='M1 1L4 6'/></svg>"
//! });
//! let result = glyphtween::execute(request).unwrap();
//! assert_eq!(result["paths"], 1);
//! ```
mod analysis;
mod android;
mod edits;
mod error;
mod exports;
mod import;
mod morph;
mod project;
mod quality;
mod review;
mod sampling;
mod score;
mod sprites;
mod svg;
mod timeline_edit;
mod timing;
mod web;

mod api;
mod automation;
mod cli;
#[cfg(feature = "mcp")]
mod mcp;
pub use api::{command_schema, execute, operation_schema, project_schema, schema, spec};
pub use cli::run_cli;
pub(crate) use cli::{HELP, usage};
pub use error::Error;

/// Convert a failure to the CLI's versioned machine-readable response.
pub fn error_report(error: &Error) -> serde_json::Value {
    let mut report = serde_json::json!(error);
    report["version"] = serde_json::json!(1);
    report["ok"] = serde_json::json!(false);
    report
}
