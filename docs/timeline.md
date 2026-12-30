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
| `trim_start`, `trim_end`, `trim_offset` | Visible fraction of a fixed, single-contour stroke. Keep the endpoints in order between 0 and 1. Offset moves the interval around the path. |

Set `parent` to another track's id for nested motion. The renderer draws each parent before its children, preserving sibling order. A track's optional `clip_svg` is a static path mask with the same viewBox. It moves with the layer and clips descendants. See the [sunrise project](layers.json).

For an animated clip, set `"mask": true` on a separate track. Its keyframed paths clip its descendants. Place visible artwork on child tracks, and keep at least one drawing track in the project.

Trimming uses dash lengths. A zero-length dash with rounded caps can appear as a dot in an SVG viewer. Start the layer at zero opacity to hide it, as in the [checkmark](checkmark.json).

## Edit a project

Use [retime.json](retime.json) to scale [two-tracks.json](two-tracks.json) to 1,500 ms, change the lower track’s start and duration, and move the upper track’s second key to 40% of its local duration.

```sh
glyphtween timeline docs/two-tracks.json --ops docs/retime.json -o retimed.json --json
glyphtween export retimed.svg --project retimed.json
```

The input is a version 2 project. For version 1 first run `glyphtween migrate old.json -o project.json`. Saved project files use compact UTF-8 JSON with a trailing newline. Existing indented JSON remains valid.

Pass a file, an inline JSON array or `-` for stdin to `--ops`. The [request API](agents.md) takes `command` set to `timeline`, a `project` object and the same `ops` array. Use `fields` to select `project`, `edits` or `tracks`. The CLI’s `--json` report contains the output path and counts.

Each operation is an object with an `op` and the fields below. A track reference is its string id. Indices start at 1 and refer to the current order after previous edits. Fractions use the track’s own 0–1 time range.

| Operation | Fields and behavior |
|---|---|
| `add_track` | Append a complete track object in `track`. Use a unique id. |
| `remove_track` | Remove `track` after removing or reparenting its children. |
| `duplicate_track` | Append a copy of `track` with `new_id`. Children stay with their existing parent. |
| `group_track` | Set the existing `parent` of `track`, or use `null` to make it a root. Local poses remain unchanged. |
| `reorder_track` | Move `track` to `index` in the global list. Siblings paint in list order. |
| `set_timing` | Set any of `start_ms`, `duration_ms` or `reverse` for `track`. A null duration ends at the project boundary. |
| `scale_time` | Multiply the duration and each track boundary by a positive `factor`, rounding to the nearest millisecond. Initial delay stays fixed. |
| `add_key` | Insert a complete `key` object in `track`. |
| `set_key` | For `track` and `index`, replace any of `at`, `svg`, `pose` or `easing`. Supply the entire pose. Use null to clear easing. |
| `remove_key` | Delete the key at `index` in `track`. Preserve the two endpoints. |
| `copy_keys` | Copy keys `first` through `last` inclusive from `track` to track id `to`, starting at `at`. Relative spacing is preserved. Avoid time collisions. |
| `property` | Set a numeric pose `property` on `track` using a `keys` array of `at` and `value` pairs. Include both endpoints. |

For a linear track named `icon`, this keeps the shape visible and dips its opacity at 30% of the way through.

```json
[
  {"op":"property","track":"icon","property":"opacity",
   "keys":[{"at":0,"value":1},{"at":0.3,"value":0.4},{"at":1,"value":1}]}
]
```

Numeric properties include transforms, opacity, fill and stroke opacity, stroke width and trim. Give translation, scale and pivot two numbers. Property edits merge key times and sample the other pose channels. They require linear intervals. A new key inside a changing SVG or color interval is rejected to preserve interpolation. Use existing key times in those intervals.

A recipe accepts 1–256 operations. Each track keeps 2–256 distinct, increasing keys. Both projects must pass timeline validation. The editor limits copied payloads to 16 MiB per recipe. An operation failure identifies its one-based `command` index. Final validation failures refer to the completed recipe. No file is written on failure.

## Custom easing and approximations

Supply an open path from `M0 0` to `1 1` with 1–32 segments after arc conversion. Anchor x coordinates must increase strictly. GlyphTween rounds easing coordinates to three decimals and confines control points horizontally to their segment. Nonzero arc radii must be 0.0001–100 in magnitude. Arc endpoint arguments and rotation must be within ±10,000. For example, `M0 0 A1 1 0 0 1 1 1` starts slowly and finishes with a steep rise.

For example, `M0 0 C.1 0 .4 .75 .5 .75 C.6 .75 .9 1 1 1` reaches 75% of the motion halfway through the interval. Use `frame` to inspect key times and `preview` to check rapid changes. The timing limits above also apply to custom curves.
