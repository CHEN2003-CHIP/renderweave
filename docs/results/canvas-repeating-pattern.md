# Canvas2D repeating patterns

`createPattern` now creates reusable repeating paint from another Canvas backing store or
a decoded Image. The previous explicit failure is replaced by a snapshot based TinySkia
pattern shader integrated with the existing Canvas paint pipeline.

## Contract

- JavaScript accepts all four standard repetition names for Canvas and loaded Image
  sources. `repeat` uses TinySkia's direct two-axis Repeat shader. `repeat-x`, `repeat-y`
  and `no-repeat` use transparent synthetic periods prepared from the visible pattern
  coordinate bounds. Unknown names raise `SyntaxError`.
- Pattern creation snapshots source pixels into an owned premultiplied `Pixmap`. Later
  mutations to the source Canvas/Image do not change an existing pattern, matching the
  Canvas snapshot contract and avoiding dangling borrowed pixels.
- `PaintStyle::Pattern(id)` participates in fill/stroke identity and save/restore. The
  paint factory borrows the owned pattern only for the duration of a draw and builds
  TinySkia `Pattern::new` with `SpreadMode::Repeat`, the current `imageSmoothingEnabled`
  filter choice and current `globalAlpha`. Ordinary blend mode, transforms and clipping
  remain on TinySkia's path engine.
- `CanvasPattern.setTransform` accepts a finite `DOMMatrix2DInit`-shaped object. Omitted
  matrix members use the 2D identity defaults; the resulting `a,b,c,d,e,f` affine matrix
  is stored beside the pattern and passed to TinySkia's pattern shader. Plain objects and
  any JS object exposing numeric matrix members work without requiring a native
  `DOMMatrix` class.
- Before a paint, the Canvas inverse-transforms its device rectangle through the current
  Canvas and pattern matrices. The pattern-space bounding box determines a cached
  synthetic tile large enough to place at most one copy of the source in the visible
  domain: repeat-x keeps the source height as its period, repeat-y keeps source width,
  and no-repeat leaves transparent space on every other side. Tiles are rebuilt when
  either transform, Canvas dimensions or pattern matrix changes. Safety caps are 65,536
  pixels per dimension and 64 Mi-pixels; larger mapped periods paint transparent rather
  than allocating an unbounded buffer.
- Pattern paint is available to rectangles, paths, strokes and text through the same
  `Paint` abstraction. Image and Canvas sources use the same premultiplied Pixmap
  constructor; no separate rendering path exists.

## Verification

`canvas_2d_repeating_pattern_snapshots_canvas_pixels_and_preserves_identity` paints a
4x4 Canvas with red, green, blue and yellow quadrants, disables smoothing and tiles it at
the origin. Direct rendered-frame pixels verify all four colors, the second horizontal
tile at x=5, repeated pattern identity through save/restore, and invalid repetition
error handling. The source Canvas is then overwritten magenta;
a second pattern-filled region still matches the original red pixel, proving the owned
snapshot. Additional frames set `{e:2}` and verify shifted quadrant positions, then set
`{a:2,d:2}` and verify 2x tile scaling on both axes. Non-finite matrix input raises
`TypeError`.

`canvas_2d_pattern_spread_modes_repeat_on_independent_axes_or_clip_to_origin` verifies
all three synthetic modes on a four-color 2x2 source: repeat-x tiles red/green/blue/
yellow horizontally and is black from row two downward; repeat-y tiles vertically and
is black from column two rightward; no-repeat becomes red/green/blue/yellow only at
x=4 after `setTransform({e:4})`, with black at x=6, x=4/y=2 and the unshifted origin.
The complete deterministic WebRuntime headless suite passes **38/38**.

`fixtures/web/canvas-pattern-loop.js` uses a cyan/orange checker pattern as the paint for
a 52 px `RW` headline, shifts the pattern horizontally on each timestamp, and animates a
white accent. A debug-profile run at 160x80, two frames and 10 fps emitted two distinct
frames with final hash `e73aaa195163de23`. The
final rendered frame contained 241 colors, 170 orange-pattern pixels and 204
cyan-pattern pixels, including the exact source colors. Raw functional output is in
[canvas-pattern-loop.json](canvas-pattern-loop.json). Debug timings are not release
performance claims.

`fixtures/web/canvas-pattern-spread.js` combines a horizontal cyan/orange stripe pattern
with a translated, non-repeating source block. At 160x80/two frames it produced two
distinct frames, final hash `951ee30514a8fc4a`, 30 final colors, 76 orange pixels and 84
cyan pixels. Raw data is in [canvas-pattern-spread.json](canvas-pattern-spread.json).
These debug outputs establish coverage and do not add a performance or token claim.
