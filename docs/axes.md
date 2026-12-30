# Animate each axis independently

To move the [badge](motion.json) right as it rises and falls, add this `channels` object to its track.

```json
{
  "channels": {
    "translate_x": [
      {"at": 0, "value": -2, "easing": "accelerate"},
      {"at": 1, "value": 2}
    ],
    "translate_y": [
      {"at": 0, "value": 1},
      {"at": 0.25, "value": -2},
      {"at": 1, "value": 1}
    ]
  }
}
```

The badge reaches its highest point a quarter of the way through the track. At halfway its translation is `[-1, -1]`. The shape keeps its original easing.

Use one number per key for `translate_x`, `translate_y`, `scale_x`, `scale_y`, `pivot_x` or `pivot_y`. Translation and pivot use viewBox units. Scale uses a multiplier. Each channel overrides only its axis. If you animate just `scale_x`, the y scale still follows the second value in each keyframe's `pose.scale`.

Use either a paired channel such as `translate` or its individual axes on a track. When switching, remove the paired channel with [`clear_channel`](timeline.md#edit-a-project) and add the axes with `set_channel`. Keep using pairs inside `pose`.

SVG uses nested transforms when the axes have different timing. Android exports use native group properties. For stroked artwork, keep both scale axes identical in value, timing and easing or convert the strokes to filled outlines.
