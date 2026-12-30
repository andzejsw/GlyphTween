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

### Bounce, overshoot and multi-segment curves

The CLI, JSON requests and project keyframes also accept `bounce`, `anticipate`, `overshoot`, `anticipate-overshoot` and [custom easing paths](import.md#custom-easing-and-approximations).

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
