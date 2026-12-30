# Integration contract

GlyphTween 1.0 is the first stable release. The JSON response version stays at 1 and native project versions 1 and 2 remain supported. Earlier 1.x labels in Git history were development builds. Use a commit hash to identify them. Pin a commit for reproducible output and cache schemas by executable version and feature set. See [verification](verification.md) for platform checks and installation from source.

## What an agent can depend on

Version 1.1 adds `spec`, `pipeline`, short result profiles and an [opt-in compact MCP mode](agents.md#compact-mcp-in-11). The default server stays stateless. Resolve local JSON Schema references in the full listing. Focused command schemas still include their operation definitions. Project references are valid only on the current compact connection.

| Interface | Baseline |
|---|---|
| CLI | Keep documented commands and flags. `run -` reads one JSON request from stdin. `batch -` reads an array and keeps results in input order. For file commands use `--json` where supported and check any diagnostics before using an existing destination. |
| JSON | Response version 1 uses `ok` for execution success. Check `valid` separately for sampled findings and `compatible` for preflight. Branch on error `code` and use optional locations for context. Accept new response fields and unknown codes. Send only fields allowed by the [request schema](agents.md#connect-a-tool). |
| Projects | Read native versions 1 and 2. Use `migrate` to edit v1 input as v2. Keep the original file when moving between preview builds. Request fields and project fields have separate schemas. |
| Rust | `execute(Value) -> Result<Value, Error>` uses `serde_json::Value`. `error_report(&Error)` creates the machine diagnostic. `schema()`, `command_schema(&str)` and `project_schema()` provide discovery. `run_cli()` reads process arguments and returns an exit code. |
| MCP | Enable the `mcp` Cargo feature. Use the single `glyphtween` tool over stdio with the 2025-11-25 or 2025-06-18 handshake. Tool arguments follow the same request schema. Distinguish protocol errors from an operation returning `ok:false`. |

For new commands, properties, formats and operation names, query `capabilities`. Consumers should tolerate additions and changes in order. Human hints, whitespace, exact SVG serialization, numeric rounding and heuristic repair choices can change. The 1.x series preserves the documented interfaces while allowing corrections to invalid output. Check likely failure modes using [sampled validation](../README.md#check-motion-and-generate-previews).

The optional v2 field `generated_fades` records creation history. It survives timeline edits even if an edit later removes the faded layer. Older readers may reject this field. Older projects have no record of generated fades. Use [strict fidelity](agents.md#plan-a-small-edit) when rebuilding from source artwork.

## Exit status

| Code | Meaning |
|---|---|
| 0 | The command completed. Review any quality and compatibility fields. |
| 2 | Invalid input, arguments or request. Check one-based indices and field names. |
| 3 | Unsupported conversion, strict check failure or failed batch item. Inspect each diagnostic. |
| 4 | File access or output conflict. Check the path and overwrite policy. |

## Troubleshooting

- If the command is missing, run `cargo install --locked --path .` from the checkout. Ensure Cargo's bin directory is on PATH. Use `Get-Command glyphtween` in PowerShell or `command -v glyphtween` on Unix, then check `glyphtween --version`.
- If MCP is unavailable, install with `--features mcp`, check `glyphtween capabilities` for `"mcp":true` and configure the client with the absolute binary path and the argument `mcp`. Keep log messages off the server's stdout.
- If a recipe fails, try `timeline --suggest` with the original project and operations. Inspect `adjusted` before replay. For a paint conflict, edit the existing property channel. For changing geometry without a hold, insert `add_hold` first.
- If strict export fails, use `preflight` with the intended format and `--fidelity`. Match extra paths explicitly to avoid automatic fades. For Android, check [native timing and clipping limits](xml.md#android-output).
- If an output already exists, choose a new destination or intentionally replace it with `--force`. A stale file can survive a failed operation.

The compatibility tests exercise the public Rust signatures, discovery names, native fixtures and migration. Run `cargo test --locked --all-features --test compatibility --test automation` to check the baseline.
