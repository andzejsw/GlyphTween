# Migrate a ShapeShifter project

<img src="orbit.svg" width="112" alt="A star orbiting a crescent moon">

Use [orbit.shapeshifter](orbit.shapeshifter) to try the workflow from the repository root.

```sh
glyphtween import docs/orbit.shapeshifter -o orbit.json --json
glyphtween validate orbit.json --frames 9 --json
glyphtween preview orbit.json --frames 9 --columns 3 -o orbit.png
glyphtween export orbit.svg --project orbit.json
```

The importer reads ShapeShifter version 1 JSON with a `layers.vectorLayer` root and `timeline.animation` blocks. It writes a self-contained [version 2 timeline](timeline.md). Keep your source file for further editing in ShapeShifter. For an in-memory conversion, pass `{"command":"import","source":…}` to [the agent API](agents.md) with the source object in place of the ellipsis.

## Compatibility

| Source | Result |
|---|---|
| Vector and groups | Preserves dimensions, root alpha, parent relationships, rotation, pivot, translation and scale. Source IDs become track IDs. |
| Paths | Compatible path data, winding rules, RGB or Android ARGB hex colors, fill and stroke alpha, width, joins and caps. Outline miter strokes with custom limits first. |
| Masks | Static or animated clipping of the following siblings in the same group. |
| Trimming | Uses the timeline's stroke trim controls. Follow the [stroke restrictions](timeline.md). |
| Timing | Whole milliseconds. Gaps hold the preceding value. A delayed initial numeric jump takes 1 ms and emits a warning. |
| Interpolators | Linear, accelerate, decelerate and the three Material cubic curves. Concurrent curves that cannot share one easing and accelerate-decelerate use up to 24 linear intervals per segment with a warning. |
| Visibility | Skips hidden layers and their descendants with warnings. Editor canvas color and names do not affect playback. |
| Constraints | Up to 128 visible tracks, 256 keyframes per track and 4,096 source blocks, subject to project size and nesting limits. |

Read `warnings` even on success. Overlapping blocks on the same property, incompatible path data, unsupported effects and missing target IDs can stop conversion. Check `code` and `hint` in the error report. For example, split overlapping intervals and match each block's starting value to the previous endpoint.

## Sample results

We imported five [upstream ShapeShifter demos](https://github.com/alexjlockwood/ShapeShifter/tree/master/public/demos) into memory with GlyphTween 0.9 and ran `validate` at nine evenly spaced times including both endpoints. These results measure conversion and sampled warnings. They do not establish pixel equivalence to the editor.

| Demo | Tracks | Review findings |
|---|---:|---|
| playtopause | 3 | No warnings |
| morphinganimals | 2 | No warnings |
| visibilitystrike | 4 | Animated mask, no warnings |
| heartbreak | 10 | Initial alpha change approximated at 500 ms. Empty frame at 37.5% |
| searchtoclose | 5 | Sampled easing. Possible viewport clipping at 50% |

For flagged frames, inspect the preview or export a single sample with `glyphtween frame --project orbit.json --at 0.5 -o sample.svg`. The [regression tests](https://github.com/andzejsw/GlyphTween/blob/main/tests/import.rs) also check the original Orbit example's position, color and opacity, mask scope and error handling.
