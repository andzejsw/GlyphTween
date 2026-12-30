# GlyphTween for coding agents

The CLI, Rust library and optional MCP server share one JSON request format. Supply complete SVG strings or project objects. Paths in the request are never opened, and the engine needs no network or graphical session.

## Choose a workflow

| Task | Start here |
|---|---|
| Repeated changes to one animation | Keep one [compact MCP server](#optional-mcp-server) open. Set `"remember":true` once, then use the returned `project_id` and latest `revision`. |
| Different transitions sharing artwork | Call [`store_asset`](#reuse-artwork-in-compact-mcp) once per shared SVG. Use `from_id` and `to_id` in later calls. |
| Multiple outputs from one animation | Request [`formats`](#direct-and-multiple-exports) in one call. Use [`pipeline`](#edit-and-export-in-one-request) to edit, validate and export together. |
| Independent CLI requests | Use `glyphtween batch requests.json`. The client supplies one array of inline requests and consumes the ordered results. |
| One pair of files | Run `glyphtween morph a.svg b.svg --strict -o icon.svg --json` or `animate` for compatible paths. |

Use the connected tool where available. If you need argument names, try `glyphtween spec timeline scale_time` or send `{"command":"spec","topic":"timeline scale_time"}`. Ask for a schema only when you need exact constraints. Version 1.1.2 adds `spec batch` and `spec windows` to the CLI and the same topics to JSON and MCP. Batch execution itself is a CLI operation.

## Windows launcher for Node.js

For a file-based command, inherit stdin and capture stdout and stderr separately. This changes how Node launches a hidden process on Windows. The executable cannot set its parent's launch options. Use an absolute executable path if GlyphTween is outside PATH.

```js
const { spawnSync } = require('node:child_process');
const result = spawnSync('glyphtween', [
  'morph', 'a.svg', 'b.svg', '--strict', '-o', 'icon.xml', '--json'
], { windowsHide: true, stdio: ['inherit', 'pipe', 'pipe'], encoding: 'utf8' });
if (result.error) throw result.error;
if (result.status !== 0) throw new Error(result.stderr || result.stdout);
const report = JSON.parse(result.stdout);
if (!report.ok || !report.valid) throw new Error(result.stdout);
```

If you only need the exit status and want to stream logs to the terminal, use `stdio: 'inherit'`. For JSON on stdin, keep the input pipe. This example inspects two files in a single process.

```js
const { readFileSync } = require('node:fs');
const { spawnSync } = require('node:child_process');
const requests = ['a.svg', 'b.svg'].map(file => ({
  command: 'inspect', svg: readFileSync(file, 'utf8')
}));
const result = spawnSync('glyphtween', ['batch', '-'], {
  input: JSON.stringify(requests), windowsHide: true, encoding: 'utf8',
  stdio: 'pipe', maxBuffer: 64 * 1024 * 1024
});
if (result.error) throw result.error;
if (![0, 3].includes(result.status)) throw new Error(result.stderr || result.stdout);
for (const item of JSON.parse(result.stdout).results) {
  if (!item.ok) throw new Error(item.hint);
  console.log(item.viewBox, item.paths);
}
```

For MCP, let the client manage the long-lived process. Keep stdin and stdout piped for the protocol.

## Connect a tool

- Run `glyphtween schema --json` to discover the request schema. Cache it by binary version and, for development builds, by commit or executable checksum.
- Use `glyphtween schema --command animate` or `glyphtween::command_schema("animate")` when you only need one operation. Replace `animate` with the command name.
- Run `glyphtween run request.json` or send one request to `glyphtween run -` through stdin. Read one JSON result from stdout.
- Run `glyphtween batch requests.json --jobs 4` for a JSON array of 1–256 independent requests. Choose 1–16 workers. The default is 1. The `results` array preserves request order. Inspect each item's `ok` when a batch exits with status 3. Input is limited to 16 MiB and the combined batch response to 64 MiB.
- In Rust, pass a `serde_json::Value` to `glyphtween::execute`. It returns `Result<Value, glyphtween::Error>`. Use `glyphtween::error_report(&error)` to serialize a failure.

The CLI and MCP server report the Cargo package version. The response and project versions are independent. Responses use `"version": 1`. Native project versions 1 and 2 remain supported. The library's `schema()` and the CLI's `schema --json` return the same JSON Schema (draft 2020-12) for request fields. The engine validates embedded SVG and project contents during execution. Unknown request fields are errors. Accept additional response fields and use `code` for branching because the human-readable `hint` may change.

Use the [timeline guide](timeline.md) for version 2 projects. The original two-file CLI workflow still saves version 1 for a simple linear pair. Both versions can be exported directly. Use `migrate` to turn a version 1 project into an editable timeline. The JSON `animate` operation always returns version 2.

Try this request with [the input file](inspect.json).

```json
{
  "command": "inspect",
  "svg": "<svg viewBox='0 0 24 24'><circle cx='12' cy='12' r='8'/></svg>"
}
```

## Plan a small edit

```sh
glyphtween capabilities
glyphtween schema --project
glyphtween describe docs/trace.json
glyphtween describe docs/trace.json --track mark --channel trim_end
glyphtween preflight docs/trace.json --format avd
glyphtween preflight docs/trace.json --format svg --fidelity
```

`capabilities` lists the commands, geometry operations (`edit_ops`), timeline operations, export formats, properties, limits and MCP availability for the running binary. Select just the entries you need, for example `{"command":"capabilities","fields":["timeline_ops"]}`.

The native project schema is separate so it adds no tokens to ordinary command schemas. The CLI writes raw Draft 2020-12 JSON Schema with `schema --project`. The library exposes `glyphtween::project_schema()`. Send `{"command":"project-schema"}` through the request API for the same document under `schema`. The engine still checks SVG content, increasing key times, track IDs, timing ranges, hierarchy and channel interactions.

`describe` validates the project and returns timing and track metadata. Each track includes its key count, channel counts when present and any parent, mask, clip, reverse or hidden settings. A hidden parent suppresses its descendants. A version 1 project has no tracks. Migrate it before using the timeline editor. When present, `generated_fades:true` records automatic fades at creation.

Add `"track":"mark"` to get that track's keyframe times, poses and easing without SVG text. Also set `"channel":"trim_end"` to return only that channel's count and authored `tracks[0].channel_keys` in the track summary. Use the one-based index in a [key edit](trim-key.json). Times are local to the track, before reversing playback. Use [layer operations](project-artwork.md) to work directly with the selected IDs.

Request `"fidelity":true` for a successful preflight to list timing notices by track and property and any project-wide `GENERATED_FADE` notice. `COSINE_SPLINES` and `BOUNCE_SMOOTHING` identify [preset approximations](timeline.md#bounce-overshoot-and-multi-segment-curves). `LINEARIZED_EASING` indicates a curve interval sampled as lines. `SVG_TRIM_GRID` identifies a combined SVG dash clock, exact for linear and fully synchronized intervals. For mixed easing, the error in dash length and phase stays within 1/4096 of path length. An empty list means no such notices. It cannot certify pixel equivalence across renderers.

Use `preflight` with the same project and options as `export`. It runs the encoder in memory and discards the asset. A target limitation returns `ok: true`, `compatible: false` and a `diagnostic` object with a code and hint. Bad projects or options still fail with `ok: false`. Only export when both `ok` and `compatible` are true. Use `validate` or `score` separately to check sampled artwork.

Use `--strict-fidelity` or `"strict_fidelity":true` for `animate`, `morph`, `preflight` and `export`. When creating artwork, this rejects automatic crossfades for unmatched shapes. From 0.14, generated v2 projects preserve that history through saves and edits. Strict preflight and export still reject a flagged project after editing. Authored opacity alone does not set this flag. Older files lack this history. To verify an older transition, regenerate it from its inputs under strict fidelity. For existing projects it checks visible motion and project opacity for easing approximations, and SVG output for sampled trim intervals. Native [Android timing](xml.md#android-output) avoids the forward bounce and cosine approximations in AVD exports. Exact synchronized trim can pass even when `--fidelity` lists the combined grid. Export and creation fail with `FIDELITY_LOSS` (exit 3) before writing. Preflight returns `compatible:false` and a diagnostic. Use `--strict` separately to enforce sampled quality.

## Request a repair proposal

Inspect the last geometry key of the [trace](trace.json). The [proposed edit](proposal.json) adds an anchor there and animates the whole drawing's opacity. A single-key insertion leaves the first key with fewer commands.

```sh
glyphtween points docs/trace.json --track mark --index 2
glyphtween timeline docs/trace.json --ops docs/proposal.json --suggest
```

The response contains `"adjusted":[1]` and an executable `ops` array with `repair` enabled on operation 1. Review `changes`. Both geometry keys now contain a matching split, and `changes.opacity` lists the three new project keys. Save only the returned `ops` array as `approved.json` and apply it against the same source.

```sh
glyphtween timeline docs/trace.json --ops approved.json --changes -o edited.json
glyphtween validate edited.json --frames 17 --key-aware --strict --json
glyphtween preflight edited.json --format avd --strict-fidelity
```

In JSON or MCP, send the original `timeline` request with `"suggest":true`. For a minimal response, request `"fields":["ops","adjusted"]`. Replay with the returned operations and omit `suggest` and `dry_run`. A suggestion always runs without saving. A valid recipe comes back unchanged with an empty `adjusted` list.

GlyphTween can add missing `repair` flags for geometry edits, `fit` for imports or `cross_group` for morphs and Boolean operations. For an animated morph with an explicit `end` inside a hold, it can also propose a missing `at` at the start of that hold. It respects explicit false values and checks the whole proposed recipe. If validation still fails, the original error is returned. For long recipes the bounded search can enable more than the minimum set of flags. Review the one-based indices before replaying.

## Preview an edit

Preview the [geometry recipe](edit-key.json) on the [checkmark](trace.json) with `glyphtween timeline docs/trace.json --ops docs/edit-key.json --dry-run`. The two reported keys reflect subdivision on both keys and a change of position only on the second.

```json
{"changes":{"updated":[{"keys":[1,2],"track":"mark"}]},"dry_run":true,"edits":1,"ok":true,"tracks":1,"version":1}
```

Both `edit` and `timeline` accept `--dry-run` without `-o`. No destination is written, even with `--force`. Use `"dry_run":true` in JSON. Validation still runs and failures keep their diagnostics. A preview omits the output SVG or project. To save and report changes together, replace `--dry-run` with `--changes -o mark.json`, or request `"fields":["project","changes"]` without `dry_run`.

A timeline preview includes `changes` by default. On a normal request, select it explicitly. It compares the input and final project by track ID. Empty categories are omitted and changes that cancel out return `{}`.

- `added` and `removed` list IDs. `reordered` is true if surviving tracks changed relative order. `timing` lists changed project timing fields. When project opacity changes, `opacity` lists the affected one-based key positions.
- `updated` lists each changed track with its changed `fields`, geometry `keys` and independent `channels`. Key indices are one-based positions. An insertion can also change the positions that follow it. A normalized SVG can differ in text while keeping the same outline.

Use `edit_paths` with `index` to change one key. A point edit produces cubic geometry. For lines, different commands or added anchors, enable `"repair":true` to reconcile the whole track. The same flag works on `add_key` and on `set_key` when replacing `svg`. Repair keeps the authored order, direction, timing and poses. It can subdivide matching curves, but incompatible viewBoxes, paint, path counts, contour counts or closures require a separate edit. Check the motion around an edited key with `validate --key-aware`.

## Keep replies small

The optional `fields` array works in `run`, individual batch items, Rust and MCP calls. Choose one or more distinct names from the command's result fields in the table below. This applies to `capabilities`, `describe`, `inspect`, `points`, `measure`, `edit`, `timeline`, `fix`, `animate`, `morph`, `export`, `import`, `score` and `validate`. The response always includes `version` and `ok`. `score`, `validate` and `morph` also keep `valid`. Failures keep the complete diagnostic. Omit `fields` for each command’s default result.

- Use `"fields":["project","warnings"]` when you plan to adjust the timing.
- Use `"fields":["svg","warnings"]` for the finished animation, as in [compact.json](compact.json).
- Use `"fields":["warnings"]` to check a proposed animation before requesting the asset. The engine still validates the timeline.

We measured the [play triangle](../examples/play-unsplit.svg) to [pause](../examples/pause.svg) request with `auto` enabled and a duration of 300 ms. The table counts only compact JSON responses, without the trailing newline, using the `o200k_base` tokenizer. Counts depend on the input and tokenizer.

| Animation result | Bytes | Tokens |
|---|---:|---:|
| Default, identical in 1.0 and 1.1 | 2,205 | 1,011 |
| Project and warnings | 1,078 | 478 |
| SVG and warnings | 1,223 | 559 |
| Warnings only | 96 | 26 |

In the 0.10.0 preview, the focused schemas took 100 tokens each for `capabilities` and `describe`, 284 for `preflight`, 283 for `export`, 609 for `animate`, 353 for `morph` and 2,325 for `timeline` including nested geometry recipes. The full command schema took 5,611 tokens. Cache it when you need several commands. GlyphTween runs without a tokenizer.

## Morph and check in one request

Run `glyphtween run docs/morph.json` for a [compact example](morph.json), or use `glyphtween schema --command morph` for the request schema. The operation matches geometry and paint, builds a timeline, and validates the exported SVG. The defaults are 300 ms, 13 samples and 128 px per tile. Optional inputs include `duration_ms`, `easing`, `map`, `align`, `frames` and `size`. Keep the request’s easing string within 64 KiB.

The default reply includes `svg`, `warnings`, `repairs` and `valid`. Request `project` explicitly in `fields` for the editable timeline. Branch on `ok` first, then on `valid`. A successful operation can still flag clipping or other issues. Warnings include matching decisions even if `valid` is true. The repair count is zero or one for a single geometry-repair pass, or the number of tracks produced by layered repair.

When a local file is the goal, the CLI avoids sending SVG data back to the model. For the [sun](../examples/sun.svg) to [moon](../examples/moon.svg) transition, these are measured output token counts with the tokenizer above.

| Operation | Tokens |
|---|---:|
| `morph` with SVG, project, warnings and repair count | 4,364 |
| Default in-memory `morph` | 1,821 |
| File CLI with `--validate -o target/day-night.svg --json` | 55 |
| In-memory `"fields":["repairs","warnings"]` | 48 |
| In-memory `"fields":["valid"]` | 13 |

## Direct and multiple exports

Version 1.1.1 adds direct export to `animate` and `morph`. With `-o`, the CLI infers `avd` from `.xml` and `zip` from `.zip`, ignoring case. Any other suffix selects SVG. Use `--format` to override inference. Without `-o`, `animate` still writes a project. The separate `export` command still defaults to SVG. Run `glyphtween spec avd` or substitute any of the eight format names for a short example.

```sh
glyphtween animate examples/play.svg examples/pause.svg -o icon.xml
glyphtween morph examples/plus.svg examples/minus.svg --format png-frames -o frames
```

Direct exports use the encoder defaults. For a static `vector` this means the first frame. Use a project with `export` to customize frame count, resolution, layout or frame time. For `morph`, `--frames` and `--size` still control validation. Validation samples the SVG motion before writing. Android export also checks that the target can represent the animation. `--strict-fidelity` checks the selected target, including support for native Android easing.

In JSON and MCP, set `format` to request one artifact from `animate`, `morph` or `export`. Read `xml` for `avd` and `vector`, `svg` for `sheet` and `svg`, `zip_base64` for `web` and `zip`, and `frames` for sequences. With an explicit target, `animate` omits the inline project unless `fields` requests it. Without a target, existing response defaults are unchanged.

Use `formats` for multiple artifacts from one compiled timeline. Read `outputs` by format name, including `outputs.avd` and `outputs.svg` in this example. The example uses compatible paths and the default 300 ms linear easing.

```json
{"command":"animate","from":"<svg viewBox='0 0 24 24'><path d='M4 4L20 4L12 20Z'/></svg>","to":"<svg viewBox='0 0 24 24'><path d='M4 20L20 20L12 4Z'/></svg>","formats":["svg","avd"]}
```

Supply one to eight distinct format names. The combined artifact data is limited to 32 MiB before JSON escaping. If any target fails, the request returns an error without partial results. Use one `format` for custom export options. `summary:true` omits artwork and still checks the requested targets. To receive a project alongside multiple artifacts, request `fields:["project","outputs","warnings"]` on creation.

## Generate, repair and verify

1. Inspect both SVGs. Use `normalize` with the same `viewBox` if their canvases differ.
2. Run `check`. On an incompatibility use `fix`, inspect its warnings, then repeat `check` with the two returned SVG strings. Stop when a retry repeats the same failure. Use the diagnostic code and path number to choose an explicit edit.
3. Request `animate` only after choosing the correspondence. Keep the returned `project` for further work. It contains the keyframes required to reproduce the animation.
4. Run [score](score.md) with an odd number of frames. Start with `"fields":["score","total_findings"]`. Request `findings` for repair hints and `project` to retrieve a verified improvement. Check `valid` even when `ok` is true. Use `frame` or `preview` only when you need images.
5. Export the verified project using the destination format. Save the returned text or decoded PNG bytes in the calling application.

For a short script, `auto` combines preparation and alignment with animation.

Use `"auto": true` with 2 to 256 `keyframes` for shared geometry across a sequence. For a pair, use `map` to set target path order and `align` to specify [subpath order and anchor pairs](alignment.md). The same rules work with `fix`, `morph` and automatic two-key `animate`. For three or more keys, use `states` to guide individual inputs. For example, `"states":[{"input":2,"map":[2,1]}]` swaps the second key’s two paths relative to the first. Omit rules for automatic matches. Identical SVG strings share constraints across holds and loops.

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
| `capabilities` | none | `package_version`, `project_versions`, `commands`, `formats`, `properties`, `timeline_ops`, `edit_ops`, `mcp`, `limits` |
| `spec` | optional space-separated `topic`, optional `schema` | `text` or a focused `schema` |
| `pipeline` | `project`, optional `ops`, validation and target options | `valid`, `compatible`, `validation`, `preflight`, optional `stage`, `changes`, `project` and the selected export result |
| `project-schema` | none | `schema` |
| `describe` | `project`, optional `track` and `channel` | `project_version`, `duration_ms`, `delay_ms`, `loop`, `tracks`, optional `opacity` and `generated_fades` |
| `preflight` | Export options plus optional `fidelity` and `strict_fidelity` | `format`, `compatible`, optional `diagnostic` or `fidelity` |
| `inspect` | `svg` | `paths`, `commands`, `subpaths`, `viewBox` |
| [`points`](geometry.md) | `svg` or v2 `project` with `track` and `index`, optional `path` and `subpath` | `path`, `subpath`, `paths`, `subpaths`, `viewBox`, `closed`, `segments`, `anchors` |
| [`measure`](geometry.md) | `svg` or v2 `project` with `track` and optional `at`. Optional `path`, `subpath`, `distance`, `nearest` | `path`, `subpath`, `closed`, `segments`, `length`, `bounds`, `winding`, optional `point` and `nearest` |
| [`edit`](geometry.md) | `svg`, `ops` array, optional `dry_run` | `svg`, `edits`, `paths`, `warnings`, optional `dry_run` |
| [`timeline`](timeline.md#edit-a-project) | version 2 `project`, `ops` array for [channels](timeline.md#independent-property-timing), [layers](layers.md) and keyframes, optional `dry_run` or `suggest` | `project`, `edits`, `tracks`, optional `changes` and `dry_run`. Proposals return `ops`, `adjusted`, `changes` and `dry_run` |
| `normalize` | `svg`, optional `viewBox` array and `cubic` | `svg` |
| [`boolean`](path-ops.md) | `svg`, `operation` as `union`, `subtract`, `intersect` or `exclude` | `svg` |
| [`outline`](path-ops.md) | `svg` with at least one visible stroke | `svg` |
| `check`, `fix` | `from`, `to` | `paths` for check, or `from`, `to`, `warnings` for fix |
| `reverse`, `shift` | `svg`, `path`, optional `subpath`, plus `points` for shift | `svg` |
| `animate` | `from` and `to`, or a `keyframes` array of SVG strings, optional `states` for automatic sequences and `strict_fidelity` | `svg`, `project`, `warnings` by default, or requested artifacts |
| `morph` | `from`, `to`, optional `strict_fidelity` | `svg`, `repairs`, `warnings`, `valid`, optional `project` |
| `frame` | `project` or `svg`, `at` | Static `svg` |
| [`score`](score.md) | `project` or `svg`, optional `frames`, `size`, `allow_empty_ends`, `retries`, `reference_png`, `at`, `key_aware` | `score`, `valid`, `frames`, `clipped_frames`, `unexpected_empty_frames`, `self_intersections`, `findings`, `total_findings`, `reference_error`, `reference_at`, `original_score`, `selected`, `repaired`, `attempts`, optional `sampling` and `project` |
| [`validate`](key-quality.md) | `project` or `svg`, optional `frames`, `size`, `allow_empty_ends`, `key_aware` | `valid`, counts and `warnings`. With `key_aware` on v2 projects, `sampling`, `findings` and `total_findings` |
| `preview` | `project` or `svg` | `png_base64` |
| `export` | `project`, optional `format` or `formats` and `strict_fidelity` | `svg`, `xml`, `zip_base64`, `frames` or `outputs` (PNG frames use base64) |
| `migrate` | v1 `project` | v2 `project` |
| `import` | `source` as a [static SVG or VectorDrawable XML string](xml.md#agent-requests) | v2 `project`, `warnings` |

Use `format: "vector"` with `at` for static Android output. Use `frames` with `sheet`, `svg-frames` or `png-frames`. Only `sheet` accepts `columns` on export, and only `png-frames` accepts `size`. JSON frame exports allow up to 32 MiB of combined frame data including base64 expansion. For larger sequences, use the CLI's file exporter.

For time-based sampling use `fps` (1–120) in place of `frames`. [ZIP bundles](web.md) use `format` set to `web` or `zip` and an optional `fps`. The result contains `zip_base64`. To avoid sending archive data through an agent, use the file CLI with `--json` and read the output path and byte count.

## Use the Rust library

Add a path dependency pointing to your local GlyphTween checkout and a dependency on `serde_json` version 1. This example returns the same serialized success or error object as `glyphtween run`.

```rust
use serde_json::json;

fn main() {
    let request = json!({
        "command": "inspect",
        "svg": "<svg viewBox='0 0 24 24'><circle cx='12' cy='12' r='8'/></svg>"
    });
    let result = glyphtween::execute(request)
        .unwrap_or_else(|error| glyphtween::error_report(&error));
    println!("{result}");
}
```

## Optional MCP server

Both [GitHub release downloads](https://github.com/andzejsw/GlyphTween/releases/tag/v1.1.2) include MCP. From the checkout, install with `cargo install --path . --locked --features mcp`. Configure your stdio client once and reuse the server across calls. Use a client supporting the 2025-11-25 or 2025-06-18 initialization handshake.

```json
{
  "mcpServers": {
    "glyphtween": {
      "command": "glyphtween",
      "args": ["mcp", "--compact"]
    }
  }
}
```

The server exposes one tool named `glyphtween`. Pass the same request object as tool arguments. Parse `content[0].text` as JSON and check `isError` on failures. For full discovery and stateless requests, use `"args": ["mcp"]`. The 16 MiB line limit includes the protocol envelope. The default source build omits the MCP transport.

## Short references and replies in 1.1

Use the 1.1 release binary or build it from source with `cargo install --path . --locked --features mcp`.

```sh
glyphtween spec
glyphtween spec morph
glyphtween spec timeline scale_time set_key
glyphtween spec edit reverse
glyphtween spec session
glyphtween schema --command timeline --op scale_time --op set_key
```

With JSON or MCP, send `{"command":"spec","topic":"timeline scale_time"}` and read `text`. Rust callers can use `glyphtween::spec("timeline scale_time")`. Omit the topic for the short guide. Multiple names share their parent instructions. Use `all` for every signature. Brackets indicate optional inputs. Use `schema --command NAME` for exact types, limits and conditions.

To get a formal schema through MCP, use `{"command":"spec","topic":"timeline scale_time set_key","schema":true}`. Give one command followed by zero or more operations. This is equivalent to the last CLI example above. `edit`, `timeline` and `pipeline` support operation selection. Rust exposes `operation_schema(command, operations)`.

Choose `summary:true` for a status report. You can also choose exact result fields with `fields`. Use one selection method per request. Errors retain diagnostics, and validation status remains available. A report-only call does not save omitted artwork. For a local file, use `glyphtween morph a.svg b.svg --strict -o icon.svg --json`.

| Command | Summary |
|---|---|
| capabilities | Commands, formats, MCP support |
| animate, import | Warnings |
| morph | Validity, warnings, repairs |
| export | Format name or list |
| timeline | Counts, changes and any suggested operations |
| validate | Validity, frames, warnings and total findings when available |
| score | Score, validity, total findings and repair status |
| pipeline | Validation, preflight and changes, without artwork |

## Edit and export in one request

Send `pipeline` through JSON, batch, Rust or MCP. Pass a project object. Include an ordered `ops` array for v2 edits. Without edits the command also works on v1 projects. Run this example in the checkout from PowerShell.

```powershell
$project = Get-Content docs/two-tracks.json -Raw | ConvertFrom-Json
$ops = Get-Content docs/retime.json -Raw | ConvertFrom-Json
@{command='pipeline'; project=$project; ops=$ops; format='svg'; frames=17; key_aware=$true; strict_fidelity=$true} | ConvertTo-Json -Depth 100 -Compress | glyphtween run -
```

The command validates the edited timeline and checks the requested target. It accepts all eight export formats. Use `frames` and `size` for validation. For the output, use `export_frames` in place of the export command’s `frames`, and `export_size` in place of `size`. Options `at`, `columns` and `fps` work as in `export`. For example, use `"format":"png-frames","frames":31,"export_frames":5,"export_size":64` to validate 31 samples and return five 64 px tiles.

When `ok`, `valid` and `compatible` are true, read `svg`, `xml`, `frames` or `zip_base64` according to the selected format. For an editable result include `project` in `fields`. A blocked stage returns `stage` and detailed reports without an artifact or updated project, even with field selection. Check `validation.warnings` and `preflight.diagnostic`. Invalid input returns the normal error envelope.

## Compact requests in 1.1.3

Use `glyphtween mcp --icons` for a small tool listing with only `pair`, `avd` and `jobs`. This mode accepts compatible SVG text inline. Use `glyphtween mcp --compact` for stored assets, automatic repairs, editable projects or validation.

When the input schema advertises `jobs`, group any number of independent compatible pairs in a nonempty array. Each item must have exactly one `pair` or `avd` key. In compact mode you can use the current session's asset IDs.

```json
{"jobs":[{"avd":["a1","a2"]},{"pair":["a2","a1",200,"accelerate"]}]}
```

Read `results` in input order. A bad item sets the aggregate `ok` to false and includes its own error alongside successful exports. Retry only failed items. Send project edits and checked morph requests individually. A malformed group fails as a whole.

Both `mcp --icons` and `mcp --compact` enforce byte budgets. There is no fixed icon count.

- The request line including the JSON-RPC envelope can be up to 16 MiB. Before parsing, the server also checks an estimated 64 MiB budget for the JSON tree, including object and array overhead. Either limit returns JSON-RPC error `-32600`.
- The server processes icons in order and buffers up to 64 MiB of combined UTF-8 result text, measured before JSON-RPC escaping. Stored asset IDs can produce much larger results than their inputs. If the result exceeds the budget, the tool returns `BATCH_TOO_LARGE` without partial output.

Split an oversized batch and retry on the same connection. These budgets apply separately and do not cap total process memory.

With `glyphtween mcp --compact`, check for `pair`, `avd` and `ref` in the tool's input properties. Older servers still accept the named command form. The CLI, JSON API and plain MCP continue to use named commands. Run `glyphtween spec short` for the short reference.

Send one object per tool call. Use inline SVG strings, [stored asset IDs](#reuse-artwork-in-compact-mcp) or a mix of both. The server never opens a filename supplied in a request.

| Tool arguments | Result |
|---|---|
| `{"pair":["a1","a2"]}` | SVG, 300 ms, linear, without a duplicate project |
| `{"avd":["a1","a2","fast-out-slow-in"]}` | Android XML, 300 ms, named easing |
| `{"avd":["a1","a2",200,"accelerate"]}` | Android XML, 200 ms |
| `{"command":"morph","pair":["a1","a2"],"strict_fidelity":true}` | Checked SVG with validation status, repairs and warnings |
| `{"pair":["a1","a2"],"remember":true}` | Editable project ID and revision with warnings |
| `{"command":"validate","ref":["p1",1]}` | Short validation report |
| `{"command":"pipeline","ref":["p1",1],"ops":[{"op":"scale_time","factor":2}]}` | Edit, validation, preflight and updated revision on success |
| `{"command":"export","ref":["p1",2],"format":"avd"}` | Android XML for that revision |

Use the actual IDs and revision returned by the current connection. The last two array positions accept duration in milliseconds and easing, in that order. A third item alone can be either a duration or an easing name. Short forms also accept underscores in preset names, such as `fast_out_slow_in`. Unknown presets still fail.

Both shortcuts use `animate` by default. For validation during creation, specify `"command":"morph"`. Use `pair` with `format` or `formats` for other exports. The `avd` shortcut already selects Android XML. Avoid supplying the same input or timing option twice.

With `ref`, `validate` and `pipeline` without an explicit format return summaries by default. Pass `"summary":false` for full detail or use `fields` to request particular values. Explicit export formats still return the requested artwork. Validation and revision checks run before a project edit takes effect.

### File-based clients

Save the [Node.js adapter](../src/api/android-client.mjs) with `glyphtween spec android-client > android-client.mjs`. Use a UTF-8 shell. The host supplies an initialized client, approved local inputs and distinct output paths. Hand the model only the tool descriptor and approved names. A host that already has an action array can call `exportIcons(client, jobs, actions)` directly.

```js
import { androidTool } from './android-client.mjs';

const files = new Map([['play.svg', './play.svg'], ['pause.svg', './pause.svg']]);
const jobs = [{ files, output: './enter.xml' }, { files, output: './leave.xml' }];
const { tool, run } = androidTool(client, jobs);
// Advertise tool to the model. Pass its arguments to run.
const results = await run({
  actions: ['avd play.svg pause.svg 300 linear', 'avd pause.svg play.svg 200 accelerate']
});
```

Use one ordered action per job. The file adapter packs as many actions as fit in one request. It counts escaped UTF-8 bytes, reserves 1 KiB of the 16 MiB request for protocol overhead, and budgets 64 MiB for estimated input memory. It splits oversized batches automatically, including when a combined result is too large. A single oversized job fails individually. It caches shared inputs within a batch, preserves per-file errors and refuses overwrites. Keep sources stable until it finishes. Every new invocation reads them again. Only the host controls paths. Never execute action strings in a shell. For names containing spaces, pass tuples such as `["start icon.svg","end icon.svg",200,"accelerate"]` directly to `exportIcons`. Use `androidIcon(client, inputs, action)` for the raw XML with a map of SVG text or stored asset IDs.

For a remembered compact project, use `editIcon(client, ref, ops, output)` with its current reference. It runs one `pipeline` request, including validation and Android preflight. A blocked edit reports its failing stage. A successful edit advances the revision even if the subsequent local write fails. Keep the returned `ref` and retry only the export to a new path in that case.

The host chooses the output path. Return errors and warnings to the model. Compact sessions reuse the parsed geometry of up to eight small SVG pairs for timing changes. Exact source text and direction must match. The server still validates timing and generates a new export on each call, and discards the geometry after 15 minutes of inactivity on the next lookup.

Shorter messages reduce the text exchanged with the server. Total billed tokens also depend on tool discovery, model reasoning and retries.

## Compact MCP in 1.1

Launch the MCP-enabled executable with arguments `["mcp","--compact"]`. The same `glyphtween` tool advertises argument names and basic types. The server still checks the full request. Use plain `mcp` for full discovery and the stateless JSON contract. The following extensions require compact mode.

1. Pass a real project object to `describe` with `remember:true`. Read `project_id` and `revision`. You can also remember output from `animate`, `morph`, `import`, `migrate`, `timeline` or `pipeline`. A remembered morph or animation omits artwork by default. Explicit `format` or `formats` requests return the requested artifacts with the handle, unless `summary` or `fields` omits them.
2. Replace the inline project with both returned values on later calls. For example, if they are `p1` and `1`, send `{"command":"timeline","project_id":"p1","revision":1,"ops":[{"op":"scale_time","factor":1.5}]}`. Successful timeline edits and pipelines with edits advance the revision. Read the new revision. Dry runs, suggestions and failed checks leave it unchanged.
3. For an image-aware client, send `{"command":"preview","project_id":"p1","revision":2,"image":true,"frames":5}`. Parse the JSON receipt in `content[0].text` and display the PNG from `content[1]`. Omit `image` for the regular base64 JSON reply.
4. Send `get_project` with both values to retrieve the latest project before closing the session. Use `drop_project` with the same values to delete the entry. Neither operation accepts other arguments.

References belong to one server process. Discard client references after reconnecting. The server retains up to 16 projects and 16 MiB of serialized project data. It removes entries idle for 15 minutes on the next compact request. Handle `STALE_REVISION` by checking the most recent response before retrying. For `UNKNOWN_PROJECT`, reload your saved project. For `PROJECT_LIMIT`, drop an unused entry or use stateless calls. No command reads files from a request.

## Reuse artwork in compact MCP

With `glyphtween mcp --compact` in 1.1.1, store static artwork once. Send these as separate tool calls. Use the actual `asset_id` values from the first two replies in place of `a1` and `a2`.

```json
{"command":"store_asset","svg":"<svg viewBox='0 0 24 24'><path d='M4 4L20 4L12 20Z'/></svg>"}
```
```json
{"command":"store_asset","svg":"<svg viewBox='0 0 24 24'><path d='M4 20L20 20L12 4Z'/></svg>"}
```
```json
{"command":"morph","from_id":"a1","to_id":"a2","formats":["svg","avd"],"remember":true}
```

Use `asset_id` in place of a single `svg` argument, or mix one endpoint ID with inline artwork at the other endpoint. For Android VectorDrawable XML, use `source` in place of `svg` when storing. The server imports a static frame and checks that it can be normalized. Use `import` with `remember:true` when editable groups, clips or timing are needed. Reusable assets support the normalizer's SVG subset.

Assets are immutable. Repeated morphs can reuse normalized cubic geometry. A different target viewport requires fitting the second icon again. References are private to the server process, expire after 15 idle minutes, and are limited to 32 assets and 8 MiB of source plus normalized SVG. Send `{"command":"drop_asset","asset_id":"a1"}` to free one. On `UNKNOWN_ASSET`, store the original artwork again. On `ASSET_LIMIT`, drop unused assets. Project handles are independent.

## Measure text use

Run `python tools/tokens.py target/release/glyphtween` with an MCP build and Python's optional `tiktoken` package. On Windows append `.exe`. Token mode uses `o200k_base` and may download tokenizer data on first use. CI runs `--bytes` with the Python standard library. Both modes check the tool listing, a focused lookup and the text cost of six operations on two projects. They compare reports, SVGs and PNGs. Counts include arguments and text replies. Image viewing, model reasoning, client caching and protocol envelopes are outside this measurement.
