# Using GlyphTween from an agent

Use an existing GlyphTween tool connection for repeated work. Keep one [compact MCP](docs/agents.md#compact-mcp-in-11) process open with `glyphtween mcp --compact`. Pass SVG text or store shared artwork once with `store_asset`. When the tool advertises `pair` and `avd`, use one object like `{"avd":["a1","a2",200,"accelerate"]}` with the returned IDs. Use `pair` for SVG. Omit default timing (300 ms, linear). See `spec short`.

For editable work set `"remember":true` once on `pair`. Pass the returned `project_id` and latest `revision` as `"ref":["p1",1]` on later commands. Use `summary:false` for details and `image:true` for previews. Save before disconnecting. Older compact servers accept named fields. Plain MCP takes inline inputs on every call.

For Android file exports with an existing Node.js MCP client, use [the adapter](docs/agents.md#file-based-clients) from `glyphtween spec android-client`. Read approved files in parallel with `readPair`, then use `androidIcon` with an action such as `avd play.svg pause.svg 300 linear`. Only the adapter accepts this action string.

For independent CLI jobs use one `glyphtween batch requests.json` with an array of inline requests. For several formats from one animation set `formats` on a single request. For one file pair use `glyphtween morph a.svg b.svg -o icon.xml --strict --json` or `animate` for compatible inputs. In Node.js on Windows use `stdio: ['inherit', 'pipe', 'pipe']` for file inputs. Keep stdin piped for JSON sent via stdin and for MCP.

Use `glyphtween spec` for the short guide or `glyphtween spec batch windows` for examples. In MCP request `{"command":"spec","topic":"session assets"}`. Run `python tools/tokens.py --bytes PATH_TO_MCP_BINARY` after changing discovery or response shapes.

Use the installed `glyphtween` executable or run `cargo run --locked --` followed by the same arguments in a checkout. All artwork processing is local. No browser, network service or Python runtime is needed for animation.

1. Cache `glyphtween capabilities` per executable version and feature set. Use `glyphtween spec timeline scale_time` for a single operation or `glyphtween schema --command NAME` for exact constraints.
2. Start a transition with `glyphtween animate a.svg b.svg --auto --project work.json`. To inspect or change a native project, use `glyphtween describe work.json` and preview the recipe with `glyphtween timeline work.json --ops changes.json --dry-run`. Replace `--dry-run` with `--changes -o edited.json` to save it. Use `measure work.json --track ID --at 0.5` for geometry in project coordinates. Migrate version 1 projects before timeline edits.
3. Validate version 2 artwork with `glyphtween validate edited.json --strict --frames 17 --key-aware --json`. Check a PNG contact sheet or `score` for difficult transitions. A clean sample report cannot prove artistic intent.
4. Check the target with `glyphtween preflight edited.json --format avd`. Read `compatible` and any `diagnostic` before using `glyphtween export icon.xml --format avd --project edited.json`. Use matching export options in both calls. For SVG, use `--format svg`.
5. Prefer a new output file. Use `--force` only when replacing a known output intentionally.

For small edits, inspect one channel with `glyphtween describe work.json --track mark --channel trim_end` and use [one-based key edits](docs/trim-key.json). Use [measure](docs/geometry.md) to locate points and [track operations](docs/project-artwork.md) to morph, align or combine layers. Add `--fidelity` to preflight for timing and generated fade notices. Use `points work.json --track mark --index 2` to inspect local anchors. With [`timeline --suggest`](docs/agents.md#request-a-repair-proposal), check `adjusted` and replay only the returned `ops` against the same project. Use `--strict-fidelity` during creation and export to reject automatic fades and timing approximations. For old projects without fade history, check the original creation warnings. See [integration compatibility](docs/compatibility.md).

For file-free calls, send a JSON object to `glyphtween run -` or the optional MCP tool. Supply SVG strings and project objects directly. Use `fields` to select small results where supported. Send independent jobs through `batch`. Read each response's `ok` and branch on stable error codes. Check `valid` separately for sampled quality. See [agent examples](docs/agents.md) and [edit operations](docs/timeline.md#edit-a-project).

When changing the Rust implementation, run `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets --all-features -- -D warnings` and `cargo test --locked --all-features`. Verify affected commands in both the default and MCP builds. Keep JSON responses compatible with version 1 and existing native project formats.
