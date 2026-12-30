# Migrate a ShapeShifter project

For static SVG or Android VectorDrawable sources, see [XML import and export](xml.md).

<img src="orbit.svg" width="112" alt="A star orbiting a crescent moon">

Use [orbit.shapeshifter](orbit.shapeshifter) to try the workflow from the repository root.

```sh
glyphtween import docs/orbit.shapeshifter -o orbit.json --json
glyphtween validate orbit.json --frames 9 --json
glyphtween preview orbit.json --frames 9 --columns 3 -o orbit.png
glyphtween export orbit.svg --project orbit.json
```

The importer reads ShapeShifter versions 1, 2 and 3. All three use a `layers.vectorLayer` root and `timeline.animation` blocks. Legacy files without a version are treated as version 1. Version 2 added custom interpolators and version 3 added transforms on paths. The importer rejects newer versions.

The output is a self-contained [GlyphTween version 2 timeline](timeline.md). Keep your source file for further editing in ShapeShifter. For an in-memory conversion, pass `{"command":"import","source":…}` to [the agent API](agents.md) with the source object in place of the ellipsis.

## Compatibility

| Source | Result |
|---|---|
| Vector and groups | Preserves dimensions, root alpha, parent relationships, rotation, pivot, translation and scale. Source IDs become track IDs. |
| Paths | Compatible path data, winding rules, RGB or Android ARGB hex colors, fill and stroke alpha, width, joins, miter limits and caps. |
| Path transforms | Static and animated scale and rotation about a pivot, then translation in the parent group's coordinates. |
| Masks | Static or animated clipping of the following siblings in the same group. |
| Trimming | Uses the timeline's stroke trim controls. Follow the [stroke restrictions](timeline.md). |
| Timing | Block boundaries use whole milliseconds. Gaps hold the preceding value. A delayed initial numeric jump takes 1 ms and emits a warning. |
| Interpolators | Linear, accelerate, decelerate, accelerate-decelerate, the three Material cubic curves, bounce, anticipate, overshoot, anticipate-overshoot and custom paths. |
| Visibility | Skips hidden layers and their descendants with warnings. Editor canvas color and names do not affect playback. |
| Constraints | Up to 128 visible tracks, 256 keyframes per track and 4,096 source blocks, subject to project size and nesting limits. |

Read `warnings` even on success. Overlapping blocks on the same property, incompatible path data, unsupported effects and missing target IDs can stop conversion. Check `code` and `hint` in the error report. For example, split overlapping intervals and match each block's starting value to the previous endpoint.

## Custom easing and approximations

The block's `interpolator` may be a path string such as `M0 0 C.1 0 .4 .75 .5 .75 C.6 .75 .9 1 1 1`. Here the layer travels 75% of the way by the midpoint. The importer keeps that joint even when it falls between whole milliseconds. Each segment that fits a timeline easing curve retains its own cubic timing.

Use one open path from `(0,0)` to `(1,1)` with 1–32 line, quadratic or cubic segments. Anchor x coordinates must increase strictly. As in ShapeShifter, coordinates are rounded to three decimals and control points are confined horizontally to their segment. Convert easing arcs to cubics first. Unknown preset names and invalid paths return errors.

`ANTICIPATE`, `OVERSHOOT` and `ANTICIPATE_OVERSHOOT` now retain their polynomial timing. GlyphTween splits curves at turning points and restricts a spline to the part between consecutive keys. This keeps compatible custom curves intact even when another property inserts a key. The importer adds keys where a value reaches a paint or trim limit. Transforms and path geometry can travel beyond their endpoints. Opacity and trim fractions stay within 0–1, and stroke widths stay nonnegative.

The importer reports remaining approximations in `warnings`.

| Case | Handling |
|---|---|
| `BOUNCE` | Preserve the quadratic arcs. Smooth the small discontinuities from rounded constants over the last millionth of the block before each jump and the endpoint. |
| `ACCELERATE_DECELERATE` alone or shared by synchronized properties | Match the cosine value and slope at the ends of up to 16 cubic intervals. With 16 intervals, normalized progress error on the test curve stays below 0.000002. |
| Conflicting easing on one layer or unrepresentable intervals | Use up to 64 linear intervals per segment, placing more samples where a straight line misses the curve most. |

Each layer allows 256 keys. Dense input can leave fewer intervals for approximation. Check fast turns in a preview. Colors are still quantized to 8-bit channels.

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
