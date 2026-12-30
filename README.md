# GlyphTween

[![Build and test](https://github.com/andzejsw/GlyphTween/actions/workflows/ci.yml/badge.svg)](https://github.com/andzejsw/GlyphTween/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-4f46e5)](LICENSE)

Animate SVG icons from a terminal, a coding agent or a build script. GlyphTween is a Rust CLI and library that runs offline without a browser. It can repair mismatched paths, build layered timelines, check motion and export assets.

**[Download GlyphTween v1.1.2](https://github.com/andzejsw/GlyphTween/releases/tag/v1.1.2)** for Windows x64 or Linux x64. Both builds include the CLI and the [MCP server](docs/agents.md#optional-mcp-server). No Rust installation is needed to run them.

An agent can [morph groups, find a hold and split a drawing into tracks](docs/project-artwork.md), [fit or simplify a curve](docs/geometry.md#fit-and-simplify-a-contour) and [check fidelity after reopening a project](docs/agents.md#plan-a-small-edit). See the [integration contract and troubleshooting guide](docs/compatibility.md) before upgrading an automation.

![A looping preview alongside five samples of play to pause, menu to close, and plus to minus](docs/gallery.svg)

```sh
glyphtween animate examples/play.svg examples/pause.svg --duration 300 -o animation.svg
```

The [result](docs/play-pause.svg) contains a path and an SVG `<animate>` element. It plays once for 300 milliseconds and holds the last frame. Viewers without SVG animation support show the starting icon. The gallery above loops for comparison.

[Agent API](docs/agents.md) · [Point editing](docs/geometry.md) · [Timelines](docs/timeline.md) · [Android and clipped SVG](docs/xml.md) · [Release checks and limitations](docs/verification.md)

## Benchmark against ShapeShifter

### Live AI runs

DeepSeek Flash completed nine Android XML exports in **27.536 s** with the [GlyphTween 1.1.2 CLI](https://github.com/andzejsw/GlyphTween/tree/36e71962865809c0e4db2f1074716e4be864731c) and **95.477 s** with [ShapeShifter 2.0.0](https://github.com/alexjlockwood/ShapeShifter/tree/c6382eba84522b8a08fb5275e823cea920a6efa0) in automated Chrome. In this Windows x64 test, the CLI workflow was **3.47× faster end to end** and used **75.93% fewer tokens**.

| Workflow | Median app time per export | Total tokens | Total time including AI |
|---|---:|---:|---:|
| GlyphTween CLI | 8.835 ms | 4,232 | 27.536 s |
| ShapeShifter | 1,800.205 ms | 17,584 | 95.477 s |
| GlyphTween MCP | 1.787 ms | 4,629 | 28.845 s |

**Application time** excludes the model and its runner. The CLI test launched a new process per export. The editor test opened a fresh Chrome session per export. Browser startup, UI automation and the file download account for most of the **203.76×** difference between their medians. The MCP client reused one server across all nine requests.

![Windows benchmark with live AI runs above separate instrumented replays. The replays took 7.326 ms per CLI export and 2,035.550 ms per ShapeShifter export at the median.](docs/benchmark.svg)

### Instrumented replays

We replayed the same actions with timing markers in both applications **without calling the model**. The animated bars show the median replay times on a shared, real-time scale. The full workflow took **7.326 ms** in GlyphTween and **2,035.550 ms** in ShapeShifter (**277.85×**). Importing the artwork and building the animation took **1.081 ms** and **13.800 ms** respectively (**12.77×**).

<details>
<summary>Replay timings by stage and test method</summary>

| Stage | GlyphTween CLI | ShapeShifter | Time saved | Speedup |
|---|---:|---:|---:|---:|
| Application startup | 4.513 ms | 421.659 ms | 417.146 ms | 93.43× |
| Animation processing | 1.081 ms | 13.800 ms | 12.719 ms | 12.77× |
| XML serialization | 0.050 ms | 0.700 ms | 0.650 ms | 14.00× |
| File saving | 0.542 ms | 84.355 ms | 83.813 ms | 155.64× |
| Other execution and UI overhead | 1.234 ms | 1,499.617 ms | 1,498.383 ms | 1,215.25× |
| **Total application time** | **7.326 ms** | **2,035.550 ms** | **2,028.224 ms** | **277.85×** |

Each row shows the median of nine replays per tool. Time saved and speedup use the difference and ratio of the displayed medians. Stage medians can come from different runs, so they need not add up to the median total. All 18 replays reproduced their corresponding live XML files byte for byte.

Startup ends when the CLI enters Rust `main` or the editor's Import button becomes visible. Playwright drove a local build in headless Chrome 159. After pasting each SVG, it waited for the first path or the Morph button to appear. There were no fixed paste delays. File saving includes the browser download. Browser timer resolution was about 0.1 ms.

</details>

<details>
<summary>Live tasks, token accounting and output checks</summary>

On 30 December 2026, each workflow ran three transitions three times using the same inputs and task requirements. The transitions were play to pause (300 ms, linear), plus to minus (300 ms, fast-out-slow-in) and square to diamond (200 ms, accelerate). Each task used a fresh DeepSeek Flash session with high reasoning and a short guide for its interface.

Totals cover nine tasks per workflow, including model calls, connection and runner overhead, and application execution. The MCP total includes one server startup and handshake. Token counts include cached inputs.

| Time across nine tasks | GlyphTween CLI | ShapeShifter | GlyphTween MCP |
|---|---:|---:|---:|
| Runner startup | 12.253 s | 12.435 s | 12.247 s |
| Connection | 0.948 s | 1.199 s | 1.465 s |
| Model setup and dispatch | 5.476 s | 5.401 s | 5.412 s |
| Model calls | 7.974 s | 60.022 s | 8.829 s |
| Runner shutdown | 0.802 s | 0.863 s | 0.868 s |
| Application including startup | 0.081 s | 15.556 s | 0.022 s |
| Other runner time | 0.001 s | 0.002 s | 0.002 s |
| **Total with AI** | **27.536 s** | **95.477 s** | **28.845 s** |

Model calls include network and service latency. Rounding can affect the sums. All 27 tasks succeeded without retries. The exports passed timing, easing and endpoint checks and compiled and linked with Android SDK 36.

</details>

<details>
<summary>Separate Windows launcher and persistent MCP tests without AI</summary>

**Windows launcher.** For file inputs, Node.js used `windowsHide: true` and `stdio: ['inherit', 'pipe', 'pipe']`. In 60 paired tests per build, we changed only stdin and alternated the launch order. Inheriting stdin was faster in every pair. Both tests used GlyphTween 1.1.2. Keep stdin piped when passing requests through it.

| Median time | Piped stdin | Inherited stdin | Reduction |
|---|---:|---:|---:|
| Startup to Rust `main` (instrumented) | 12.656 ms | 4.279 ms | 66.19% |
| Complete export (regular binary) | 16.009 ms | 7.730 ms | 51.71% |

**Persistent MCP.** We started [`glyphtween mcp --compact`](docs/agents.md#optional-mcp-server) 30 times. Median startup and handshake took **4.474 ms**. The first export including startup took **5.885 ms** at the median. The 270 subsequent exports had a median of **1.038 ms** including file reads, the MCP round trip and saving the XML. All 300 exports matched the CLI output byte for byte.

</details>

## Compact requests in 1.1.3

Build this branch with `cargo install --path . --locked --features mcp`. Keep one server open. For compatible inline SVGs use `glyphtween mcp --icons`. For stored artwork and edits use `glyphtween mcp --compact`.

Group independent icons in one `jobs` array. The [batch limits](docs/agents.md#compact-requests-in-113) depend on request size and memory use. For example, after storing two SVGs in compact mode, substitute their returned IDs below.

```json
{"jobs":[{"pair":["a1","a2"]},{"avd":["a1","a2",200,"accelerate"]}]}
```

This returns an animated SVG and Android XML in order. Check each result. A single `pair` or `avd` also works on its own. Both default to 300 ms and linear easing.

For edits, remember a project and use one `pipeline` request to edit, validate and export. See [compact requests](docs/agents.md#compact-requests-in-113) or run `glyphtween spec short`.

Node.js hosts can get the [file adapter](docs/agents.md#file-based-clients) with `glyphtween spec android-client`. It groups independent actions by byte size, reuses shared inputs within each batch and saves XML locally. The model receives paths, warnings and per-file errors.

## Agent workflows in 1.1.2

For repeated work, configure your client to keep one [compact MCP session](docs/agents.md#optional-mcp-server) open. Store [shared SVGs](docs/agents.md#reuse-artwork-in-compact-mcp) once and edit a remembered project by ID and revision. Plain `glyphtween mcp` keeps the stateless interface.

For independent CLI jobs, [send one batch](docs/agents.md#choose-a-workflow) instead of starting one process per file. On Windows, the [Node.js launcher](docs/agents.md#windows-launcher-for-nodejs) can inherit stdin for file inputs. The caller controls this setting.

Both downloads include an `AGENTS.md` guide. Use the built-in `batch` and `windows` references for examples.

```sh
glyphtween spec
glyphtween spec batch windows
glyphtween spec timeline scale_time set_key
glyphtween batch requests.json
```

## Direct export in 1.1.1

```sh
glyphtween spec avd
glyphtween morph examples/play.svg examples/pause.svg -o icon.xml --strict --json
glyphtween animate examples/plus.svg examples/minus.svg -o icons.zip
```

Both commands export directly without saving a project. With `-o`, use .xml for an Android Animated Vector Drawable or .zip for a frame archive. Other names default to SVG. An explicit `--format` wins. For compatible paths, `animate` keeps the input path commands. `morph` automatically prepares the pair.

Agents can [request multiple formats](docs/agents.md#direct-and-multiple-exports) in one call or [reuse artwork](docs/agents.md#reuse-artwork-in-compact-mcp) across calls without resending SVG text.

## Morph and validate in one command

![Seven frames from a golden sun to an indigo crescent](docs/sun-moon.png)

```sh
glyphtween morph examples/sun.svg examples/moon.svg --duration 400 --auto --validate -o day-night.svg --json
```

In this [animation](docs/sun-moon.svg), the sun's disk changes shape and color while the eight rays fade out. The command writes the SVG to disk and sends a small JSON report to stdout. Check `valid` for sampling findings and read `warnings` for decisions worth reviewing.

`morph` prepares the two icons automatically. The explicit `--auto` flag is optional. Add `--validate` to sample the exported SVG before writing it, or `--strict` to stop without writing if any sample has a finding. Both default to 13 samples at 128 px, including the midpoint. Adjust with `--frames` and `--size`. Select a timing curve with `--easing`, for example `--easing anticipate-overshoot`.

## Give each property its own timing

![A looping badge at quarter speed, six stills and a chart showing when shape, color, rotation and opacity change](docs/channel-demo.svg)

The square turns teal by 200 ms and finishes rotating at 300 ms. It starts to fade at 350 ms as the shape continues toward a diamond. The commands below export the original 500 ms animation.

```sh
glyphtween timeline docs/motion.json --ops docs/channels.json -o badge.json --json
glyphtween export badge.svg --project badge.json
```

Edit the [timing recipe](docs/channels.json) to change a single property without adding keys to the [shape](docs/motion.json). The timeline editor also supports [independent easing](docs/timeline.md#independent-property-timing), [clipping paths and group flattening](docs/layers.md).

## Draw a stroke while it changes shape

![Seven frames of an indigo dash growing into a teal checkmark](docs/trace.png)

In the [checkmark project](docs/trace.json), the two ends of the stroke move at different rates. The line bends as it grows, and [each axis](docs/axes.md) follows its own curve. Inspect the layer first, then check whether the Android exporter can represent it.

```sh
glyphtween describe docs/trace.json
glyphtween describe docs/trace.json --track mark --channel trim_end
glyphtween preflight docs/trace.json --format avd
glyphtween export trace.xml --project docs/trace.json --format avd
glyphtween preview docs/trace.json --frames 7 --size 96 --columns 7 -o trace.png
```

Check for `"compatible":true` before exporting. Use a [timing recipe](docs/intervals.md) to move keys, reverse one property, insert a pause or stagger several layers.

To change the last trim value without rewriting the other keys, use the [single-key recipe](docs/trim-key.json). Check the edited project at its key times and ask the SVG encoder which timing curves require approximation.

```sh
glyphtween timeline docs/trace.json --ops docs/trim-key.json -o short-trace.json --json
glyphtween validate short-trace.json --key-aware --json
glyphtween preflight short-trace.json --format svg --fidelity
```

An agent can [request a repair proposal](docs/agents.md#request-a-repair-proposal) before applying an edit. The example adds an anchor to one key and fades in the complete drawing. The proposal includes a compatible edit for the other key.

```sh
glyphtween points docs/trace.json --track mark --index 2
glyphtween timeline docs/trace.json --ops docs/proposal.json --suggest
```

For [layer operations](docs/project-artwork.md), select existing track IDs to morph two shapes, cut a hole, center artwork or distribute a selection. The [validation guide](docs/key-quality.md) shows how to find a defect that falls between evenly spaced frames.

## Try it locally

Download the ZIP for Windows or the tarball for Linux. Extract the archive and open a terminal in the extracted folder. Run `./glyphtween --version` on Linux or `.\glyphtween.exe --version` in PowerShell. Use that same local path or put the executable on your PATH. The example icons and project files below live in the source checkout. Binary downloads include a short agent guide, the executable, a checksum and license notices. See [verification](docs/verification.md) for checksums and a smoke test.

### Build from source

With [stable Rust](https://rustup.rs/) and Git installed, run the following commands.

```sh
git clone https://github.com/andzejsw/GlyphTween.git
cd GlyphTween
git switch --detach refs/tags/v1.1.2
cargo install --path . --locked --features mcp
glyphtween check examples/play.svg examples/pause.svg --json
glyphtween animate examples/play.svg examples/pause.svg --duration 300 -o animation.svg
```

Omit `--features mcp` to build the CLI alone. From a checkout, use `cargo run --locked --features mcp --` in place of `glyphtween`. The [CI workflow](https://github.com/andzejsw/GlyphTween/actions/workflows/ci.yml) tests the downloadable builds on Windows and Linux. macOS is available as an on-demand CI check.

| Transition | Source | Target | 300 ms export |
|---|---|---|---|
| Play → pause | [play.svg](examples/play.svg) | [pause.svg](examples/pause.svg) | [play-pause.svg](docs/play-pause.svg) |
| Menu → close | [menu.svg](examples/menu.svg) | [close.svg](examples/close.svg) | [menu-close.svg](docs/menu-close.svg) |
| Plus → minus | [plus.svg](examples/plus.svg) | [minus.svg](examples/minus.svg) | [plus-minus.svg](docs/plus-minus.svg) |

## Prepare ordinary SVG icons

```sh
glyphtween inspect examples/pin.svg --json
glyphtween normalize examples/pin.svg --view-box "0 0 24 24" --cubic -o pin-24.svg
```

`inspect` counts paths, subpaths and commands after conversion without writing a file. `normalize` converts circles, ellipses, rectangles including rounded corners, lines, polygons, polylines and paths into absolute path data. It flattens nested groups, inherited presentation attributes, simple inline styles and affine transforms.

Use `<defs>` and `<use href="#id">` to reuse a shape or group in the same file. Normalization expands nested and forward references, including `xlink:href`, with the instance's position, transforms and inherited paint. Each ID must be unique. External or circular references, `<symbol>`, instance sizing with `width` or `height`, and opacity on a whole instance are unsupported. The limits are 64 levels, 16,384 element visits and 16 MiB of referenced markup.

The optional viewBox centers the artwork and fits it uniformly. Use the same target on both inputs to align different canvases. Arcs are approximated with cubic Bézier segments. Add `--cubic` to elevate lines and quadratic curves as well. A normalized pair can still need different point counts or ordering corrected.

Use unitless or pixel lengths. If the viewBox is missing, provide positive pixel dimensions. Convert text to outlines and inline stylesheet rules first. For skewed or unevenly scaled strokes, convert the stroke to a filled outline first. GlyphTween rejects features it cannot flatten faithfully, including group opacity, masks, filters and external references.

## Work with overlapping paths and strokes

The [two lenses](docs/lenses.svg) use local CSS classes. Compute their shared area or cut the second lens out of the first. Convert the [route](docs/route.svg) into a filled silhouette for a morph or a nonuniform scale.

```sh
glyphtween boolean docs/lenses.svg --operation intersect -o overlap.svg --json
glyphtween boolean docs/lenses.svg --operation subtract -o crescent.svg --json
glyphtween outline docs/route.svg -o silhouette.svg --json
```

Choose `union`, `subtract`, `intersect` or `exclude`. Operand order follows the document. The result uses the first shape's fill. [Path operations](docs/path-ops.md) explain curve precision, limits and paint handling. [Embedded styles](docs/styles.md) work with SVG normalization and import without network access.

## Import a clipped SVG or Android drawable

<img src="examples/horizon.svg" width="72" alt="Sunset clipped to a circle">

```sh
glyphtween import examples/horizon.svg -o horizon.json --json
glyphtween export horizon.xml --project horizon.json --format vector
glyphtween import examples/needle.xml -o compass.json --json
glyphtween export compass.svg --project compass.json
```

Static imports produce an editable one-second timeline. In the [landscape](examples/horizon.svg), the sky, sun and hills share a circular clip. Move the sun by editing one keyframe and the clip stays in place. The [XML guide](docs/xml.md) covers this animation, Android attributes and supported conversions.

## Edit a shape by its points

Give the play triangle a two-unit gap before it turns into pause bars. Inspect its three anchors, then apply [five edits](docs/edit.json) in one pass. Two new points mark the cut, a split makes two paths, and translations move the halves apart.

```sh
glyphtween points examples/play-unsplit.svg
glyphtween edit examples/play-unsplit.svg --ops docs/edit.json -o split.svg --json
glyphtween morph split.svg examples/pause.svg --strict -o split-pause.svg --json
```

Use `glyphtween measure examples/play.svg --nearest 12,12` to locate the closest point on the first contour. The [geometry guide](docs/geometry.md) covers length, bounds, winding, bending a segment, Bézier handles, subdivision and contour edits. The JSON API, batch runner and MCP tool accept the same edit arrays. A failed operation identifies its index and leaves the destination untouched.

### Edit a single animation key

The [recipe](docs/edit-key.json) inserts a point halfway along the checkmark’s second segment and moves it on key 2. The first key gets the same subdivision to keep the morph compatible. Preview the changes, save a new project and measure the result halfway through playback.

```sh
glyphtween timeline docs/trace.json --ops docs/edit-key.json --dry-run
glyphtween timeline docs/trace.json --ops docs/edit-key.json --changes -o mark.json
glyphtween measure mark.json --track mark --at 0.5 --nearest 10,10
glyphtween validate mark.json --key-aware --frames 17 --json
```

[Previewing edits](docs/agents.md#preview-an-edit) works in the CLI, Rust, batch JSON and MCP. You can also [import layers, outline a stroke or morph during a hold](docs/project-artwork.md) in an existing project.

## Repair mismatched paths

```sh
glyphtween animate examples/play-unsplit.svg examples/pause.svg --auto -o repaired.svg
glyphtween fix examples/play-unsplit.svg examples/pause.svg --output-dir fixed
glyphtween check fixed/from.svg fixed/to.svg --json
```

`--auto` fits icons to the first viewBox, converts shapes to cubic curves and matches outlines. For a pair it compares corners, positions and tangents before splitting curves to align commands. The `fix` command saves both repaired endpoints for inspection and reuse. Warnings on stderr flag ambiguous matches. Check an intermediate frame before shipping a complex morph.

The `fix` command produces two strictly compatible paths. It can split a single convex filled polygon to match two separated convex polygons, as with the gap between the pause bars. Automatic alignment accepts up to 128 subpaths per path and 1,024 curves per subpath including closure.

For pairs with changing paint or different path counts, use `morph` or `animate --auto`. They can interpolate fill and stroke colors, paint opacity, path opacity and stroke width. Extra paths fade in or out. Unmatched filled outlines can grow from or shrink to a point. Disjoint stroke components can fade separately. The layered fallback allows 128 tracks.

Overlapping strokes stay in one path when an extra contour can shrink invisibly. A butt cap disappears at zero length. Round caps can hide inside existing strokes, including covered points along cubic curves, and square caps can hide on straight horizontal or vertical runs. If a cap could protrude or paints cannot interpolate, the tool warns and can crossfade the compound. Check the midpoint for changes in opacity.

To keep an editable timeline instead of writing the animated SVG directly, use `glyphtween animate examples/sun.svg examples/moon.svg --auto --project day-night.json`. Plain `animate` and `check` retain strict compatibility checks. Use explicit colors when interpolating between `currentColor` and a fixed color. Match the fill rule, line cap and join on visible paints.

For disjoint filled targets, GlyphTween matches paths with the same paint as a group. It minimizes total squared movement of the paths' bounding boxes, accounting for subpath counts and closure. An ambiguous assignment produces a warning. A group with more than 128 paths falls back to stable ordering by subpath count and closure. Strokes and overlaps retain document order.

Use `--map 2,1` to swap target paths in a pair. This can affect paint order. For finer control, `--align docs/align.json` sets the target subpath order and pins specific anchors. Both options work with `fix`, `morph` and two-input `animate --auto`. For three or more inputs, `animate --auto --states rules.json` maps selected states and pins their anchors relative to the first icon. See [alignment and limits](docs/alignment.md).

```sh
glyphtween reverse examples/play.svg --path 1 --subpath 2 -o reversed.svg
glyphtween shift examples/pause.svg --path 1 --subpath 2 --points 2 -o shifted.svg
```

Edits address one path and one subpath, both indexed from 1. The default subpath is 1. Shifting rotates the starting vertex of a closed outline. Reversing changes direction and can change which regions are holes under the nonzero fill rule.

## Build a timeline

```sh
glyphtween animate examples/play.svg examples/pause.svg examples/play.svg --duration 600 --easing ease-in-out --loop -o loop.svg
glyphtween animate examples/play-unsplit.svg examples/pause.svg examples/play-unsplit.svg --auto --duration 700 --project cycle.json
glyphtween export chevrons.svg --project docs/two-tracks.json
```

Provide 2 to 256 icons for an evenly spaced sequence. Add `--auto` to align the entire sequence and fade missing paths. Each intermediate icon has one set of points shared by both neighboring intervals. For explicit key times, parallel tracks, delays or custom easing, see the [timeline guide](docs/timeline.md).

### Animate layers

Use a [timeline recipe](docs/timeline.md#edit-a-project) to edit tracks, retime a keyframe or add independent property keys. This example lengthens the chevron animation and changes when the lower chevron starts.

```sh
glyphtween timeline docs/two-tracks.json --ops docs/retime.json -o retimed.json --json
glyphtween validate retimed.json --frames 11 --strict --json
glyphtween export retimed.svg --project retimed.json
```

| [Spinner](docs/spinner.json) | [Draw a checkmark](docs/checkmark.json) | [Layered sunrise](docs/layers.json) |
|:---:|:---:|:---:|
| <img src="docs/spinner.svg" width="92" alt="Indigo spinner"> | <img src="docs/checkmark.svg" width="92" alt="Emerald checkmark"> | <img src="docs/layers.svg" width="92" alt="Sun rising behind the mountains"> |

```sh
glyphtween export sunrise.svg --project docs/layers.json
glyphtween frame --project docs/checkmark.json --at 0.6 -o drawing.svg
```

## Inspect a transition without a browser

Omit `-o` to save a self-contained project. Export or sample it later, even after moving the original SVGs.

```sh
glyphtween animate examples/menu.svg examples/close.svg --duration 300
glyphtween frame --at 0.5 -o halfway.svg
glyphtween export menu-to-close.svg
```

- `--at` is a fraction from 0 to 1. At 0.5 each coordinate and curve control point is halfway between its two values.
- `--duration` takes a positive whole number of milliseconds and defaults to 300.
- The default project is `animation.glyphtween.json` in the working directory. Use `--project FILE` with `animate`, `frame` and `export` to isolate concurrent jobs.
- Direct export with `animate -o FILE` skips the project. Existing files are protected unless you pass `--force`.

## Export for an app or game

```sh
glyphtween animate examples/play.svg examples/pause.svg --project icon.json
glyphtween export sprites.svg --project icon.json --format sheet --frames 12 --columns 4
glyphtween export frames --project icon.json --format png-frames --size 96
glyphtween export play_pause.xml --project icon.json --format avd
glyphtween export web.zip --project icon.json --format web --json
glyphtween export frames.zip --project icon.json --format zip --fps 60
```

| Format | Destination |
|---|---|
| `svg` | One standalone animated SVG. This is the default. |
| `sheet` | One SVG grid of static frames in playback order. Each tile keeps its own viewport and clipping paths. |
| `svg-frames` or `png-frames` | A directory with `frame-000`, `frame-001`, etc. PNG tiles are square with a transparent background. |
| `vector` | Android VectorDrawable XML. Use `--at 0.5` for the midpoint or omit it for the initial frame. |
| `avd` | Android AnimatedVectorDrawable XML with the vector and animators in one drawable resource. |
| `web` | A ZIP with HTML, CSS, SVG spritesheets and a JSON manifest. |
| `zip` | A ZIP with numbered SVG frames and a JSON manifest. |

Frame sequences and sheets include both endpoints. Choose 2–120 samples with `--frames` (default 12). PNG size is 16–1,024 pixels. The exporter checks destinations before writing the sequence. Use `--force` to replace existing frame files.

For time-based sampling, use `--fps 1` through `--fps 120` in place of `--frames`. The time grid includes the exact endpoint, even for a shorter final interval. Both [ZIP formats](docs/web.md) default to 30 and 60 fps in one file. Generation works offline without opening a browser. Use `--json` on file exports for a compact receipt.

For Android, place the generated XML in `res/drawable`. The exporter supports static and animated clip paths, stroke trims, miter limits, cubic timing and whole-vector opacity. It converts fractional key times to whole milliseconds while preserving total duration. Use explicit colors. Clip unions, even-odd clipping, some group fades and multi-interval loops have [conversion limits](docs/xml.md#android-output).

The Linux CI job compiles and links sample drawable resources with AAPT2. To run that check locally, set `AAPT2` and `ANDROID_JAR` to the corresponding Android SDK files and run `cargo test --locked --test android -- --ignored`.

## Score and repair a morph offline

The [twisted square](docs/twist.json) collapses halfway through because the two outlines start at opposite corners. Find the affected frame and try up to four alternative point mappings.

```sh
glyphtween score docs/twist.json
glyphtween score docs/twist.json --retries 4 -o fixed.json --summary
glyphtween validate fixed.json --frames 13 --strict --json
```

The first report identifies frame 7 of 13. The repair raises the score from 92 to 100 and keeps both endpoint images intact. GlyphTween writes the new project only when a candidate improves the measured result. Add `--reference expected.png --at 0.5` to compare a target frame. The [scoring guide](docs/score.md) covers the metrics, limits and compact JSON requests for agents.

## Check motion and generate previews

```sh
glyphtween validate docs/layers.svg --frames 13 --json
glyphtween preview docs/layers.json --frames 12 --columns 4 --size 128 -o sheet.png
```

Both commands accept a GlyphTween project or a standalone SVG exported by GlyphTween. They sample one cycle including both endpoints. An odd sample count includes the exact midpoint. The PNG sheet reads left to right, then top to bottom. Sizes range from 16 to 1,024 pixels per square tile, with 2 to 120 frames and a 16-megapixel sheet limit.

Validation reports likely viewport clipping, transparent frames and crossings within individual outlines. These are review hints. A deliberate fade, overshoot or self-crossing can trigger them. Use `--allow-empty-ends` for intentional fades to or from a transparent endpoint. Intermediate frames are still checked. The default exit status indicates whether analysis ran. Check `valid` in JSON or add `--strict` to return exit 3 for findings. A clean sample cannot rule out problems between frames. The offline sampler supports the animation subset emitted by GlyphTween.

## Preview a native project

```sh
glyphtween validate docs/orbit.json --frames 9 --strict --json
glyphtween preview docs/orbit.json --frames 9 --columns 3 -o orbit.png
glyphtween export orbit.svg --project docs/orbit.json
```

The [Orbit timeline](docs/orbit.json) contains the complete animation. `import` accepts static SVG and Android VectorDrawable XML. Existing GlyphTween projects remain editable, including projects converted with the [last development build that supported legacy `.shapeshifter` files](https://github.com/andzejsw/GlyphTween/tree/988ee7fb3942f26d0bbf70374502d45c3721134f).

## Integrate a coding agent

Start with [AGENTS.md](AGENTS.md) for a short workflow. Use the [agent guide](docs/agents.md) for inline requests, ordered batches, the Rust library and the optional MCP server. The same request works from stdin or a JSON file.

```sh
glyphtween capabilities
glyphtween schema --project
glyphtween run docs/inspect.json
glyphtween schema --command animate
glyphtween run docs/compact.json
glyphtween run docs/morph.json
```

The [compact example](docs/compact.json) builds two pause bars from one reusable rectangle. It requests `"fields": ["svg", "warnings"]` to leave the full project out of the reply. Omit `fields` for the default response.

## A repair loop for agents

Run `check --json` before generating an asset. For example, an ordinary play triangle has one outline, while a pause icon has two.

```sh
glyphtween check examples/play-unsplit.svg examples/pause.svg --json
```

```json
{
  "version": 1,
  "ok": false,
  "code": "SUBPATH_COUNT_MISMATCH",
  "path": 1,
  "from": 1,
  "to": 2,
  "hint": "examples/play-unsplit.svg -> examples/pause.svg: Found 1 versus 2 subpaths. Split or combine outlines to match the number and order of M commands."
}
```

Use `fix` above, or split the triangle into two touching pieces, one for each bar. Repeat the triangle tip to give the right piece four vertices. Compare [the original triangle](examples/play-unsplit.svg) with [the compatible version](examples/play.svg). The two look identical at the start.

```sh
glyphtween check examples/play.svg examples/pause.svg --json
# {"ok":true,"paths":1,"version":1}
```

Use the exit status to decide what to do next. Branch on `code` for specific repairs. The hint is for readers and may change. Path and command indices start at 1 and refer to normalized paths.

| Exit | Meaning | Next action |
|---|---|---|
| 0 | Compatible or successfully written | Export the icon or inspect frames. |
| 2 | Bad arguments, malformed input or invalid project | Correct the command or source file. |
| 3 | Unsupported feature, incompatible paths or strict validation findings | Review the flagged frames or adjust the input and recheck. |
| 4 | File error or existing destination | Check the path, permissions and overwrite policy. |

`check`, `inspect`, `import` and `validate` support `--json`. These commands in JSON mode and the `run`, `batch` and `schema` commands write one JSON object to stdout. File-producing commands send human-readable status to stderr.

## Which SVGs work?

Strict mode pairs paths in document order and normalizes relative coordinates, repeated arguments and shorthand commands before comparing them. It preserves point order. Even compatible shapes can twist if their start points or winding directions differ. Inspect the midpoint to catch this.

| Feature | Strict check and animation inputs |
|---|---|
| Document | Matching numeric `viewBox` values and direct `<path>` children. Output uses the viewBox. Dimensions and IDs are omitted. |
| Path data | Absolute or relative `M L H V Q T C S Z`. After normalization each pair must have the same sequence of `M L Q C Z` commands. |
| Appearance | Matching fill, stroke, stroke width, line caps and joins, fill rule and path, fill or stroke opacity. Supports named, RGB and hex colors, `none` and `currentColor`. Root presentation attributes are inherited. |
| Prepare first | Use `normalize` to flatten transforms, groups, primitives, arcs and inline styles. Scripts, external references and embedded animations are rejected. |
| Limits | UTF-8, 1 MiB per standalone source icon file, 16 MiB per project or CLI JSON request, 1,024 paths and 16,384 normalized commands per icon. |

## Development

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
cargo build --release --locked
```

The tests run the CLI in temporary directories, parse exported XML and render static samples with [resvg](https://github.com/linebender/resvg). Normalization fixtures use 192 × 192 raster comparisons with a 1.5% error budget, measured as the sum of absolute premultiplied RGBA channel differences divided by four times the reference alpha sum. To contribute a fix, include a small SVG pair that reproduces the problem and a regression test.

Inspired by [ShapeShifter](https://github.com/alexjlockwood/ShapeShifter). GlyphTween is an independent Rust implementation of a command-line workflow based on [SVG path interpolation](https://www.w3.org/TR/SVG2/paths.html#TheDProperty).

[MIT license](LICENSE)
