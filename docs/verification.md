# GlyphTween verification

## Install or check a build

From a source checkout, `cargo install --path . --locked` builds the default CLI. Add `--features mcp` if you need the stdio server. Neither build needs a browser. The tool works offline once installed.

The [build workflow](https://github.com/andzejsw/GlyphTween/actions/workflows/ci.yml) automatically tests GlyphTween and builds the CLI with and without MCP for Windows x64 and Linux x64 on pushes to `main` and the listed release branches, and on pull requests. To check macOS arm64, open **Actions → Build and test → Run workflow**, select the branch and choose `macos`. The manual choices also include `linux-windows` and `all`. A Mac-only run uses the same checks and artifact steps as the other platforms, with Linux-specific checks reserved for Linux.

[Download a GitHub Release](https://github.com/andzejsw/GlyphTween/releases/tag/v1.1.3) for Windows x64 (ZIP) or Linux x64 (tar.gz). Both include MCP. For a development build, download a successful job's artifact and unpack the outer GitHub Actions ZIP first.

To check the whole release archive, download `SHA256SUMS` from the same release. Compare the matching entry with `Get-FileHash .\glyphtween-v1.1.3-windows-x86_64.zip` in PowerShell or `sha256sum glyphtween-v1.1.3-linux-x86_64.tar.gz` on Linux. Then extract the archive and open its versioned folder. The `SHA256SUMS` file inside that folder covers the executable.

| Platform | Checksum command | Test command |
|---|---|---|
| Linux | `sha256sum -c SHA256SUMS` | `./glyphtween capabilities` |
| macOS | `shasum -a 256 -c SHA256SUMS` | `./glyphtween capabilities` |
| Windows PowerShell | `(Get-FileHash .\glyphtween.exe).Hash -eq (Get-Content .\SHA256SUMS).Split(' ')[0]` | `.\glyphtween.exe capabilities` |

Check for `"ok":true` and `"mcp":true` before connecting an agent. Each platform job reports both executable sizes, extracts the archive into an empty directory, verifies the executable checksum, compares a real MCP morph with the CLI result and uses the packaged binary to edit and validate the [chevrons](two-tracks.json) and preview [Orbit](orbit.json). CI supplies those examples from the checkout after extraction. Binary archives contain the executable, agent guide, checksum and notices. Size reports are informational. The checksum detects corruption. Use a trusted build when installing.

## Reproduce the agent workflow

The [alignment guide](alignment.md) includes a pinned pair, an automatic three-key cycle and a guided loop with a hold. CI runs all three and uses the packaged CLI to apply [independent channels](timeline.md#independent-property-timing) to the badge, export SVG and Android XML, and check 21 SVG frames. The last frame intentionally fades to transparent.

Run `cargo test --locked --all-features --test alignment --test sequence_guidance --test morph --test overlap --test automation --test channels --test layer_edits` to check constraints, rendered frames, group transforms, batch diagnostics and MCP requests.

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
cargo test --locked --test editor --test overlap --test easing --test import
cargo test --locked --all-features --test automation
```

- Subdivision is checked at 1,025 positions on a cubic with a noncentral cut. The test requires less than 10⁻¹² units of position error. Open and closed split/merge examples must render identically after the round trip.
- Stroke tests compare premultiplied pixel channels at both endpoints and the midpoint, in both directions. They cover translucent intersections, holes, round and square cap coverage, incompatible paints and the warned crossfade.
- Easing tests compare both project and exported SVG samples with source polynomials and custom curves. See [remaining approximations](timeline.md#custom-easing-and-approximations).
- The packaged CLI runs [the five-edit example](geometry.md) and validates a morph from its output to the pause icon. Batch and MCP tests apply the same edits through the JSON interface.

## Android and SVG compatibility

Run `cargo test --locked --test svg_import --test vector_import --test android` to check the [XML workflows](xml.md). The optional AAPT2 test also exercises animated clipping, native trims, fractional timing, bounce and imported drawables. The [SDK instructions](../README.md#export-for-an-app-or-game) explain how to run it.

The native [Orbit project](orbit.json) exercises rotation, changing color and opacity, and animated path data.

## Geometry, styles and web bundles

```sh
cargo test --locked --all-features --lib path_ops
cargo test --locked --all-features --test styles --test easing --test automation
glyphtween boolean docs/lenses.svg --operation subtract -o crescent.svg --json
glyphtween outline docs/route.svg -o outline.svg --json
glyphtween export web.zip --format web --project docs/layers.json --json
```

The geometry tests compare holes, winding, cap styles, joins and overlapping strokes. Style tests compare styled and explicit paint using rasterized pixels. The [web bundles](web.md) include a manifest. CI checks the ZIP checksums, file list and frame count with an independent ZIP reader. The headless tests verify timing and sprite coordinates without opening a browser.

## Quality reports and retry safety

Run `cargo test --locked --all-features --test automation` to check CLI, Rust, batch and MCP responses. The [twisted square](twist.json) regression compares PNGs at both endpoints before and after repair. It also checks that a conflicting midpoint reference prevents the repair and leaves an existing destination intact. The [scoring guide](score.md) describes the sampling assumptions.

The Android tests check resource compilation and linking. For the 0.10 preview, the [morphing checkmark](trace.json) also played on an isolated Android API 37 emulator. PixelCopy recorded ten distinct visible pixel counts during playback in a 240 × 240 view. The initial mark measured 20 pixels high and the final checkmark measured 140 pixels high. This is a smoke test of that example. The SDK tests do not run the emulator.

## Checks for 0.14

For the [compatibility baseline](compatibility.md), run the tests below from the checkout. The robustness test mixes malformed input with valid operations and runs each request twice. Set `GLYPHTWEEN_STRESS=100000` in the environment for the longer run. The default is 500. The rendering tests decode the checked-in checkmark and sun-to-moon PNGs and compare seven frames each. Each frame must have a mean absolute difference below 0.25 per premultiplied channel on a 0–255 scale.

```sh
cargo test --locked --all-features --test compatibility --test automation --test render_fixtures
cargo test --locked --release --test robustness
cargo test --locked --test native_easing --test layer_sets --test curve_edits --test internal_holds
```

Local checks compared the 0.13 and 0.14 previews on all 287 SVGs from [Feather at 3dc050d](https://github.com/feathericons/feather/tree/3dc050d97405062eba78aa57115c0a15c63abdaa/icons). Normalization, import and two-frame previews at 48 px matched on every icon. Pairing consecutive filenames in sorted order and wrapping the last to the first gave 260 matching morphs and 27 matching `CLOSURE_MISMATCH` diagnostics. These pairs exercise the importer and transition logic. A successful morph still needs a visual check. The external files are optional and are absent from this repository.

The example corpus also matched on 180 exported PNGs from 20 projects and all 121 ordered SVG repair pairs. The stress run covered 100,000 generated requests. A separate batch of 2,531 requests gave identical ordered results with one and four workers.

For Android, the SDK test compiled and linked the resources. A separate playback check ran a 1,200 ms `accelerate-decelerate` transition in a headless Android API 37 x86_64 emulator. A test activity started the animated drawable and tracked its alpha-weighted horizontal center. It moved from 20.83% through the center to 79.17% of the viewport. This checks native playback of one transition. Test other devices and animations separately.

### Dependency review

The lockfile contains 69 third-party packages across target and build configurations, unchanged from 0.13. Compare `cargo metadata --locked --format-version 1` against the [RustSec advisory database snapshot](https://github.com/RustSec/advisory-db/tree/3231c6234257742c4c9db43aa07cf9eaad7f9279). The review found no affected locked versions among 15 advisories matching package names. Repeat the check before distribution because advisories change.

The metadata review found MIT options for most dependencies. Retain the applicable BSD notices for `arrayref`, `tiny-skia` and `tiny-skia-path`, Unicode terms for `unicode-ident` and Zlib terms for `zlib-rs`. For two registry archives the review checked upstream license text at the recorded revisions of [iKeySort](https://github.com/iShape-Rust/iKeySort/blob/688424e09b7758d04e62e350160d164c7384f54b/LICENSE) and [iOverlay](https://github.com/iShape-Rust/iOverlay/blob/84c5fb14931eebbdcf52175daa81b206fadbdfce/LICENSE-MIT). The packaging step gathers dependency notices in `THIRD_PARTY_LICENSES.txt` and copies the Rust standard library notices into the binary archives.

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

- Sampling can miss brief defects. For native v2 projects, use [key-aware validation](key-quality.md) to check short intervals. A successful validation cannot determine which points an artist intended to match. Inspect a contact sheet before integrating complex motion.
- Raster operations accept at most 64 nested SVG groups after transforms and clipping. One track can add several groups. Flatten parent transforms if you receive `RENDER_DEPTH`.
- Project import takes static SVG or Android VectorDrawable XML. Open existing native projects directly.
- The Android SDK check compiles and links XML resources with AAPT2. Test playback on target devices for platform-specific rendering.
- See the [SVG input and export restrictions](../README.md) for path, style and target requirements.

## Compare size and performance

Use `cargo build --release --locked` in each checkout. Keep a copy of the binary before building again with `--features mcp`. Compare uncompressed executable bytes for matching toolchains, platforms and feature sets. Use `cargo tree -d` to check for duplicate dependency versions.

From the source checkout, run `python tools/benchmark.py PATH_TO_OLD_CLI PATH_TO_NEW_CLI`. Python is used for benchmarking and CI packaging. The executable runs without it. The script runs identical single-worker batches, checks every output byte, alternates the order of the two executables and reports median elapsed time over 16 rounds. It includes startup and JSON transport. Run on an idle machine and repeat small differences before interpreting them.

### v0.14 preview

On Windows x64 with Rust 1.101.0, the default executable grew from 2,203,136 to 2,237,440 bytes. The MCP build grew from 2,213,376 to 2,247,168 bytes. Seven previews of `docs/trace.json` with 32 frames, eight columns and 256 px tiles had median peak working sets of 22.12 and 22.17 MiB respectively for the old and new default CLI, measured with GetProcessMemoryInfo.

For this comparison use `python tools/benchmark.py OLD_BINARY NEW_BINARY 32 --allow-fade-history`. This checks that the only change in every automatic sequence is the additional `generated_fades:true` field. The other four outputs must match byte for byte. Omit the flag for two builds with the same project fields. These medians include startup and can vary with machine load.

| Batch | 0.13.0 preview ms | 0.14.0 preview ms |
|---|---:|---:|
| 256 play-to-pause repairs | 17.2 | 17.9 |
| 160 sun-to-moon round trips | 50.7 | 51.6 |
| 24 validated morphs | 155.4 | 155.2 |
| 128 exports of 32 SVG frames | 35.1 | 35.3 |
| 10 nine-frame previews | 90.3 | 90.5 |

### v0.13 preview

On Windows x64 with Rust 1.101.0, the default executable grew from 2,161,152 to 2,203,136 bytes. The MCP build grew from 2,172,416 to 2,213,376 bytes. No dependency was added. The following medians cover 32 alternating rounds. All five workloads returned identical output in both versions.

| Batch | 0.12.0 preview ms | 0.13.0 preview ms |
|---|---:|---:|
| 256 play-to-pause repairs | 14.6 | 14.6 |
| 160 sun-to-moon round trips | 48.3 | 48.8 |
| 24 validated morphs | 151.9 | 151.5 |
| 128 exports of 32 SVG frames | 33.3 | 33.7 |
| 10 nine-frame previews | 89.5 | 89.0 |

Across eight documented projects and twelve imports, all 180 PNGs matched 0.12 byte for byte. Repair results matched for all 121 ordered SVG pairs. One and four workers returned identical ordered results for 2,531 requests including malformed inputs. Additional checks compared 160 endpoints across transformed groups and 280 frames outside edited holds. The Android SDK check includes the [repair example](agents.md#request-a-repair-proposal) with animated project opacity.

### v0.12 preview

On Windows x64 with Rust 1.101.0, the default executable grew from 2,114,048 to 2,161,152 bytes. The MCP build grew from 2,124,800 to 2,172,416 bytes. No dependency was added.

All five batches returned identical output over 32 alternating rounds. The median differences were under 1% in this run.

| Batch | 0.11.0 preview ms | 0.12.0 preview ms |
|---|---:|---:|
| 256 play-to-pause repairs | 14.4 | 14.5 |
| 160 sun-to-moon round trips | 49.3 | 49.3 |
| 24 validated morphs | 151.6 | 151.2 |
| 128 exports of 32 SVG frames | 34.0 | 34.2 |
| 10 nine-frame previews | 89.8 | 89.7 |

Across eight documented projects and twelve imported examples, 180 PNG frames matched the 0.11 preview byte for byte. Repair results matched for all 121 ordered pairs of example SVGs. On 0.12, one and four workers returned identical ordered results for 1,656 requests, including malformed inputs.

Run `cargo test --locked --all-features --test key_geometry --test track_tools --test edit_cli --test change_reports --test channels --test automation` to check key repair, imports, measurement, stroke outlines, animated morphs, dry runs, timing and MCP.

### v0.11 preview

On Windows x64 with Rust 1.101.0, the CLI grew from 2,003,456 to 2,114,048 bytes. The build with MCP grew from 2,014,208 to 2,124,800 bytes. No new Rust dependency was needed.

All five batches produced identical output over 32 alternating rounds. The median differences below are under 1% in this run. They cover default settings. Opting into `--key-aware` adds work in proportion to the additional samples.

| Batch | 0.10.0 preview ms | 0.11.0 preview ms |
|---|---:|---:|
| 256 play-to-pause repairs | 14.6 | 14.6 |
| 160 sun-to-moon round trips | 49.1 | 49.5 |
| 24 validated morphs | 152.1 | 152.5 |
| 128 exports of 32 SVG frames | 33.8 | 34.0 |
| 10 nine-frame previews | 90.2 | 90.4 |

A separate check compared the 0.10 and 0.11 previews on eight documented projects and twelve imported examples. All 180 PNGs matched byte for byte. All 121 ordered pairs of example SVGs gave the same repair results, including 18 successful repairs. On the 0.11 preview, one and four workers returned identical ordered results for 900 requests exercising the new geometry and timeline commands with valid and malformed inputs.

### v0.10 preview

On one Windows x64 machine with Rust 1.101.0, the default executable went from 1,947,136 to 2,003,456 bytes and the MCP build from 1,958,912 to 2,014,208 bytes. The comparison used 32 rounds. In a separate test, all 369 repair responses matched the 0.9 preview, including 220 successful repairs. All five workloads produced identical responses. A separate comparison across 23 projects, including seven XML imports, matched all 207 exported PNG frames byte for byte.

| Batch | 0.9.0 preview ms | 0.10.0 preview ms |
|---|---:|---:|
| 256 play-to-pause repairs | 34.9 | 33.0 |
| 160 sun-to-moon round trips | 93.0 | 81.6 |
| 24 validated morphs | 216.5 | 216.4 |
| 128 exports of 32 SVG frames | 64.9 | 67.3 |
| 10 nine-frame previews | 124.0 | 126.6 |

Compact saved projects keep all keys and values. The [play cycle](alignment.md#align-a-sequence) went from 1,869 to 1,670 bytes with default timing at commit `988ee7f`. Existing projects still load with or without indentation.
