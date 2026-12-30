# Local SVG styles

Use `normalize` to turn a styled icon into paths with explicit presentation attributes. Use `import` to keep group opacity, clipping and named layers in an editable timeline. Both commands read inline declarations and embedded stylesheets. The strict `check` and plain `animate` commands still expect prepared path SVGs.

Save this example as `tiles.svg`.

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
  <style>
    .tile { fill: currentColor; stroke: #162039; stroke-width: 1.5px }
    .pair > .left { color: teal }
    #right { color: orange }
  </style>
  <defs>
    <rect class="tile" id="square" width="8" height="8" rx="2"/>
  </defs>
  <g class="pair">
    <use class="left" href="#square" x="2" y="8"/>
    <use id="right" href="#square" x="14" y="8"/>
  </g>
</svg>
```

```sh
glyphtween normalize tiles.svg -o flat.svg
glyphtween check flat.svg flat.svg --json
glyphtween import tiles.svg -o tiles.json
```

The two squares share a stroke and inherit different colors. Editing the stylesheet in the original file requires running the conversion again. Output paths contain no CSS, classes or resource links.

## What matches

- Use `<style>` anywhere inside the SVG, including in `<defs>`. CSS can be text or CDATA. Optional `type="text/css"` and `media="all"` are accepted. CSS comments can separate declarations and rules.
- Use element names, `*`, `.class`, `#id`, compounds such as `path.mark.active`, descendant selectors such as `.badge path`, direct children such as `g > rect`, and comma-separated lists. Use ordinary identifiers without escapes. Element names, IDs and classes are case sensitive. Class names on the element are separated by whitespace.
- Selectors match the original XML tree. A cloned element keeps its own matched declarations and inherits paint through the referencing `<use>`. Target the instance to change inherited paint. A declaration directly on the referenced shape overrides inherited paint.

## Which value wins

For each property, `!important` declarations take priority. Within the same importance level, inline `style` wins, followed by rules ranked by ID count, class count and then element count. A tie goes to the last declaration in document order. Even `*` takes precedence over a presentation attribute. Inheritance supplies missing values after the cascade, so a child's own declaration overrides even an important value on its parent.

Supported paint properties are `color`, `fill`, `fill-opacity`, `fill-rule`, `stroke`, `stroke-width`, `stroke-opacity`, `stroke-linecap`, `stroke-linejoin` and `stroke-miterlimit`. These support `inherit`, `initial` and `unset`. Use solid named, hex or RGB colors. Fill and stroke can also use `none` or `currentColor`. Without an explicit color, `currentColor` stays symbolic. Use unitless or pixel widths and numeric opacity from 0 to 1.

Path `opacity` applies to one shape. For opacity on a whole group or instance and for `clip-rule` or `clip-path: url(#id)`, use [SVG import](xml.md#svg-coverage). Group opacity and clip paths apply once to the subtree. Explicit `inherit` for these two non-inherited properties is unsupported.

## Errors and limits

GlyphTween checks declarations even in unused or overridden rules. Replace dynamic pseudo-classes, attribute and sibling selectors, CSS variables, at-rules such as `@import`, animations, external URLs and unsupported properties before conversion. No stylesheet is fetched and no script runs.

| Diagnostic | Action |
|---|---|
| `INVALID_STYLE` | Check braces, comments, selector lists, property values and `!important` syntax. |
| `UNSUPPORTED_SELECTOR` | Simplify the selector to one of the forms above. |
| `UNSUPPORTED_STYLE` | Remove conditional or external CSS and use local text rules. |
| `UNSUPPORTED_ATTRIBUTE` or `UNSUPPORTED_REFERENCE` | Check the property, its value and any local clip reference. |
| `STYLE_LIMIT` | Reduce the stylesheet or narrow the set of elements and declarations it matches. |

Combined inline and embedded CSS is limited to 256 KiB, 1,024 selectors and 8,192 declarations per SVG. Each selector can use up to 1,024 bytes, each property name 64 bytes and each value 512 bytes. Matching also has a budget of four million units across selector steps, attribute lookups and matched declarations, with at most 64 MiB of repeated ID and class scans.
