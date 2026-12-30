# Edit timing on one channel

Pass these operations to [timeline](timeline.md#edit-a-project) as a JSON array. This recipe for [motion.json](motion.json) makes a second badge, gives it a reversed fade and starts it 100 ms later. The first badge pauses its morph during the first quarter of its own motion. Its fade keeps running.

```json
[
  {"op":"duplicate_track","track":"badge","new_id":"echo"},
  {"op":"set_channel","track":"badge","property":"opacity","keys":[
    {"at":0,"value":1,"easing":"ease-in"},{"at":1,"value":0}]},
  {"op":"copy_channel","track":"badge","property":"opacity","to":"echo"},
  {"op":"reverse_channel","track":"echo","property":"opacity"},
  {"op":"add_hold","track":"badge","index":1,"at":0.25},
  {"op":"stagger_tracks","tracks":["badge","echo"],"start_ms":0,"step_ms":100}
]
```

Save the array as `recipe.json` and run `glyphtween timeline docs/motion.json --ops recipe.json -o badges.json`.

## Select keys

Indices start at 1 in the current array, after preceding edits. Times use the track's local 0–1 scale before playback reversal. For the four operations below, supply `track` and optionally `property` to edit an existing independent channel such as `translate_x`, `rotation` or `fill`. Omitting `property` selects the SVG keyframes and their attached poses. Other channels keep their own timing.

| Operation | Additional fields | Effect |
|---|---|---|
| `move_keys` | `first`, `last`, `at` | Move the inclusive block to start at `at`, keeping the time gaps. Use the same index twice for a single key. |
| `retime_keys` | `first`, `last`, `at`, `end` | Fit two or more keys into the interval from `at` to `end`. Preserve relative spacing and outgoing easing. |
| `add_hold` | `index`, `at` | Hold the chosen value until `at`, strictly before the next key. For the final key, start holding its value at `at`, strictly after the previous key. |
| `remove_hold` | `index` | Select the first key of an identical adjacent pair. Resume the second key's outgoing curve from the first time. For a terminal pair, keep the endpoint and extend the incoming motion. |

Keep times strictly increasing. Moving or retiming across another key fails. The first and last times stay fixed at 0 and 1. Holds compare the stored channel values or both the SVG text and pose. A channel or geometry track needs 2–256 keys, including any extra keys required to render complex easing.

## Copy, reverse and stagger

- `copy_channel` takes `track`, `property` and a destination track ID in `to`. It replaces that property's complete independent key array on the destination. The destination keeps its own start, duration and playback direction.
- `reverse_channel` takes `track` and `property`. It mirrors the times, reverses values and assigns each reversed curve to the correct outgoing interval. For example, `ease-in` becomes `ease-out`. A curve such as `bounce` becomes `reversed(bounce)`. Only one `reversed(...)` wrapper is allowed. Reversing again removes it.
- `stagger_tracks` takes 2–128 distinct IDs in `tracks`, an initial `start_ms` and a positive `step_ms`. Starts follow the listed order. Explicit durations stay fixed. Omitted or null durations still end at the project boundary. In the example the first badge runs for 500 ms and the second for 400 ms. Set explicit durations first for equal-length motions. Every track must fit in the project.
