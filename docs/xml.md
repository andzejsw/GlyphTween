# From SVG or Android XML to an editable timeline

`import` reads a static SVG or Android VectorDrawable. It identifies XML by the document root. Everything runs locally. GlyphTween never resolves resources or downloads fonts, images or referenced files.

## Import a clipped landscape

![A sunset through a circular window](../examples/horizon.svg)

```sh
glyphtween import examples/horizon.svg -o horizon.json --json
glyphtween export horizon.xml --project horizon.json --format vector
glyphtween import horizon.xml -o roundtrip.json --json
glyphtween validate roundtrip.json --frames 3 --strict --json
```

The [source](../examples/horizon.svg) clips four layers with one circle. Static imports create a one-second version 2 project with matching first and last keyframes. The clipped group owns a `clip_svg` and its children refer to it through `parent`. To animate the sun, add `"pose":{"translate":[0,10]}` to the last keyframe on track `sun` in `horizon.json`. Then run the following commands.

```sh
glyphtween preview horizon.json --frames 9 --columns 3 -o sunset.png
glyphtween export sunset.svg --project horizon.json
glyphtween export sunset.xml --project horizon.json --format avd
```

Use `import` when clips or group opacity affect the picture. The flat `normalize`, `points` and `edit` commands work on individual outlines. You can apply them to the SVG of an individual drawing keyframe. Keep the corresponding geometry compatible across keys.

### SVG coverage

- Basic shapes, paths, local instances and transforms follow [normalization](../README.md#prepare-ordinary-svg-icons). Each shape becomes a track. Named groups, group opacity and clipping can create additional parent tracks. Input IDs are reused when unique, with generated names for anonymous or repeated instances. Group transforms are applied to geometry.
- Supply local `clip-path="url(#id)"` references as attributes, inline style or [embedded CSS](styles.md). The default `userSpaceOnUse` uses the target’s coordinates. `objectBoundingBox` scales numeric coordinates to its local geometric bounds, excluding stroke width. Use fractions such as `0.5` for half the width. The target must have positive width and height.
- Clip shapes support `clip-rule="evenodd"` and `nonzero`. Multiple children form a union in SVG. Clipping a child inside a clipped group gives an intersection. Clipping inside the clip definition itself, external URLs, filters, scripts, raster images and embedded animations are unsupported.
- Each project has up to 128 tracks. Reduce nesting, combine simple paths or remove unnecessary named groups if the input exceeds the limit.

## Import an Android resource

```sh
glyphtween import examples/needle.xml -o compass.json --json
glyphtween export compass.svg --project compass.json
glyphtween export compass.xml --project compass.json --format vector
```

The [compass drawable](../examples/needle.xml) uses a rotated group. Group pivots, scaling, rotation and translation become editable poses. Each named Android element gets a track ID. A `clip-path` masks the siblings that follow it within the group. The viewport determines project coordinates. The original XML's physical dimensions and namespace prefix are not retained.

- Use a `<vector>` root with positive `android:viewportWidth` and `android:viewportHeight`. Use literal path data, numeric attributes and hexadecimal Android colors. Eight-digit Android colors put alpha first.
- Supported paint includes fill and stroke alpha, width, caps, joins, miter limits and fill rules. Single-contour stroke trims can cross the seam. Wrapped intervals become an equivalent span and offset. A trim on a visible fill changes the geometry in Android and is rejected on import.
- Remove resource references, theme values, tint and automatic mirroring before importing. Loading an `<animated-vector>` or animator resource is unsupported. Create animation with [timeline keys](timeline.md).

## Android output

Export a static `vector` at a chosen `--at` fraction, or use `avd` for a project with actual motion. The animated resource includes the vector and its animators in one XML file. Place it in `res/drawable`. GlyphTween targets AAPT2 and the SDK check links with minimum API 24.

- Static clips and animated clip geometry use one nonzero-winding path per clip. Nested scopes are supported. SVG clip unions and even-odd clips are rejected because a sequence of Android clips can change which pixels remain visible.
- Trims use Android's native start, end and offset properties. A filled shape with a trimmed stroke exports as two paint operations so the fill stays intact.
- Whole-drawing opacity becomes vector alpha. One paint can absorb group opacity when the individual alpha channels allow it. Precompose complex overlapping fades or use SVG when the exporter reports `UNSUPPORTED_ANDROID`.
- Animated vectors use Android resources for `accelerate`, `decelerate`, `accelerate-decelerate`, `bounce`, `fast-out-slow-in`, `fast-out-linear-in` and `linear-out-slow-in` across geometry, poses, independent channels and project opacity. Reversal exchanges acceleration and deceleration and keeps the symmetric cosine. Reversed Material curves use cubic timing. Reversed bounce still requires smoothing and fails strict fidelity.
- Other cubic timing retains a path interpolator for each nonlinear interval. Boundaries use whole milliseconds. The exporter keeps total duration and key order, moving an interior boundary by at most 1 ms. If keys are too dense, increase the duration or reduce the number of keys. Multi-interval looping and nonuniform scaling of strokes have no general conversion here.
- The exporter generates target names for Android animations. A round trip preserves supported rendering properties and can change names, grouping or numeric formatting. Check the result on a device for platform-specific rendering.

## Agent requests

Pass the XML text as `source`. A filename is never opened by the JSON API. Use `"fields":["warnings"]` to test an asset without returning the full project.

```json
{
  "command":"import",
  "source":"<svg viewBox='0 0 24 24'><defs><clipPath id='left'><rect width='12' height='24'/></clipPath></defs><circle id='disk' clip-path='url(#left)' cx='12' cy='12' r='8'/></svg>",
  "fields":["project","warnings"]
}
```

For file-based work use `--json` to receive the track count and warnings. Review `warnings` even when `ok` is true. Failed imports leave the destination untouched.
