# Score and repair animation quality

Use `score` to locate visible defects in a native project or supported SVG. It returns JSON and exits 0 after a successful analysis, even if `valid` is false. Use `validate --strict` to fail a build on geometry findings.

```sh
glyphtween score docs/twist.json
glyphtween score docs/twist.json --retries 4 --summary -o fixed.json
glyphtween score fixed.json --frames 25 --size 256
```

[This square](twist.json) disappears at the midpoint. With 13 evenly spaced samples including the endpoints, frame 7 has `at: 0.5`. Alignment changes which corners correspond and restores the missing frame. The first retry scores 100, up from 92.

For version 2 projects, add [`--key-aware`](key-quality.md) to check short intervals, independent property keys and easing reversals between regular samples.

## Compact calls

Use the same object with `run`, [batch, Rust or MCP](agents.md). Embed the project or SVG content directly. For example, an agent can start with just a score and the number of findings.

```json
{
  "command": "score",
  "svg": "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><path d='M4 4L20 20L20 4L4 20Z'/></svg>",
  "frames": 3,
  "fields": ["score", "total_findings"]
}
```

For native projects set `project` to the JSON object in place of `svg`. Request `findings` to locate a problem. To try repairs, set `retries` to 1–4 and request `["score","original_score","repaired","attempts","project"]`. The output includes `project` only when explicitly selected. If nothing improves, this field holds the input. File mode writes `-o` only when `repaired` is true. Existing destinations require `--force`. Check the result before using an old file.

## Interpreting a report

- `frames` accepts 2–120 samples, default 13. `size` accepts 16–1024 pixels per side, default 128. Use odd counts to sample the midpoint. Check more samples for rapid changes.
- Each finding has a one-based `frame`, normalized time `at`, `code`, `count` and repair `hint`. When available, `path` is the one-based visible path in paint order in that rendered frame. This ordinal can change across frames. Inspect the matching frame before editing a source path.
- `SELF_INTERSECTION` groups crossings by path. `CLIPPED` flags paths extending beyond the viewport. `UNEXPECTED_EMPTY` flags a transparent frame. Set `allow_empty_ends` or `--allow-empty-ends` for intentional fades at the endpoints.
- The report lists the first 32 findings. `total_findings` includes every finding. `valid` means the sampled geometry has zero findings. Use `--summary` to omit the detailed list and attempt history.

The score starts at 100. Subtract the following two penalties and clamp the result to zero.

```text
ceil((100 × unexpected_empty_frames + 50 × clipped_frames + 30 × self_intersections) / frames)
ceil(40 × reference_error)
```

Each clipped frame counts once. The second penalty applies only when comparing a reference. A score measures these sampled defects. It cannot certify artistic intent or catch every issue between samples. Compare candidates with identical sampling settings.

## Compare a target PNG

```sh
glyphtween score docs/layers.json --reference target.png --at 0.25
```

Supply one square PNG up to 8 MiB using `--reference` or standard base64 in `reference_png`. The PNG determines the render size unless you supply a matching `size`. `at` is a fraction from 0 to 1, default 0.5. GlyphTween evaluates that exact time even between samples. This comparison leaves the geometry sample count and `valid` unchanged.

`reference_error` ranges from 0 for an exact match to 1 for maximum difference. For each pixel take the largest absolute difference in premultiplied RGBA channels. Divide the sum by the sum of the larger alpha at each pixel. Shared transparent padding contributes nothing. Two blank frames match. Check `reference_error` separately if you require exact pixels.

## How repairs are selected

Retries require a native version 2 timeline. Migrate version 1 first. Each candidate starts with the original project. GlyphTween tries automatic contour alignment, a forward anchor shift, a backward shift and path reversal, in that order. It skips masks, trimmed tracks, static paths and paths too expensive to match. It can stop early on a perfect match. Times, poses and track hierarchy stay fixed.

A candidate must improve at least one raw measure without increasing any of the other three or lowering the score. GlyphTween also renders each changed key in isolation with its paint overrides at 128–256 pixels. A normalized pixel difference above 0.005 rejects the candidate. A rounded score can stay the same even when the underlying measurements improve.

`attempts` lists evaluated candidates and their scores. `improved` means a candidate became the best so far, `no_gain` means the measurements failed the comparison, and `rejected` means a better measurement failed an artwork or project size check. `selected` is the winning attempt number, or 0 for the original. Inspect the final findings even when `repaired` is true.

Retries allow up to 256 total keys and require `(frames + 1) × size² × (retries + 1) ≤ 134217728`. Reduce the size or number of samples if you encounter `RETRY_LIMIT`. For difficult paths, use [manual alignment](alignment.md) or add an intermediate key with [timeline edits](timeline.md).
