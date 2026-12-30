# Convert and flatten layers

These [timeline edits](timeline.md#edit-a-project) work on version 2 projects. Each `track` is an existing layer ID. The same operations work through the CLI, Rust, batch and MCP.

## Turn a drawing into a clipping path

In the [sunrise project](layers.json), `sky` paints a background before its children `sun` and `ridge`. This recipe uses the animated sky outline to clip those children and stops drawing the background.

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
- A fixed group translation works with independent child transform channels. Other group transforms require child transforms on geometry keys. Paint and trim channels keep their own timing.

An incompatible edit reports the one-based operation number and a hint. The CLI writes the result only after the complete recipe and project pass validation.
