# Canvas2D `roundRect` path support

`CanvasRenderingContext2D.roundRect` now builds rounded-rectangle subpaths directly in
Rust and shares the ordinary fill/stroke, antialias, gradient, pattern, dash, transform
and clip pipeline.

## Contract

- JavaScript accepts one scalar radius or a non-empty sequence. Entries after the first
  four are ignored. One value applies to all corners; two expand to
  `[r0,r1,r0,r1]`; three expand to `[r0,r1,r2,r1]`; four map to top-left, top-right,
  bottom-right, bottom-left. Empty, negative or non-finite radii raise `RangeError`.
- Rust validates coordinates and radii, normalizes negative width/height while swapping
  the corresponding corner radii, and scales all radii down by the tightest overlap
  factor when adjacent corner radii exceed either rectangle dimension.
- Each nonzero corner appends a circular cubic-Bézier arc from tangent to tangent using
  the existing ellipse helper. Zero-radius corners stay sharp. All-zero radii reduce to a
  plain rectangle command.
- `roundRect` begins a new closed subpath as specified and can therefore be followed by
  `fill`, `stroke`, `clip`, transforms, gradients or patterns without a separate path
  implementation.

## Verification

`canvas_2d_round_rect_applies_scalar_and_corner_radius_rules` first asserts negative and
empty-radius `RangeError`s. It then fills:

- a 40x30 rectangle with radius 10: center and inner rounded-corner pixels are cyan while
  the extreme top-left pixel remains background;
- a 20x30 rectangle with `[0,12]` expansion: the zero-radius top-left and bottom-right
  remain orange while the rounded top-right and bottom-left corners are background.

The complete deterministic WebRuntime headless suite passes **41/41**.

`fixtures/web/canvas-round-rect.js` paints an animated gradient rounded card with
asymmetric `[24,8,24,8]` radii and a yellow outline. A debug-profile run at 160x80, two
frames and 10 fps emitted two distinct frames, final hash `ef9c8e3ace1169e8`, 569 distinct
colors, 60 warm-dominant, 1,752 violet-dominant and 198 yellow-dominant pixels. Raw data
is in [canvas-round-rect.json](canvas-round-rect.json). This is visual compatibility
evidence without a release-performance or token claim.
