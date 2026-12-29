# GlyphTween for coding agents

The CLI, Rust library and optional MCP server share one JSON request format. Supply complete SVG strings or project objects. Paths in the request are never opened, and the engine needs no network or graphical session.

## Connect a tool

- Run `glyphtween schema --json` to discover the request schema. Cache it by binary version.
- Run `glyphtween run request.json` or send one request to `glyphtween run -` through stdin. Read one JSON result from stdout.
- Run `glyphtween batch requests.json --jobs 4` for a JSON array of 1–256 independent requests. Choose 1–16 workers. The default is 1. The `results` array preserves request order. Inspect each item's `ok` when a batch exits with status 3. Input is limited to 16 MiB and the combined batch response to 64 MiB.
- In Rust, pass a `serde_json::Value` to `glyphtween::execute`. It returns `Result<Value, glyphtween::Error>`. Use `glyphtween::error_report(&error)` to serialize a failure.

Try this request with [the input file](inspect.json).

```json
{
  "command": "inspect",
  "svg": "<svg viewBox='0 0 24 24'><circle cx='12' cy='12' r='8'/></svg>"
}
```

## Generate, repair and verify

1. Inspect both SVGs. Use `normalize` with the same `viewBox` if their canvases differ.
2. Run `check`. On an incompatibility use `fix`, inspect its warnings, then repeat `check` with the two returned SVG strings. Stop when a retry repeats the same failure. Use the diagnostic code and path number to choose an explicit edit.
3. Request `animate` only after choosing the correspondence. Keep the returned `project` for further work. It contains the keyframes required to reproduce the animation.
4. Run `validate` with an odd number of frames. A successful operation can return `valid: false`. Use `frame` near the reported times or `preview` for a visual review. Only request large image results when needed.
5. Export the verified project using the destination format. Save the returned text or decoded PNG bytes in the calling application.

For a short script, `auto` combines preparation and alignment with animation.

```json
{
  "command": "animate",
  "from": "<svg viewBox='0 0 24 24'><polygon points='6,4 18,12 6,20'/></svg>",
  "to": "<svg viewBox='0 0 24 24'><path d='M6 4 H10 V20 H6 Z M14 4 H18 V20 H14 Z'/></svg>",
  "auto": true,
  "duration_ms": 300
}
```

| Command | Main inputs | Result fields |
|---|---|---|
| `inspect` | `svg` | `paths`, `commands`, `subpaths`, `viewBox` |
| `normalize` | `svg`, optional `viewBox` array and `cubic` | `svg` |
| `check`, `fix` | `from`, `to` | `paths` for check, or `from`, `to`, `warnings` for fix |
| `reverse`, `shift` | `svg`, `path`, optional `subpath`, plus `points` for shift | `svg` |
| `animate` | `from` and `to`, or a `keyframes` array of SVG strings | `svg`, `project`, `warnings` |
| `frame` | `project` or `svg`, `at` | Static `svg` |
| `validate` | `project` or `svg`, optional `frames` | `valid`, counts and `warnings` |
| `preview` | `project` or `svg` | `png_base64` |
| `export` | `project`, optional `format` | `svg`, `xml` or `frames` (PNG frames use base64) |
| `migrate` | v1 `project` | v2 `project` |
| `import` | ShapeShifter v1 object in `source` | v2 `project`, `warnings` |

## Optional MCP server

From the checkout, install with `cargo install --path . --locked --features mcp`. Configure a stdio client to launch the installed executable with the single argument `mcp`. Use a client supporting the 2025-11-25 or 2025-06-18 initialization handshake.

```json
{
  "mcpServers": {
    "glyphtween": {
      "command": "glyphtween",
      "args": ["mcp"]
    }
  }
}
```

The server exposes one tool named `glyphtween`. Pass the same request object as tool arguments. Parse `content[0].text` as JSON and check `isError` on failures. The 16 MiB line limit includes the protocol envelope. The default build omits the MCP transport.
