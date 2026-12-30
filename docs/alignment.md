# Align icon geometry

Use `check` or plain `animate` for compatible paths. Use `fix` to save a repaired pair, `morph` to build and check a transition, or `animate --auto` to create an editable project. All commands work offline.

## Control a pair

```sh
glyphtween points examples/play.svg --path 1 --subpath 2 --json
glyphtween points examples/pause.svg --path 1 --subpath 2 --json
glyphtween fix examples/play.svg examples/pause.svg --align docs/align.json --output-dir fixed
glyphtween morph examples/play.svg examples/pause.svg --align docs/align.json --strict -o guided.svg --json
```

The [example rules](align.json) keep both halves of the play triangle paired with their respective pause bars and pin their first anchors. The CLI accepts a file, an inline JSON array or `-` for stdin. In a [JSON request](agents.md), put that array directly in `align`. For `animate` also set `auto` to true. Use two inputs with equal path counts.

```json
[
  { "path": 1, "subpaths": [1, 2], "pins": [[1, 1, 1], [2, 1, 1]] }
]
```

Indices start at 1. Use one rule per selected source path and specify at least one of `subpaths` and `pins`.

| Field | Meaning |
|---|---|
| `path` | Source path number, default 1. Use `--map` or JSON `map` separately to control target path order. |
| `subpaths` | Complete permutation of target subpaths for this path in source order. For example, `[2,1]` maps the first source contour to the second target contour. Omit for automatic pairing. |
| `pins` | Each triple gives the source subpath, the source anchor and the anchor in its paired target subpath. Read the original normalized anchor indices with `points` before any subdivision. |

A selected pair needs equal subpath counts and matching open or closed contours. Pins must be distinct and follow one consistent traversal, with wraparound on closed paths. Open endpoints must pair with endpoints. Nonzero compound fills require consistent winding changes across contours to preserve holes. Invalid rules produce `INVALID_ALIGNMENT`, `INVALID_SUBPATH_MAP` or `INVALID_PIN`. Inspect the path number and hint before retrying.

Without pins, the pair solver scores anchor positions, tangents, corner angles and progress along the contour. It can insert points on either side while preserving the original curves through subdivision. The start search is bounded to keep detailed shapes tractable. Inspect ambiguous or symmetric outlines and pin a distinctive corner when the automatic match rotates an icon unexpectedly.

## Align a sequence

```sh
glyphtween animate examples/play-unsplit.svg examples/pause.svg examples/play-unsplit.svg --auto --duration 700 --project cycle.json
glyphtween validate cycle.json --frames 17 --strict --json
glyphtween export cycle.svg --project cycle.json
```

For 3 to 256 inputs, the first icon sets the viewBox. Each path is matched against its first appearance. By default, the key with the most curves in each contour sets the shared command count. A single geometry is used on both sides of each key. Missing paths fade at the nearest available geometry. The same easing applies to each interval. For custom timing edit the resulting [timeline](timeline.md).

### Guide selected inputs

This loop holds the pause icon for the middle third. Both bars stay paired with the same halves of the play triangle. The final key returns to the first geometry.

```sh
glyphtween animate examples/play.svg examples/pause.svg examples/pause.svg examples/play.svg --auto --loop --duration 900 --states '[{"input":2,"map":[1],"align":[{"path":1,"subpaths":[1,2],"pins":[[1,1,1],[2,1,1]]}]}]' --project held.json
glyphtween frame --project held.json --at 0.5 -o held.svg
```

`--states` accepts a file, an inline array or `-` for stdin. Use the same array in the `states` field of an `animate` request with `auto: true` and `keyframes`. Supply one entry per selected input. Each entry requires `input` and at least one of `map` and `align`. Omit entries for fully automatic matching. Keep top-level `map` and `align` for two-input requests.

| Field | Meaning |
|---|---|
| `input` | Target key number, from 2 through the last input. Every rule uses input 1 as its source. |
| `map` | Complete permutation of target paths in input 1 order. A value of `[2,1]` swaps two paths. The selected input and input 1 need equal path counts. Other inputs can still add or drop paths. Check the paint order where paths overlap. |
| `align` | Array of the pair rules above. Use `points` on input 1 and on the selected target. Path, subpath and anchor numbers refer to the original normalized artwork, even when another key adds curves or inserts a track. |

On a guided path the solver aligns each target to input 1, then subdivides each original source edge enough to accommodate every key. This keeps pinned points at the same command index throughout the sequence. Match the subpath counts of the source and each guided target before pinning. An automatic split of the source would change its anchor numbers.

With `states`, repeated copies of the same SVG text share their constraints and retain every time slot. Supply a rule once for a hold. When repeating input 1, keep its original order and pin each point to itself. For conflicting pins, the `INVALID_PIN` response gives the source path in `path` and identifies the input, subpath and points in `hint`.

Automatic sequences allow 128 tracks, 128 subpaths per path, 1,024 curves per aligned subpath including closure and 131,072 animated path commands across intervals. Expanded easing may introduce additional intervals. A convex solid polygon can split to meet two separated polygons. For other changes in compound contour count, separate the artwork into paths or prepare compatible keys with [edits](geometry.md).

Pair repair can also collapse extra contours into a covered region of an overlapping stroke. Curved round strokes use interior points when there is enough coverage for a round cap, including curves with repeated endpoint controls. A square cap can fit at the intersection of two sufficiently long perpendicular strokes. When safe coverage cannot be established, the tool can warn and crossfade. Inspect opacity around the midpoint on translucent strokes.
