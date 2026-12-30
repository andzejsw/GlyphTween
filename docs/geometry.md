# Edit SVG paths offline

Use `points` to see the anchors and `measure` to locate a point on a curve. Send an ordered list of operations to `edit` for a static, normalized SVG ready for `check`, `morph` or another editing pass. The same operations work inside [timeline edits](timeline.md#edit-a-project) with `edit_paths` on all geometry keys of a track or on one selected `index`.

For a v2 project, run `glyphtween points docs/trace.json --track mark --index 2`. Supply `project`, `track` and a one-based key `index` in JSON. The anchor coordinates belong to the authored SVG before track poses, parent transforms, trimming or playback reversal. Use `measure` at a time for project coordinates.

To change every adjacent key with identical SVG text, set `"linked":true` on an indexed `edit_paths` or on `set_key` with `svg`. Only the geometry propagates. Each neighboring key keeps its timing, easing and pose. Matching stops at the first differing SVG on either side. Use `repair` separately to reconcile command counts across the track.

## Cut a triangle into two paths

```sh
glyphtween points examples/play-unsplit.svg
glyphtween edit examples/play-unsplit.svg --ops docs/edit.json -o split.svg --json
glyphtween points split.svg --path 2
glyphtween morph split.svg examples/pause.svg --strict -o split-pause.svg --json
```

The [input](../examples/play-unsplit.svg) has three points at (6,4), (18,12) and (6,20). The closing edge back to (6,4) counts as segment 3. Here is the full [edit file](edit.json).

```json
[
  {"op":"insert","segment":1,"at":0.5},
  {"op":"insert","segment":3,"at":0.5},
  {"op":"split","point":4,"other":2},
  {"op":"transform","path":1,"matrix":[1,0,0,1,-1,0]},
  {"op":"transform","path":2,"matrix":[1,0,0,1,1,0]}
]
```

After the first insertion the lower sloping side becomes segment 3. The second insertion puts point 4 at (12,16). Cutting from point 4 to point 2 makes two closed shapes. Translating each half by one unit leaves a two-unit gap.

## Address points and handles

- All indices start at **1** and refer to the current geometry after earlier edits. The default `path` and `subpath` are 1. Paths follow normalized document order. Each move command starts a subpath.
- Normalization resolves local instances and transforms, then converts shapes, straight segments and quadratic curves into absolute cubics. SVG arcs use the [normalizer’s cubic approximation](../README.md#prepare-ordinary-svg-icons). Coordinates are in the resulting viewBox.
- Each anchor has a `point` index, its `xy` position and absolute `in` and `out` control points. Missing handles at open endpoints are `null`. Segment N runs from point N to the next point. A closed contour wraps to point 1 and includes any implicit straight closing edge.
- `points` always returns JSON. In the file-free API, request `"fields":["anchors"]` for one contour or `"fields":["segments","closed"]` to skip coordinates.

## Measure and bend a contour

```sh
glyphtween measure examples/play-unsplit.svg --path 1 --subpath 1 --nearest 2,12 --distance 4
glyphtween measure docs/trace.json --track mark --at 0.5 --nearest 10,10
```

`measure` reads one normalized contour, including the closing edge. Its JSON gives `bounds` as `[min_x,min_y,max_x,max_y]` at the curve extrema, `length` in SVG units, `closed`, `segments` and `winding`. Measurements exclude stroke width. Winding follows signed area in SVG coordinates, where y increases downward. It can be `clockwise`, `counterclockwise`, `degenerate` for zero net area or `open`. A self-intersecting shape can have zero net area.

For a native v2 project, supply `--track ID`. The optional `--at` is a playback fraction from 0 to 1, defaulting to 0. The calculation uses the same timing, easing and reverse playback as `frame`. It includes transforms on the track and its ancestors. You get the selected contour in project coordinates, including parts hidden by clipping, trim or visibility. Child geometry is excluded. Geometry edit coordinates remain local to the key. To measure a standalone SVG, omit both options.

- `--distance` requests a `point` at a distance along the contour from its first anchor. Use a value from zero through the measured length.
- `--nearest X,Y` projects a coordinate onto the contour. The returned `nearest` includes the straight-line `gap` to that coordinate.
- Both locations include `xy`, distance along the contour, one-based `segment` and its local cubic parameter `at`. Lengths and projections are numerical estimates. Use `segment` and `at` directly for `insert` or `bend` when `0 < at < 1`. For an endpoint, use `move` on the anchor.

The command above finds the nearest point to (2,12) at (6,12), halfway along segment 3. To bow that vertical edge outward through (2,12), pass this array to `edit --ops`.

```json
[{"op":"bend","segment":3,"at":0.5,"delta":[-4,0]}]
```

In file-free requests use `"command":"measure"` with `svg` and optional `path`, `subpath`, `distance` and `nearest` (an `[x,y]` pair). Request `"fields":["nearest"]` for the projection alone.

## Operation reference

Each object takes `op` and an optional `path`. Operations through `close` also accept `subpath`. Coordinates and displacements use `[x,y]` pairs.

| Operation | Additional fields | Effect |
|---|---|---|
| `move` | `point`, `to` | Translate the anchor and its curved handles. Keep straight adjacent edges straight. |
| `handle` | `point`, `side` (`in` or `out`), `to`, optional `mode` | Set one control point. The default `disconnected` leaves the other handle untouched. `mirrored` reflects the new handle across the anchor. `asymmetric` keeps the opposite handle's length while aligning it in the opposite direction. Both linked modes require two handles and apply to this edit only. |
| `corner` | `point` | Collapse the handles at this anchor onto the anchor itself. |
| `bend` | `segment`, `at`, `delta` | Shift the point at the specified parameter by the given displacement, keeping both anchors fixed. Use a parameter strictly between 0 and 1. Close to either end, even a small bend can require large handle movements. |
| `duplicate` | `point` | Insert a coincident anchor immediately after this one with a zero-length edge. Move the copy separately. |
| `append` | `to` | Extend the end of an open contour with a straight segment. |
| `insert` | `segment`, `at` | Subdivide a cubic by de Casteljau’s algorithm. The parameter must be strictly between 0 and 1. Half the parameter range can differ from half the distance along a curve. |
| `delete` | `point` | Remove the point and retain neighboring outer handles when joining curves. Keep at least two open or three closed points. |
| `smooth` | `point` | Make two symmetric handles using one sixth of the vector between neighboring anchors. |
| `straighten` | `segment` | Put both handles at equal thirds of the straight line. |
| `reverse` | none | Reverse winding and swap incoming and outgoing controls. This can change nonzero fills. |
| `open` | optional `point` | Start at that point and keep the last edge. The two open ends coincide and can be moved independently. |
| `close` | none | Join the ends with a straight segment if necessary, then close the contour. |
| `add_contour` | `points`, optional `closed` | Append a new subpath to the selected path with the same paint. Supply at least two coordinate pairs for an open polyline (default), or three for a closed polygon. When `closed` is true, omit the repeated starting point. |
| `split` | `point`, plus `other` for a closed path | Split an open path at an interior point. For closed paths choose two nonadjacent points at distinct positions. Close each half with the cut edge. The first path follows the original direction starting at `point`, and the second follows immediately in document order. |
| `merge` | none | Join to the next path. For open paths, connect different ends with a straight line. Closed paths must have opposite straight final edges from a cut. Both edges are removed. |
| `combine` | none | Put this path and the next into one compound path without connecting their contours. |
| `separate` | none | Expand a compound path into adjacent paths, one per contour. |
| `fit` | `points`, `tolerance` | Replace one contour with an open cubic fit through sampled coordinates. |
| `simplify` | `tolerance` | Merge suitable neighboring segments on one contour while keeping its endpoints and closure. |
| `transform` | `matrix`, optional `subpath` | Transform the entire path unless a subpath is given. The SVG matrix `[a,b,c,d,e,f]` maps (x,y) to (ax + cy + e, bx + dy + f). Paint and stroke width stay fixed. |

`split` and `merge` work on single-contour paths. Use `separate` first for compound inputs. `merge` and `combine` require identical normalized styles. Check fills and opacity at cuts and around holes. A split can expose a stroked edge, and separating a hole can fill it in. The editor does not perform Boolean unions or check that a cut lies inside a concave shape.

## Script a curve edit

Send this request through `glyphtween run -`, Rust’s `execute`, a batch item or the MCP tool. It adds a point at the top of an arch and sets its outgoing control point.

```json
{
  "command":"edit",
  "svg":"<svg viewBox='0 0 24 24'><path fill='none' stroke='teal' d='M2 14 C2 2 22 2 22 14'/></svg>",
  "ops":[
    {"op":"insert","segment":1,"at":0.5},
    {"op":"handle","point":2,"side":"out","to":[16,5]}
  ],
  "fields":["svg","warnings"]
}
```

For file workflows, `--ops` accepts a JSON array from a file, an inline argument or stdin with `-`. The CLI writes only after the full list succeeds. Existing outputs require `--force`. With `--json`, success reports the output path, edit count, resulting path count and warnings. An operation failure reports its one-based index as `command`, along with a code, hint and path when available. Run `glyphtween schema --command edit` to discover the accepted fields.

One request accepts 1–256 operations. Each edited path supports up to 128 subpaths with 1,024 segments each. The icon limit is 1,024 paths and 16,384 normalized commands. Keep coordinates and matrix entries between −10¹² and 10¹².

## Fit and simplify a contour

Run the following operations with `edit --ops` on a stroke or inside `edit_paths` on a track. The first operation replaces the first subpath. The second can remove redundant segments.

```json
[
  {"op":"fit","points":[[2,12],[5,7],[9,6],[14,9],[20,12]],"tolerance":0.2},
  {"op":"simplify","path":1,"subpath":1,"tolerance":0.05}
]
```

Use a positive finite tolerance up to 1,000,000 in local SVG units. Smaller values preserve more detail. `fit` accepts 2–4,096 samples with absolute coordinates up to 10⁹. It skips consecutive duplicates and needs two distinct points. It checks the fit at sample positions and preserves both endpoints. The result is open even when replacing a closed shape. Use `close` explicitly if needed.

`simplify` checks proposed merges against the source curves. It may keep every segment. Neither operation guarantees unchanged stroke length, winding or filled area. Inspect the result with `points` and `preview`. For animated artwork, compare the other keys and use `repair` if the command counts diverge.
