# Combining filled shapes and outlining strokes

Both operations read one SVG, run the usual shape and style normalization, and return a static SVG with the same viewBox. They operate on geometry in document order, including off-canvas parts of shapes.

## Cut a hole

Save this example as `disc.svg`.

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
  <circle cx="12" cy="12" r="10" fill="#087b89"/>
  <circle cx="12" cy="12" r="6"/>
</svg>
```

```sh
glyphtween boolean disc.svg --operation subtract -o ring.svg
```

Each path or basic shape is one operand. A compound path, including any holes, counts as one operand. Supply at least two. The result uses the first path's fill color, fill opacity and element opacity. Later colors and opacities have no effect on which areas are cut. Each operand uses its own `nonzero` or `evenodd` fill rule. Open contours close implicitly for filling.

| Operation | Area kept |
|---|---|
| `union` | Inside any operand |
| `subtract` | Inside the first operand and outside all later operands |
| `intersect` | Inside every operand |
| `exclude` | Inside an odd number of operands |

The output is one compound path with opposite winding for holes. An empty result contains a single invisible `M0 0 Z` path so it can still pass through `normalize`. A path with `fill="none"` or a positive-width stroke produces `BOOLEAN_PAINT`. Convert strokes first or remove unwanted paint.

## Turn a stroke into a fill

```sh
glyphtween outline strokes.svg -o filled.svg
glyphtween boolean filled.svg --operation union -o silhouette.svg
```

The second command is useful when the outlined file contains two or more paths and you want one silhouette. For example, an outlined plus sign made from two separate lines can be combined this way.

`outline` requires at least one positive-width stroke. It honors butt, round and square caps, miter, bevel and round joins, and the miter limit. It converts stroke color and stroke opacity to fill color and fill opacity. Crossing subpaths of a single stroke remain one paint operation, preserving transparency at the intersection. Separate elements keep their original paint order. A zero-length segment paints a dot with a round cap, a square with a square cap, and nothing with a butt cap.

An existing fill stays below the new stroke outline. On a shape with both a fill and a stroke, element opacity applies to the two paints together. Splitting them could change the appearance, so `OUTLINE_OPACITY` asks you to resolve that opacity first. Set `fill="none"` on stroke-only artwork, especially on open curves. For skew or nonuniform scaling, outline before applying the transform. The shared normalizer rejects nonuniform stroke transforms and dashed strokes.

## JSON requests

Pass these requests individually to `glyphtween run` or the Rust `execute` function. The SVG is returned in `svg`.

```json
{"command":"boolean","operation":"subtract","svg":"<svg viewBox='0 0 24 24'><circle cx='12' cy='12' r='10'/><circle cx='12' cy='12' r='6'/></svg>"}
```

```json
{"command":"outline","svg":"<svg viewBox='0 0 24 24'><path d='M4 12H20 M12 4V20' fill='none' stroke='blue' stroke-width='3' stroke-linecap='round'/></svg>"}
```

## Precision and limits

Kurbo expands strokes and GlyphTween adaptively subdivides curves before clipping with iOverlay. New boundaries use straight segments. The subdivision tolerance is 1/16,384 of the larger viewBox dimension, reduced to at most 1/64 of the stroke width for outlines. A shared integer grid spans 10 million to 100 million steps along that dimension. Very small details can disappear. Inspect the result at the intended display size, particularly at tight cusps and narrow gaps.

The normal input and output limits are 1,024 paths and 16,384 commands. Stroke expansion accepts up to 512 curved commands per path. Subdivision allows 32,768 vertices per request and 20 levels of recursion. All clipping passes share budgets of 262,144 edges, 4,194,304 bounding-box comparisons and 131,072 potentially intersecting pairs. `PATH_OP_LIMIT` means the drawing needs simplifying or splitting. `PATH_OP_RANGE` means the coordinates, origin or stroke widths are outside the working scale. Move the viewBox closer to the drawing or rescale the artwork.

When matching compound strokes for a morph, GlyphTween also checks overlapping bounds more closely. Separate diagonal or curved strokes can fade independently if subdivision proves that their full cap and join extents stay apart. Ambiguous cases retain the existing collapse or crossfade behavior.
