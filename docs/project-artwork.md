# Edit selected project tracks

These [timeline operations](timeline.md#edit-a-project) work on native v2 projects. Select distinct drawing tracks with a common parent, or select root tracks. Each operand must be a leaf without a mask or `clip_svg`. A shared parent can move, fade or clip the whole selection. Use [reparent_track](layers.md#change-parents-and-keep-world-motion) first when moving between groups.

## Morph two tracks

Save this request as `transition.json` and run `glyphtween run transition.json`. The output contains the edited project. The square holds for 200 ms, changes shape and color over 400 ms, then holds the triangle for 200 ms.

```json
{
  "command":"timeline",
  "project":{"version":2,"duration_ms":800,"tracks":[
    {"id":"mark","keyframes":[
      {"at":0,"svg":"<svg viewBox='0 0 24 24'><path d='M4 4H20V20H4Z' fill='#175'/></svg>"},
      {"at":1,"svg":"<svg viewBox='0 0 24 24'><path d='M4 4H20V20H4Z' fill='#175'/></svg>"}
    ]},
    {"id":"target","hidden":true,"keyframes":[
      {"at":0,"svg":"<svg viewBox='0 0 24 24'><path d='M4 4L20 12L4 20Z' fill='#359'/></svg>"},
      {"at":1,"svg":"<svg viewBox='0 0 24 24'><path d='M4 4L20 12L4 20Z' fill='#359'/></svg>"}
    ]}
  ]},
  "ops":[
    {"op":"morph_tracks","track":"mark","to":"target","at":0.25,"end":0.75,"easing":"ease-in-out"}
  ]
}
```

`track` receives the new keyframes. Its ID, parent, visibility, paint order, start, duration and playback direction stay intact. The optional interval uses authored local key times with `0 <= at < end <= 1`. The defaults span the full track with linear easing. A reversed track plays those keys backward.

GlyphTween matches compatible paths and interpolates paint, translation, scale, rotation, pivot and opacity. Geometry and paint must fit one output track. Morph independently painted paths separately when their motion requires multiple tracks.

## Boolean operations

Use a recipe like this with `glyphtween timeline work.json --ops cut.json -o result.json --json`.

```json
[
  {"op":"boolean_tracks","tracks":["disc","hole"],"operation":"subtract","keep_target":true},
  {"op":"set_visibility","track":"hole","visible":false}
]
```

List two or more tracks in operand order, each containing one filled path. Compound paths are allowed. The first track receives the result and supplies its paint and opacity. Local transforms are applied to the geometry in the shared parent's coordinates. The [Boolean rules](path-ops.md#cut-a-hole) for `union`, `subtract`, `intersect` and `exclude` also apply here. Outline strokes first.

Both operations above replace the source's old keys and fold static channels into the result. They consume the other tracks by default. Set `keep_target` to `true` to leave all other tracks in place, including their existing visibility. Hidden artwork is available as input. Use identical SVG text and identical poses across each operand's keys, with constant channel values. Apply trimming after editing, since path alignment can move a contour's starting point.

## Align and distribute

```json
[
  {"op":"align_tracks","tracks":["a","b","c"],"edge":"center_y","reference":"first"},
  {"op":"distribute_tracks","tracks":["a","b","c"],"axis":"x","spacing":"gaps"},
  {"op":"align_tracks","tracks":["title"],"edge":"center_x","reference":"canvas"}
]
```

Alignment uses tight curve bounds after local transforms, excluding stroke width, trimming and clipping. Keep geometry and transforms fixed. Paint can animate. The edits adjust active translation channels or pose translations and preserve track order.

* `edge` accepts `left`, `right`, `top`, `bottom`, `center_x`, `center_y` or `center` for both axes.
* `reference` defaults to the combined `selection` bounds. Use `first` for the first listed track or `canvas` for the viewBox. Canvas alignment requires root tracks and works with a single track.
* Distribution requires at least three tracks. It sorts by center along `x` or `y`, using selection order for ties. The two outer centers remain fixed. Default `centers` spacing sets equal distances between centers. Choose `gaps` for equal free space between edges. Move the outer tracks farther apart if the shapes would overlap.
