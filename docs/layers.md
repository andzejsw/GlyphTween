# Edit layers and their paths

These [timeline edits](timeline.md#edit-a-project) work on version 2 projects. Each `track` is an existing layer ID. The same operations work through the CLI, Rust, batch and MCP.

## Copy a group and hide layers

Try a variation of the [sunrise project](layers.json) without the ridge. Save this recipe as `variation.json`.

```json
[
  {"op":"duplicate_group","track":"sky","new_id":"preview"},
  {"op":"set_visibility","track":"sky","visible":false},
  {"op":"set_visibility","track":"preview/ridge","visible":false}
]
```

```sh
glyphtween timeline docs/layers.json --ops variation.json -o preview.json
glyphtween frame --project preview.json --at 0.5 -o preview.svg
```

`duplicate_group` appends the selected layer and all its descendants in their original list order. The copy keeps the original layer’s parent. Each copied descendant gets the ID `new_id/original-id`, even several levels down. Here the new IDs are `preview`, `preview/sun` and `preview/ridge`. The command checks for ID collisions and the 128-track limit. Use `duplicate_track` for a single layer without its children.

`set_visibility` with `visible: false` stores `"hidden": true` on the selected track. Rendering skips its entire subtree, including clip definitions. The project keeps every track, key and channel. Use `visible: true` to clear that flag. A hidden ancestor still hides the layer, and children hidden individually stay hidden when you show the group.

## Change parents and keep world motion

To move the sun out of the original sky while keeping its position and motion, use this recipe on `docs/layers.json`.

```json
[{"op":"reparent_track","track":"sun","parent":null}]
```

Set `parent` to an existing track ID to move inside another group. Descendants follow the moved layer. GlyphTween changes the layer’s local transforms to preserve its world transform between keys. Its list index stays fixed. The new hierarchy determines paint order, visibility, clipping and group opacity. For example, the detached sun now paints after the ridge.

Shared ancestors cancel out. For each remaining step out of a group or into another, the [transform limits below](#flatten-one-group) apply. Entering a group also requires constant nonzero scale on both axes because the inverse of an animated scale generally needs a different curve. GlyphTween rejects cycles, shear and unsupported combinations of animation clocks. To keep the current local poses and inherit a new parent’s motion, use `group_track`.

## Edit paths across every key

To edit one key, add its one-based `index` to `edit_paths`. See [single-key edits and repair](agents.md#preview-an-edit). Omit the index to apply the whole recipe to every key.

Use `edit_paths` with a nested [geometry recipe](geometry.md#operation-reference). This complete request combines two adjacent paths into one compound path, then shifts only its second contour one unit to the right. Run it with `glyphtween run -`.

```json
{
  "command":"timeline",
  "project":{"version":2,"duration_ms":800,"tracks":[
    {"id":"bars","keyframes":[
      {"at":0,"svg":"<svg viewBox='0 0 24 24'><path d='M4 4H8V20H4Z'/><path d='M12 4H16V20H12Z'/></svg>"},
      {"at":1,"svg":"<svg viewBox='0 0 24 24'><path d='M4 8H8V20H4Z'/><path d='M12 2H16V20H12Z'/></svg>"}
    ]}
  ]},
  "ops":[{"op":"edit_paths","track":"bars","ops":[
    {"op":"combine","path":1},
    {"op":"transform","path":1,"subpath":2,"matrix":[1,0,0,1,1,0]}
  ]}]
}
```

To turn each contour back into a path, run this recipe on the resulting project.

```json
[{"op":"edit_paths","track":"bars","ops":[{"op":"separate","path":1}]}]
```

Each key’s SVG is normalized to absolute cubic geometry. Path and point numbers start at 1 and follow the current geometry after earlier edits. The recipe runs on the chosen track’s geometry keys only. Its timing, poses, channels, static `clip_svg` and descendants stay intact. All keys must accept the edits and the resulting project must still animate. Check the fill around holes and overlapping contours. Combining requires identical paint and stroke settings, and separating can fill a hole.

## Turn a drawing into a clipping path

In the original sunrise project, `sky` paints a background before its children `sun` and `ridge`. This recipe uses the animated sky outline to clip those children and stops drawing the background.

```json
[{"op":"convert_track","track":"sky","mask":true}]
```

Set `mask` to `false` to draw the path again and release the clip. Both directions keep the layer ID, parent, children, paint, geometry, property channels and timing. A clip uses the path's filled area and winding rule. Stroke width and paint color do not define its boundary. A mask with no children draws nothing. Use `group_track` to put artwork under it.

Keep at least one drawing track. If a drawing already has a static `clip_svg`, move the static clip to a separate parent first. A single track cannot hold both types of clip.

## Flatten one group

Run this example on the original project from the repository root.

```sh
glyphtween timeline docs/layers.json --ops '[{"op":"flatten_group","track":"sky"}]' -o flat.json
glyphtween frame --project flat.json --at 0.5 -o noon.svg
```

The sky still paints. The sun and ridge become root tracks immediately after the sky, with the sky's motion included in their poses. The ridge keeps its own clip. For a nested group, the children take the group's parent. Deeper descendants stay attached to their current tracks. Layer IDs and paint order are preserved. For an imported group that paints nothing, follow `flatten_group` with `remove_track` on its ID to drop the empty layer.

Flattening preserves motion between the keys. These conditions keep the combined transform representable.

- A fixed group transform allows different child timings. For unequal group scales, child rotation must stay fixed at a multiple of 90° to avoid shear.
- For an animated group transform, match the children's start, duration, direction, key times and outgoing easing to the group. Use linear or single cubic easing intervals. If group rotation or scale changes, the children may translate but must have zero rotation and unit scale.
- Group transform channels can be constant or match the group's geometry key times and easing. Keep the group's opacity at 1. Group opacity and clipping can affect overlapping artwork. Keep groups with `mask` or `clip_svg` intact.
- A fixed group translation works with independent child transform channels. With `translate_x` alone, for example, the horizontal offset goes into that channel and the vertical offset into the poses. Other group transforms require child transforms on geometry keys. Paint and trim channels keep their own timing.
- Flattening a hidden group sets `hidden` on its promoted children to keep them out of the rendered artwork.

An incompatible edit reports the one-based operation number and a hint. The CLI writes the result only after the complete recipe and project pass validation.
