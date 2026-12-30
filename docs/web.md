# Web sprites and SVG frame archives

Export both 30 and 60 fps variants to one ZIP, or choose a single rate with `--fps`.

```sh
glyphtween export sunrise-web.zip --project docs/layers.json --format web
glyphtween export sunrise-frames.zip --project docs/layers.json --format zip --fps 24
```

## Play the sprites

Extract the `web` archive and open `index.html`. The preview uses local files only. Each rate has a CSS class and a separate SVG grid. Keep the rate directories next to `sprites.css` when you copy them into a site.

```html
<link rel="stylesheet" href="sprites.css">
<div class="glyphtween-60" role="img" aria-label="Sunrise"></div>
```

Set the element's width to resize the sprite. Its aspect ratio comes from the source viewBox. The CSS holds each tile until the next sample. It shows the first tile during the initial delay, then plays one cycle and holds the last tile unless the project loops. A loop restarts immediately at the cycle boundary. With reduced motion enabled, the first tile stays visible.

## Read the frames

The `zip` format stores one static SVG per sample. For the 2,800 ms example at 24 fps, the 69 files run from `24fps/frame-0000.svg` to `24fps/frame-0068.svg`.

Both archive formats include a version 1 `manifest.json` with `format`, `duration_ms`, `delay_ms`, `loop` and an ordered `variants` array. Every variant reports `fps` and `frame_count`.

- A `zip` variant lists the relative file paths in `frames` in playback order.
- A `web` variant identifies the SVG path in `sheet`, the CSS `class`, and the grid's `columns` and `rows`. Read left to right, then top to bottom. Ignore empty cells after the final frame.

Sample `i` represents `min(i × 1000 / fps, duration_ms)` milliseconds of active playback. The frame count is `1 + ceil(duration_ms × fps / 1000)`. This includes the exact endpoint even if the last interval is shorter than one tick. Apply `delay_ms` once before playback. For example, 125 ms at 20 fps gives samples at 0, 50, 100 and 125 ms.

The same `--fps` option works for `sheet`, `svg-frames` and `png-frames`. Choose either `--fps` or `--frames` for these formats. Both archive formats use frame rates exclusively.

## JSON requests and limits

Use the [JSON API](agents.md) with an embedded project. Decode the successful reply's `zip_base64` field as standard base64 and save the bytes as a ZIP file.

```json
{
  "command": "export",
  "format": "web",
  "fps": 30,
  "project": {
    "version": 1,
    "duration_ms": 300,
    "from": "<svg viewBox='0 0 24 24'><path d='M4 4H8V20H4Z'/></svg>",
    "to": "<svg viewBox='0 0 24 24'><path d='M4 4H20V20H4Z'/></svg>"
  }
}
```

Rates must be integers from 1 to 120. Each rate allows up to 1,201 samples. Both default rates must fit. For projects longer than 20 seconds, specify a lower rate. A bundle allows up to 64 MiB total uncompressed file data and 32 MiB for the complete ZIP before base64 encoding. Reduce the frame rate, duration or artwork complexity if an export exceeds these limits.
