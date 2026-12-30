# GlyphTween 1.6 verification

## Install or check a build

From a source checkout, `cargo install --path . --locked` builds the default CLI. Add `--features mcp` if you need the stdio server. Neither build needs a browser. The tool works offline once installed.

The [build workflow](https://github.com/andzejsw/GlyphTween/actions/workflows/ci.yml) packages the default CLI for Windows x64, Linux x64 and macOS arm64. Choose the artifact matching your system from a successful run. Unpack the download and its `.tar.gz` archive. From the directory containing `SHA256SUMS`, check the executable before use.

| Platform | Checksum command | Test command |
|---|---|---|
| Linux | `sha256sum -c SHA256SUMS` | `./glyphtween run docs/inspect.json` |
| macOS | `shasum -a 256 -c SHA256SUMS` | `./glyphtween run docs/inspect.json` |
| Windows PowerShell | `(Get-FileHash .\glyphtween.exe).Hash -eq (Get-Content .\SHA256SUMS).Split(' ')[0]` | `.\glyphtween.exe run docs/inspect.json` |

Expect one path and `"ok":true`. Each platform job reports both executable sizes, extracts the archive into an empty directory, verifies the CLI checksum and uses the packaged binary to edit and validate the [chevrons](two-tracks.json) and preview [Orbit](orbit.shapeshifter). Size reports are informational. The checksum detects corruption. Use a trusted build when installing.

## Reproduce the agent workflow

The [alignment guide](alignment.md) includes a pinned pair and an automatic three-key cycle. The packaged CLI runs both in CI. Use `cargo test --locked --all-features --test alignment --test morph --test overlap --test automation` to check constraints, rendered frames, batch diagnostics and MCP requests.

From a checkout with the CLI installed, choose unused output paths and run the following commands.

```sh
glyphtween check examples/play-unsplit.svg examples/pause.svg --json
glyphtween fix examples/play-unsplit.svg examples/pause.svg --output-dir fixed
glyphtween check fixed/from.svg fixed/to.svg --json
glyphtween animate fixed/from.svg fixed/to.svg --project repaired.json
glyphtween validate repaired.json --frames 13 --strict --json
glyphtween preview repaired.json --frames 13 --columns 5 -o preview.png
glyphtween export repaired.svg --project repaired.json
```

The first command deliberately exits 3 with `SUBPATH_COUNT_MISMATCH`. The repaired pair passes and produces a 300 ms transition. For an entirely in-memory workflow see [the JSON guide](agents.md).

Run `cargo test --locked --test release -- --nocapture` to repeat two more repairs in clean directories. The tests compare the repaired endpoints, project, animated SVG and contact sheet byte for byte within the same build. Both projects and their SVGs passed validation at 13 sample times. The initial, middle and final preview tiles differ. These were the Windows x64 measurements with 64 px tiles in five columns.

| Original fixture | Project bytes | SVG bytes | PNG bytes |
|---|---:|---:|---:|
| Record → stop, different canvases and primitives | 1,375 | 1,980 | 14,314 |
| Lock → unlock, arcs, stroke and group transforms | 2,247 | 2,908 | 30,751 |

A strict animation between identical path shapes with different colors exits 3 and leaves the destination untouched. Adding `--auto` produces a color animation. Run `cargo test --locked --test morph --test easing` to check rendered endpoints, intermediate samples, edited timelines, reversed curves and the CLI’s strict output protection.

## Geometry, strokes and timing

```sh
cargo test --locked --test editor --test overlap --test easing --test easing_import
cargo test --locked --all-features --test automation
```

- Subdivision is checked at 1,025 positions on a cubic with a noncentral cut. The test requires less than 10⁻¹² units of position error. Open and closed split/merge examples must render identically after the round trip.
- Stroke tests compare premultiplied pixel channels at both endpoints and the midpoint, in both directions. They cover translucent intersections, holes, round and square cap coverage, incompatible paints and the warned crossfade.
- Easing tests compare both project and exported SVG samples with source polynomials and custom curves. The cosine import test checks 97 times against the cosine formula. See [remaining approximations](import.md#custom-easing-and-approximations).
- The packaged CLI runs [the five-edit example](geometry.md) and validates a morph from its output to the pause icon. Batch and MCP tests apply the same edits through the JSON interface.

## Android and SVG compatibility

Run `cargo test --locked --test svg_import --test vector_import --test android` to check the [XML workflows](xml.md). The optional AAPT2 test also exercises animated clipping, native trims, fractional timing, bounce and imported drawables. The [SDK instructions](../README.md#export-for-an-app-or-game) explain how to run it.

For 1.6 we tested the five [ShapeShifter demos at c6382eb](https://github.com/alexjlockwood/ShapeShifter/tree/c6382eba84522b8a08fb5275e823cea920a6efa0/public/demos). All five imported, exported to both VectorDrawable and AnimatedVectorDrawable, and compiled and linked with AAPT2.

For each project we sampled nine evenly spaced times including both endpoints. At each time we exported a static VectorDrawable, re-imported it and rendered both versions to 128 px PNGs with GlyphTween. All 45 image pairs matched byte for byte. This checks the conversion within GlyphTween. Neither AAPT2 nor these samples verify playback on Android hardware.

## Independent icon samples

We tested seven pairs from [Feather 4.29.2](https://github.com/feathericons/feather/tree/v4.29.2/icons) through the JSON API. Each request used `morph` to validate the exported SVG at 13 times. All seven passed in 1.2, up from five in 1.1. Nine-frame preview images from the project and exported SVG matched for each pair. No external icons are needed by the test suite.

| Icon filenames without extensions | Result |
|---|---|
| chevron-up → chevron-down | Passed |
| arrow-left → arrow-right, plus → x, lock → unlock | Passed. Check stroke correspondence because document order was retained. |
| square → circle | Passed. Several start points had similar alignment scores. |
| sun → moon | Passed. The disk changes into the moon and eight rays fade out. |
| volume-1 → volume-2 | Passed. The inner wave stays visible while the outer wave fades in. |

## Limits to plan for

- Sampling can miss brief defects. A successful validation cannot determine which points an artist intended to match. Inspect a contact sheet before integrating complex motion.
- Raster operations accept at most 64 nested SVG groups after transforms and clipping. One track can add several groups. Flatten parent transforms if you receive `RENDER_DEPTH`.
- Import covers a [subset of ShapeShifter formats 1–3](import.md). Two of five upstream samples raised review findings.
- The Android SDK check compiles and links XML resources with AAPT2. Playback on a device requires separate testing.
- See the [SVG input and export restrictions](../README.md) for path, style and target requirements.

## Compare size and performance

Use `cargo build --release --locked` in each checkout. Keep a copy of the binary before building again with `--features mcp`. Compare uncompressed executable bytes for matching toolchains, platforms and feature sets. Use `cargo tree -d` to check for duplicate dependency versions.

From the v1.6 source checkout, run `python tools/benchmark.py PATH_TO_OLD_CLI PATH_TO_NEW_CLI`. Python is optional and used only for the benchmark. The script runs identical single-worker batches, checks every output byte, alternates the order of the two executables and reports median elapsed time over 16 rounds. It includes startup and JSON transport. Run on an idle machine and repeat small differences before interpreting them.

On one Windows x64 machine with Rust 1.101.0, the default executable went from 1,627,648 to 1,609,216 bytes and the MCP build from 1,637,888 to 1,619,968 bytes. The five workloads below produced identical responses.

| Batch | v1.5 ms | v1.6 ms |
|---|---:|---:|
| 256 play-to-pause repairs | 17.1 | 17.0 |
| 160 sun-to-moon round trips | 58.2 | 58.1 |
| 24 validated morphs | 153.3 | 151.0 |
| 128 exports of 32 SVG frames | 35.6 | 35.0 |
| 10 nine-frame previews | 89.8 | 90.0 |

Compact saved projects keep all keys and values. The [play cycle](alignment.md#align-a-sequence) went from 1,869 to 1,670 bytes with default timing. Importing [Orbit](orbit.shapeshifter) produced 2,518 bytes, down from 3,701. Existing projects still load with or without indentation.
