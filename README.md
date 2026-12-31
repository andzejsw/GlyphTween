<h1><img src="brand/glyphtween-animated.svg" width="52" height="52" align="absmiddle" alt=""> GlyphTween</h1>

[![Build and test](https://github.com/andzejsw/GlyphTween/actions/workflows/ci.yml/badge.svg)](https://github.com/andzejsw/GlyphTween/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-4f46e5)](LICENSE)

Turn two SVGs into an animated icon from the command line or with a coding agent. GlyphTween repairs mismatched paths, edits timelines and exports animations offline. It runs without a browser and provides a CLI, a Rust library and an MCP server.

**[Download the latest release](https://github.com/andzejsw/GlyphTween/releases/latest)** · [Benchmark](#benchmark-against-shapeshifter) · [Quick start](#quick-start) · [Agent workflows](#agent-workflows) · [CLI examples](docs/cli.md)

![Play to pause, menu to close and plus to minus. Each looping animation appears beside five frames.](docs/gallery.svg)

## Benchmark against ShapeShifter

DeepSeek Flash AI agents completed nine identical Android XML export tasks using [GlyphTween v1.1.3](https://github.com/andzejsw/GlyphTween/tree/e9c534a4697880989d24399f2b622bac3ba4d243) CLI, GlyphTween MCP and [ShapeShifter v2.0.0](https://github.com/alexjlockwood/ShapeShifter/tree/c6382eba84522b8a08fb5275e823cea920a6efa0) in Chrome on Windows x64.

To isolate application performance, we replayed the recorded agent actions with timing instrumentation. Each CLI and browser task was repeated three times, alternating execution order. AI reasoning and model response times are excluded from the results.

Across **27 pairs**, the CLI took **7.533 ms** at the median and the automated browser took **2,021.131 ms**. The resulting **268.30×** ratio includes startup, UI automation and file saving. For importing the artwork and building the animation alone, the ratio was **11.93×**.

![Median export times for GlyphTween CLI and ShapeShifter in Chrome across 27 paired replays, with a breakdown by stage.](docs/benchmark.svg)

<details>
<summary>Replay timings by stage and test method</summary>

| Stage | GlyphTween CLI | ShapeShifter | Time saved | Time ratio |
|---|---:|---:|---:|---:|
| Application startup | 4.465 ms | 424.238 ms | 419.773 ms | 95.01× |
| Animation processing | 1.131 ms | 13.500 ms | 12.369 ms | 11.93× |
| XML serialization | 0.057 ms | 0.700 ms | 0.643 ms | 12.24× |
| File saving | 0.555 ms | 84.162 ms | 83.607 ms | 151.59× |
| Other execution and UI overhead | 1.234 ms | 1,498.672 ms | 1,497.438 ms | 1,214.68× |
| **Total application time** | **7.533 ms** | **2,021.131 ms** | **2,013.598 ms** | **268.30×** |

The chart shows the median of each stage. Time saved uses the difference between the displayed medians. Ratios divide the unrounded browser median by the unrounded CLI median. Stage medians can come from different trials, so they need not add up to the median total.

The browser took more than 270 times the CLI time in **6 of 27 pairs**. The three rounds had median time ratios of 262.65×, 248.69× and 275.48×. All rounds count toward the overall result.

Startup ends when the CLI enters Rust `main` or the editor's Import button becomes visible. Playwright drove a local build in headless Chrome 159. It waited for the first path and then the Morph button after pasting the two SVGs. There were no fixed paste delays. All 54 replay outputs matched their reference XML files byte for byte.

The nine tasks used three transitions, each repeated three times. They were play to pause (300 ms, linear), plus to minus (300 ms, fast-out-slow-in) and square to diamond (200 ms, accelerate). The reference exports passed timing, easing and endpoint checks and compiled and linked with Android SDK 36.

</details>

<details>
<summary>Windows launcher and persistent MCP performance</summary>

These measurements use commands and actions recorded during the same DeepSeek agent sessions, isolating Windows startup performance and persistent MCP execution time.

**Windows launcher.** For file inputs, Node.js used `windowsHide: true` and `stdio: ['inherit', 'pipe', 'pipe']`. In 60 paired tests per build, we changed only stdin and alternated the launch order. Both builds used GlyphTween 1.1.3. Keep stdin piped when passing requests through it.

| Median time | Piped stdin | Inherited stdin | Reduction |
|---|---:|---:|---:|
| Startup to Rust `main` (instrumented) | 11.487 ms | 3.774 ms | 67.15% |
| Complete export (regular binary) | 14.232 ms | 6.546 ms | 54.01% |

**Persistent MCP.** We started [`glyphtween mcp --icons`](docs/agents.md#optional-mcp-server) 30 times. Median startup and handshake took **4.181 ms**. The first export including startup took **5.443 ms** at the median. The 270 subsequent exports had a median of **1.050 ms** including file reads, the MCP round trip and saving the XML. All 300 exports matched the CLI output byte for byte.

</details>

## Quick start

Extract the Windows x64 ZIP or Linux x64 tarball and put the executable on your PATH. Both downloads include MCP and an `AGENTS.md` guide. You can [verify the download](docs/verification.md#install-or-check-a-build) or [build from source](#build-from-source).

The [sample icons](examples) are in the repository. Run this command from the repository root, or replace both paths with your own SVG files.

```sh
glyphtween animate examples/play.svg examples/pause.svg --duration 300 -o animation.svg
```

The [animated SVG](docs/play-pause.svg) plays once and holds the last frame. Add `--loop` for continuous playback. Use `animate` for compatible paths and `morph` to align different shapes automatically.

### Direct export

```sh
glyphtween morph examples/play.svg examples/pause.svg -o icon.xml --strict --json
glyphtween animate examples/plus.svg examples/minus.svg -o frames.zip
```

With `-o`, the file extension selects the output. Use `.xml` for an Android AnimatedVectorDrawable, `.zip` for SVG frames or `.svg` for an animated SVG. Use `--format` to select [another export format](docs/cli.md#export-for-an-app-or-game).

## Agent workflows

Run `glyphtween spec` for the short command guide. For repeated work, [configure your MCP client](docs/agents.md#optional-mcp-server) once and keep the connection open.

| Task | Use |
|---|---|
| Animate compatible inline SVG pairs | `glyphtween mcp --icons` with `pair` for SVG or `avd` for Android XML |
| Reuse artwork or edit a timeline | `glyphtween mcp --compact` with [stored assets](docs/agents.md#reuse-artwork-in-compact-mcp) and [project revisions](docs/agents.md#edit-and-export-in-one-request) |
| Run independent CLI requests | `glyphtween batch requests.json` with an [array of requests](docs/agents.md#connect-a-tool) |
| Export Android files from Node.js | `glyphtween spec android-client` for the [local file adapter](docs/agents.md#file-based-clients) |

### Compact MCP requests

Group independent exports in one `jobs` array. In compact mode, replace `a1` and `a2` with IDs returned by `store_asset` on the same connection.

```json
{"jobs":[{"pair":["a1","a2"]},{"avd":["a1","a2",200,"accelerate"]}]}
```

The first result is a 300 ms SVG animation with linear easing. The second is a 200 ms Android animation with accelerating motion. Check each result for errors. [Batch limits](docs/agents.md#compact-requests-in-113) depend on request size and memory use. For several outputs from the same animation, request [multiple formats](docs/agents.md#direct-and-multiple-exports) in one call.

[Agent guide](docs/agents.md) · [Windows launcher](docs/agents.md#windows-launcher-for-nodejs) · [Rust API](docs/agents.md#use-the-rust-library) · [Compatibility and errors](docs/compatibility.md)

## Working with artwork

| [Spinner](docs/spinner.json) | [Draw a checkmark](docs/checkmark.json) | [Layered sunrise](docs/layers.json) |
|:---:|:---:|:---:|
| <img src="docs/spinner.svg" width="92" alt="Indigo spinner"> | <img src="docs/checkmark.svg" width="92" alt="Emerald checkmark"> | <img src="docs/layers.svg" width="92" alt="Sun rising behind the mountains"> |

### Prepare ordinary SVG icons

Use `inspect` to see the paths in a file and `normalize` to flatten groups, transforms and basic shapes. Give both icons the same viewBox. If their outlines still differ, [repair the paths](docs/cli.md#repair-mismatched-paths) or [edit individual points](docs/geometry.md).

[Supported SVGs](docs/cli.md#which-svgs-work) · [Normalization](docs/cli.md#prepare-ordinary-svg-icons) · [Strokes and overlaps](docs/path-ops.md) · [Android and clipped SVG import](docs/xml.md)

### Check motion and generate previews

![Seven frames from a golden sun to an indigo crescent](docs/sun-moon.png)

```sh
glyphtween morph examples/sun.svg examples/moon.svg --duration 400 --validate -o day-night.svg --json
glyphtween preview day-night.svg --frames 7 --columns 7 --size 96 -o preview.png
```

Check `valid` and `warnings` in the JSON report and review the intermediate frames. Sampled checks can miss brief defects. Use [key-aware validation](docs/key-quality.md) for short intervals and [scoring](docs/score.md) to compare repairs.

### Export for an app or game

Save a project to adjust [keyframes](docs/timeline.md), [layers](docs/layers.md) or [easing](docs/timeline.md#custom-easing-and-approximations) before export. The same project can produce Android XML, a sprite sheet, individual frames or a [web bundle](docs/web.md).

```sh
glyphtween animate examples/play.svg examples/pause.svg --project icon.json
glyphtween export sprites.svg --project icon.json --format sheet --frames 12 --columns 4
glyphtween export frames --project icon.json --format png-frames --size 96
```

For Android, review [conversion limits](docs/xml.md#android-output) and follow the [SDK verification steps](docs/cli.md#export-for-an-app-or-game).

## Build from source

With [stable Rust](https://rustup.rs/) installed, extract the source archive from the [latest release](https://github.com/andzejsw/GlyphTween/releases/latest) and run these commands from its root.

```sh
cargo install --path . --locked --features mcp
glyphtween check examples/play.svg examples/pause.svg --json
```

Omit `--features mcp` for the CLI alone. See [build checks](docs/verification.md) for platform support and testing.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
```

When contributing a fix, include a small SVG pair that reproduces the problem and a regression test. The tests parse exported XML and render samples with [resvg](https://github.com/linebender/resvg). Normalization tests compare 192 × 192 images with a 1.5% error budget.

Inspired by [ShapeShifter](https://github.com/alexjlockwood/ShapeShifter). GlyphTween is an independent Rust implementation of [SVG path interpolation](https://www.w3.org/TR/SVG2/paths.html#TheDProperty).

[Release history](https://github.com/andzejsw/GlyphTween/releases) · [MIT license](LICENSE)
