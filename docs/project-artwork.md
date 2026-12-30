# Edit selected project tracks

These [timeline operations](timeline.md#edit-a-project) work on native v2 projects. For morphs, Boolean operations and layout, select distinct drawing tracks with a common parent, or select root tracks. Each operand must be a leaf without a mask or `clip_svg`. A shared parent can move, fade or clip the whole selection. For morphs and Boolean operations between parents, opt into `"cross_group":true`. GlyphTween maps the target into the source's coordinate system. Non-shared ancestors must be visible, opaque, unclipped and stationary with representable transforms. For manual placement, use [reparent_track](layers.md#change-parents-and-keep-world-motion).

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

### Morph during a hold

On an animated source, the SVG and pose must stay identical during the chosen interval. If you omit `end` and `return_at`, GlyphTween prefers a final hold. Otherwise it chooses the longest internal hold, taking the earliest tie. Supply just `at` to use the remaining part of a particular hold. A final hold reaches the target at 1. An internal hold reaches it halfway through the available time, then returns before existing motion resumes.

Use a static target without independent channels. Match the path order and contour structure. GlyphTween fits differing curve counts and keeps surrounding motion. For a single path per key, compatible changes to fill and stroke color, stroke width and opacity can animate through poses. Preserve fill rules, caps and joins. When an independent channel would override a paint change, edit that channel separately.

For a two-key animated source and a hidden static sibling named `target`, this recipe moves the source's final key to 55% and holds that shape until 65%. The morph ends at 95%.

```json
[
  {"op":"add_hold","track":"mark","index":2,"at":0.55},
  {"op":"morph_tracks","track":"mark","to":"target","at":0.65,"end":0.95}
]
```

For a hold from 20% through 70%, use the following operation to reach the target at 45% and return at 60%. The rest of the hold and the outgoing easing remain intact.

```json
[
  {"op":"morph_tracks","track":"mark","to":"target","at":0.3,"end":0.45,"return_at":0.6}
]
```

An internal interval needs `at < end < return_at <= hold end`. Omit `return_at` to return at the end of an internal hold. A final hold stays at the target unless you request a return. The specified easing controls the outward leg and the return is linear. An interval that overlaps existing motion fails. Use `keep_target` to retain the target layer.

## Morph a selection

```json
[
  {"op":"morph_sets","tracks":["left","right"],"targets":["top","bottom"],"at":0.1,"end":0.9}
]
```

Supply 1–64 IDs per side, with no repeats across the two lists. Equal lists morph in order, preserving separate paint and layer IDs for each source. Each pair follows the same hold, timing, `keep_target` and `cross_group` rules as `morph_tracks`. A failure rejects the whole recipe.

A group ID expands to its drawing leaves in depth-first layer order. Select visible, unclipped containers created by `group_track` without their own artwork. The 64-layer limit applies after expansion too. Do not select a group and its child together. The containers stay in the project. Set `cross_group` for distinct compatible parents, for example `{"op":"morph_sets","tracks":["day"],"targets":["night"],"cross_group":true}`.

Unequal lists combine each side into one compound path before morphing. Use `"combine":true` for the same behavior with equal lists, or `false` to require pairs. A combined selection needs static, untrimmed artwork with matching paint. The first member supplies the layer and paint order. Check overlapping contours for fill-rule changes and intervening layers for occlusion. Keeping multiple targets requires pairwise mode.

## Boolean operations

Use a recipe like this with `glyphtween timeline work.json --ops cut.json -o result.json --json`.

```json
[
  {"op":"boolean_tracks","tracks":["disc","hole"],"operation":"subtract","keep_target":true},
  {"op":"set_visibility","track":"hole","visible":false}
]
```

List two or more tracks in operand order, each containing one filled path. Compound paths are allowed. The first track receives the result and supplies its paint and opacity. Local transforms are applied to the geometry in the shared parent's coordinates. The [Boolean rules](path-ops.md#cut-a-hole) for `union`, `subtract`, `intersect` and `exclude` also apply here. Outline strokes first.

For `boolean_tracks`, the first track can animate `fill`, `fill_opacity` and `opacity` through poses or independent channels. Keep its geometry and transforms fixed and use static cutters. The result retains the source's paint animation. To cut across compatible groups, use `{"op":"boolean_tracks","tracks":["disc","hole"],"operation":"subtract","cross_group":true,"keep_target":true}`. The cutter remains in its original group.

Fully static Boolean operations and morphs replace the source keys and fold static channels into the result. Use identical SVG text and identical poses across each static operand's keys, with constant channel values. Apply trimming after editing, since path alignment can move a contour's starting point. Both operations consume the other tracks by default. Set `keep_target` to `true` to retain them with their existing visibility. Hidden artwork is available as input.

## Split a track by contour

For a path with two disjoint contours, give the second contour its own track, then edit its timing or paint independently.

```json
[
  {"op":"separate_track","track":"mark","new_ids":["right"]}
]
```

The first piece keeps the source ID. Further pieces appear immediately after it in contour order. Supply one unused ID per extra contour. Every key must have one path with the same contour count. The pieces inherit timing, poses, channels and parent. Choose a drawing leaf without a mask, clip or trim and stay within 128 tracks. Preview holes and overlaps carefully. Painting contours independently can fill a hole or change the opacity of an overlap.

## Add artwork and outline strokes

Use `import_tracks` to append a static SVG or Android VectorDrawable to a v2 project with the same viewBox. Supply the XML text in `source`. Existing tracks and project timing stay intact. Imported tracks span the project. Set `parent` to an existing track to attach the imported roots to it. Omit it for root-level placement. If conversion requires a warning, run standalone `import` to inspect it first.

Set `"fit":true` to center a different viewBox inside the project viewport with uniform scaling. The mapping is applied once to each imported root before any destination parent transform. Child transforms and clip geometry stay in their local coordinates. Without `fit`, a mismatched viewport fails validation.

```json
[
  {"op":"import_tracks","prefix":"badge","source":"<svg viewBox='0 0 24 24'><path id='rim' d='M4 4L20 4L20 20' fill='none' stroke='#175' stroke-width='2'/></svg>"},
  {"op":"outline_track","track":"badge/rim"}
]
```

An optional prefix adds `prefix/` to each imported ID. Collisions receive `-2`, `-3` and so on. Parent links follow the new names. Preview the import alone and inspect `changes.added` before referring to a generated ID.

`outline_track` applies the [stroke outline rules](path-ops.md) once to fixed SVG artwork and replaces the geometry on every key. Transform and opacity animation stay intact. Masks, changing geometry, trim and paint overrides are unsupported.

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
