# Animate a sequence

For icons with different command counts, shapes or paints, use [automatic sequence alignment](alignment.md#align-a-sequence). Save the result with `--project` to adjust timing, poses and easing.

Run this command from the repository root to make a looping play → pause → play icon.

```sh
glyphtween animate examples/play.svg examples/pause.svg examples/play.svg --duration 600 --delay 100 --easing ease-in-out --loop -o out.svg
```

Playback waits 100 ms, then runs a 600 ms cycle. GlyphTween spaces the inputs evenly at 0, 0.5 and 1, so each transition lasts 300 ms. Easing applies separately to each transition. Repeat the first icon at the end for a seamless loop.

Use `--reverse` to start at the last input and finish at the first. A sequence of A → B → C becomes C → B → A, with each easing curve reversed too.

Omit `-o out.svg` to save this sequence as a self-contained version 2 project in `animation.glyphtween.json`. Use `--project FILE` to choose another name.

## Run two tracks together

[two-tracks.json](two-tracks.json) animates two chevrons. Each rises and returns over 800 ms. The lower chevron starts 200 ms later.

```sh
glyphtween export chevrons.svg --project docs/two-tracks.json
glyphtween frame --project docs/two-tracks.json --at 0.4 -o upper-peak.svg
glyphtween frame --project docs/two-tracks.json --at 0.6 -o lower-peak.svg
```

`--at` is a fraction of the full project duration, excluding the initial delay. In this 1,000 ms project, `0.4` samples 400 ms into the motion. The upper chevron has reached its peak and the lower one is still rising. Even with looping enabled, `--at 1` returns the final frame.

## Edit the project

- To fade every layer together, add an optional top-level `opacity` array of 2–256 keys with numeric `value` from 0 to 1, increasing `at` from 0 to 1 and optional outgoing `easing`. The opacity follows the full project clock and applies once after compositing. For constant opacity repeat the value at both endpoints. See the [example recipe](proposal.json).
- Give each track a unique `id`. Set its optional `start_ms` and `duration_ms` within the project duration. A track holds its first frame before it starts and its last frame after it ends.
- Within each track, list keyframes in increasing order from `"at": 0` to `"at": 1`. These fractions refer to **that track's duration**. Set `svg` to the complete SVG string. Use the same `viewBox` throughout and keep path order, command structure and styles consistent within each track.
- Set `easing` on the keyframe that starts each interval. Choose `linear`, `ease`, `ease-in`, `ease-out`, `ease-in-out` or `cubic-bezier(x1,y1,x2,y2)`. Keep all four control values between 0 and 1. Quote the Bézier expression when passing it to `--easing` in a shell.

### Android timing presets

Use `fast-out-slow-in`, `fast-out-linear-in` or `linear-out-slow-in` for the Material timing curves. `accelerate` and `decelerate` follow the default Android quadratics. `accelerate-decelerate` uses eight cubic intervals to follow the half-cosine, with normalized timing error below 0.000031 before component rounding. Each interval consumes one key in addition to the initial key.

```sh
glyphtween animate examples/play.svg examples/pause.svg --easing fast-out-slow-in --duration 350 --project play.json
glyphtween export play.zip --format web --fps 60 --project play.json
```

### Bounce, overshoot and multi-segment curves

The CLI, JSON requests and project keyframes also accept `bounce`, `anticipate`, `overshoot`, `anticipate-overshoot` and [custom easing paths](#custom-easing-and-approximations).

```sh
glyphtween morph examples/sun.svg examples/moon.svg --duration 750 --easing bounce --validate -o bounce.svg
glyphtween animate examples/play.svg examples/pause.svg --easing "M0 0 L0.3 0.6 C0.5 0.7 0.75 1 1 1" -o custom.svg
```

The second command reaches 60% progress after 30% of the duration. Progress may move backwards or go outside the endpoints. Color channels and opacities stay in range. Overshoot can move geometry outside the viewBox, so inspect the validation report.

Anticipation, overshoot and compatible custom curves keep cubic timing across their turning points. Extra keys mark crossings of paint and trim limits. Bounce keeps quadratic timing except for a tiny smoothing interval before each jump and the endpoint, covering one millionth of the source interval each. If a segment cannot be represented as a spline, the renderer uses up to 64 linear intervals. Each track allows 256 keys after expansion. Use fewer keyframes or simpler curves if the track exceeds this limit.

Animated Android XML uses [native interpolators](xml.md#android-output) for supported presets, including forward bounce and the half-cosine. The same project can pass strict AVD export and report an approximation for SVG.

Version 1 projects still work. To edit an older project as a timeline, save a version 2 copy.

```sh
glyphtween migrate v1.json -o v2.json
```

## Animate a layer

Add a `pose` object to each keyframe to animate the layer independently of its path. Keep the underlying SVG presentation attributes consistent across the track.

| Property | Meaning |
|---|---|
| `translate`, `scale`, `pivot` | Numeric pairs. Scale and rotate around the pivot, then translate. The default pivot is the origin. |
| `rotation` | Degrees. Use 0 and 360 for a complete turn, as in the [spinner](spinner.json). |
| `opacity` | From 0 to 1. This also affects child layers. |
| `fill_opacity`, `stroke_opacity` | Independent multipliers from 0 to 1 for the layer's fill and stroke. |
| `fill`, `stroke`, `stroke_width` | Override all paths on the layer. Specify each override at every keyframe. Colors use opaque three- or six-digit hex. |
| `trim_start`, `trim_end`, `trim_offset` | Visible fraction of a single-contour stroke, including a morphing path. Keep the endpoints in order between 0 and 1. Offset moves the interval around the path. |

Set `parent` to another track's id for nested motion. The renderer draws each parent before its children, preserving sibling order. A track's optional `clip_svg` is a static path mask with the same viewBox. It moves with the layer and clips descendants. See the [sunrise project](layers.json). Setting `hidden` to true hides this track and its descendants. Descendants keep their own visibility settings when the parent reappears.

For an animated clip, set `"mask": true` on a separate track. Its keyframed paths clip its descendants. Place visible artwork on child tracks, and keep at least one drawing track in the project.

Trimming uses dash lengths. A zero-length dash with rounded caps can appear as a dot in an SVG viewer. Start the layer at zero opacity to hide it, as in the [checkmark](checkmark.json).

## Edit a project

Use [retime.json](retime.json) to scale [two-tracks.json](two-tracks.json) to 1,500 ms, change the lower track’s start and duration, and move the upper track’s second key to 40% of its local duration.

```sh
glyphtween timeline docs/two-tracks.json --ops docs/retime.json -o retimed.json --json
glyphtween export retimed.svg --project retimed.json
```

The input is a version 2 project. For version 1 first run `glyphtween migrate old.json -o project.json`. Saved project files use compact UTF-8 JSON with a trailing newline. Existing indented JSON remains valid.

Pass a file, an inline JSON array or `-` for stdin to `--ops`. The [request API](agents.md) takes `command` set to `timeline`, a `project` object and the same `ops` array. Use `fields` to select `project`, `edits`, `tracks` or `changes`. The CLI’s `--json` report contains the output path and counts. Use [dry runs and change reports](agents.md#preview-an-edit) to check a recipe before saving. Use [`--suggest`](agents.md#request-a-repair-proposal) for a validated proposal with `ops` and `adjusted`.

Each operation is an object with an `op` and the fields below. A track reference is its string id. Indices start at 1 and refer to the current order after previous edits. Fractions use the track’s own 0–1 time range.

| Operation | Fields and behavior |
|---|---|
| `add_track` | Append a complete track object in `track`. Use a unique id. |
| [`import_tracks`](project-artwork.md#add-artwork-and-outline-strokes) | Merge inline SVG or VectorDrawable XML in `source`. Use `fit` to center and scale a different viewBox. Optional `prefix` and `parent` control naming and placement. |
| `remove_track` | Remove `track` after removing or reparenting its children. |
| `duplicate_track` | Append a copy of `track` with `new_id`. Children stay with their existing parent. |
| `duplicate_group` | Copy the subtree rooted at `track` with `new_id`. Child IDs use the new root ID followed by a slash and their old ID. |
| `set_visibility` | Set `visible` on `track` to true or false. Hidden layers are still validated. |
| `reparent_track` | Change `parent` on `track` while keeping its world transform. The new hierarchy controls clipping and opacity. |
| `edit_paths` | Apply geometry `ops` to every key on `track`, or supply a one-based `index` for one key. With `index`, `linked` also edits adjacent identical SVGs. Optional `repair` keeps neighboring commands compatible. [Example](edit-key.json) |
| [`outline_track`](project-artwork.md#add-artwork-and-outline-strokes) | Convert fixed stroke geometry on `track` into filled paths. |
| [`morph_tracks`](project-artwork.md#morph-two-tracks) | Morph `track` into `to` over an optional local interval from `at` to `end`. Use `return_at` for a return leg or `cross_group` across fixed groups. Set `keep_target` to retain the target. |
| [`separate_track`](project-artwork.md#split-a-track-by-contour) | Keep the first contour on `track` and name the rest in `new_ids`. |
| [`morph_sets`](project-artwork.md#morph-a-selection) | Morph `tracks` into `targets` in order, expanding container groups into leaves. Set `combine` for one compound morph. |
| [`boolean_tracks`](project-artwork.md#boolean-operations) | Apply `operation` to `tracks` in order. Set `cross_group` for compatible fixed parents. Other operands are consumed unless `keep_target` is true. |
| [`align_tracks`, `distribute_tracks`](project-artwork.md#align-and-distribute) | Align geometric bounds by `edge` or distribute along an `axis`. |
| `group_track` | Set the existing `parent` of `track`, or use `null` to make it a root. Local poses remain unchanged. |
| `convert_track` | Set `mask` to true for a clipping path or false for a drawing. Keep the track ID and children. |
| `flatten_group` | Promote the children of `track` and preserve their world transforms. See [layer edits and limits](layers.md). |
| `reorder_track` | Move `track` to `index` in the global list. Siblings paint in list order. |
| `set_timing` | Set any of `start_ms`, `duration_ms` or `reverse` for `track`. A null duration ends at the project boundary. |
| `scale_time` | Multiply the duration and each track boundary by a positive `factor`, rounding to the nearest millisecond. Initial delay stays fixed. |
| `add_key` | Insert a complete `key` object in `track`. Optional `repair` reconciles geometry. |
| `set_key` | For `track` and `index`, replace any of `at`, `svg`, `pose` or `easing`. Supply the entire pose. Use null to clear easing. Optional `repair` and `linked` require `svg`. |
| `remove_key` | Delete the key at `index` in `track`. Preserve the two endpoints. |
| `copy_keys` | Copy keys `first` through `last` inclusive from `track` to track id `to`, starting at `at`. Relative spacing is preserved. Avoid time collisions. |
| `copy_channel` | Copy the independent `property` from `track` to `to`, replacing that destination channel. |
| `reverse_channel` | Reverse one independent `property` on `track`, including its easing. |
| `move_keys`, `retime_keys` | On `track`, move `first` through `last` to `at`. Retiming also needs `end`. Add `property` to target one independent channel. |
| `add_hold`, `remove_hold` | Select `track`, `index` and optional `property`. Adding a pause also requires `at`. See [hold examples](intervals.md). |
| `stagger_tracks` | Set successive start times for `tracks` using `start_ms` and `step_ms`. See [timing recipes](intervals.md). |
| `set_opacity`, `clear_opacity` | Replace the project-wide `opacity` array with `keys`, or remove it. No track ID is required. |
| `set_channel` | Replace one independent `property` on `track` with `keys`. Leave the original poses and SVGs intact. |
| `insert_channel_key` | Insert a `value` at a new `at` fraction in an existing `track` and `property`. Optional `easing` controls the following interval. |
| `set_channel_key` | Change any of `at`, `value` or `easing` at a one-based `index` in the selected `track` and `property`. Use `"easing":null` to restore linear easing. [Example](trim-key.json) |
| `remove_channel_key` | Remove an interior key by `track`, `property` and one-based `index`. Use `clear_channel` to remove a whole channel. |
| `clear_channel` | Remove the independent `property` on `track` and restore the underlying pose or SVG values. |
| `property` | Set `property` on `track` with `keys`. This retains the older merged-key representation for simple linear numeric edits and uses independent channels for morphs, colors and easing. |

For a linear track named `icon`, this keeps the shape visible and dips its opacity at 30% of the way through.

```json
[
  {"op":"property","track":"icon","property":"opacity",
   "keys":[{"at":0,"value":1},{"at":0.3,"value":0.4},{"at":1,"value":1}]}
]
```

### Independent property timing

The [badge](motion.json) morphs from a square to a diamond in 500 ms. The [recipe](channels.json) completes the color change at 200 ms, finishes the rotation at 300 ms and starts the fade at 350 ms. The shape keeps its original two keys and easing.

```sh
glyphtween timeline docs/motion.json --ops docs/channels.json -o badge.json --json
glyphtween export badge.svg --project badge.json
glyphtween validate badge.svg --frames 21 --strict --allow-empty-ends --json
glyphtween export badge.xml --project badge.json --format avd
```

Each `set_channel` operation writes its key array to `track.channels[property]`. You can also author this optional object directly. A channel overrides that one pose field for the whole track. Changing or copying geometry keys leaves the channels in place. Start time, duration and reverse apply to the entire track. For [separate axis timing](axes.md), use `translate_x`, `translate_y`, `scale_x`, `scale_y`, `pivot_x` or `pivot_y` with numeric values. Choose the paired channel or the individual axes for each transform.

Use 2–256 keys with strictly increasing `at` fractions from 0 to 1 inclusive. Give every key a `value`. An optional `easing` on a key controls the interval to the next key and defaults to linear. Each channel has its own 256-key limit after expanding complex curves.

| Property | Value |
|---|---|
| `translate`, `scale`, `pivot` | Two numbers in x, y order |
| `rotation` | Degrees |
| `opacity`, `fill_opacity`, `stroke_opacity` | A number from 0 to 1 |
| `fill`, `stroke` | A solid hex color such as `"#0d9488"` |
| `stroke_width` | A nonnegative number |
| `trim_start`, `trim_end` | A fraction from 0 to 1, with start at or below end |
| `trim_offset` | A number of turns |

### Trim a changing path

Use a visible, single-contour stroke with positive length at each geometry key. In [trace.json](trace.json) the line grows and bends at the same time. Animated SVG uses `pathLength="1"` on changing geometry. Static frames measure the current path in viewBox units. Android uses its native trim properties.

A constant start or synchronized clocks allow SVG to use the original easing directly. When a changing start and a changing end or offset have different timing, GlyphTween combines their key times and bounds the approximation of dash length and phase to 1/4096 of the path length. Linear intervals and complete intervals where all moving components use the same easing remain exact. A component holding a fixed value can share any easing. SVG supports up to 256 combined dash keys per track in this workflow. Simplify the curves or match their timing if the combined grid exceeds that limit. The project and Android retain the original independent timing. A start that overtakes the end fails validation, including crossings between keys.

### Recipe validation

A recipe accepts 1–256 operations. Each track keeps 2–256 distinct, increasing keys. Both projects must pass timeline validation. The editor limits copied payloads to 16 MiB per recipe. An operation failure identifies its one-based `command` index. Final validation failures refer to the completed recipe. No file is written on failure.

## Custom easing and approximations

Supply an open path from `M0 0` to `1 1` with 1–32 segments after arc conversion. Anchor x coordinates must increase strictly. GlyphTween rounds easing coordinates to three decimals and confines control points horizontally to their segment. Nonzero arc radii must be 0.0001–100 in magnitude. Arc endpoint arguments and rotation must be within ±10,000. For example, `M0 0 A1 1 0 0 1 1 1` starts slowly and finishes with a steep rise.

For example, `M0 0 C.1 0 .4 .75 .5 .75 C.6 .75 .9 1 1 1` reaches 75% of the motion halfway through the interval. Use `frame` to inspect key times and `preview` to check rapid changes. The timing limits above also apply to custom curves.
