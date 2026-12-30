# Check short transitions and holds

Project-wide opacity keys also contribute samples. A finding from that clock uses `"property":"project.opacity"` with no track ID or track index.

Use `--key-aware` with `validate` or [`score`](score.md) on a native version 2 project. In [JSON, Rust and MCP](agents.md), set `"key_aware": true`. SVG and version 1 inputs support the usual evenly spaced checks. Migrate version 1 before requesting key-aware checks.

```sh
glyphtween validate docs/twist.json --frames 2 --json
glyphtween validate docs/twist.json --frames 2 --key-aware --json
glyphtween score docs/twist.json --frames 2 --key-aware --retries 4 --summary
```

Both endpoints look correct. The second command also samples the midpoint and catches the disappearing square at 300 ms. Use `validate --strict` to exit with code 3 on findings. In JSON requests, check `valid` even if `ok` is true.

## Reading the result

- `frames` counts all checked instants. `sampling.base_frames` counts the evenly spaced samples. `sampling.added_frames` counts extra instants after deduplication.
- `total_findings` counts all findings. `findings` contains the first 32 with codes, hints, one-based frame numbers, normalized `at` and `at_ms` from the start of active playback. The initial project delay is excluded. Select `"fields":["sampling","total_findings","findings"]` for compact diagnostics.
- Optional `context` identifies one reason the instant was sampled. It can help locate the key to inspect. Overlapping tracks can also cause a finding. When events coincide, an authored key takes priority. A regular sample with no timing event has no context.

The disappearing square produces this timing context.

```json
{"track":"box","track_index":1,"property":"keyframes","key":1,"kind":"midpoint"}
```

`track_index` and `key` are one-based in source order, including for reversed tracks. IDs longer than 256 bytes are omitted. `property` is `keyframes` for geometry and pose, or a channel name. The sample kind is `key`, `midpoint`, `extremum`, `before` or `after`.

## Coverage and limits

The sampler retains every regular sample and adds visible tracks' geometry and channel keys, each interval's midpoint and easing direction changes. It also checks midpoints between consecutive events across tracks. Track start, duration and reversal apply independently. Hidden subtrees contribute no events.

The grid permits at most 512 instants and 134,217,728 raster pixels in total. If the required samples exceed either limit, `ANALYSIS_LIMIT` suggests reducing the image size, regular sample count or number of distinct key times. Remaining capacity goes to samples one eighth of each adjacent interval before and after interior events, shortest intervals first. Check `sampling.skipped_neighbors` for omitted optional samples. `allow_empty_ends` only excuses empty frames at 0 and 1.

The score averages penalties over this combined grid. Compare runs with matching grids. Repairs reuse the original grid and count all samples toward the retry budget. Sampling cannot rule out every possible defect between checks.
