# Canvas2D repeating patterns

`createPattern` now creates reusable repeating paint from another Canvas backing store or
a decoded Image. The previous explicit failure is replaced by a snapshot based TinySkia
pattern shader integrated with the existing Canvas paint pipeline.

## Contract

- JavaScript accepts the four standard repetition names. `repeat` is implemented for
  Canvas and loaded Image sources; `repeat-x`, `repeat-y` and `no-repeat` raise explicit
  `NotSupportedError`s until independent-axis spread modes exist. Unknown names raise
  `SyntaxError`.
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
- Pattern paint is available to rectangles, paths, strokes and text through the same
  `Paint` abstraction. Image and Canvas sources use the same premultiplied Pixmap
  constructor; no separate rendering path exists.

## Verification

`canvas_2d_repeating_pattern_snapshots_canvas_pixels_and_preserves_identity` paints a
4x4 Canvas with red, green, blue and yellow quadrants, disables smoothing and tiles it at
the origin. Direct rendered-frame pixels verify all four colors, the second horizontal
tile at x=5, repeated pattern identity through save/restore, and error types for
unsupported/invalid repetition strings. The source Canvas is then overwritten magenta;
a second pattern-filled region still matches the original red pixel, proving the owned
snapshot. Additional frames set `{e:2}` and verify shifted quadrant positions, then set
`{a:2,d:2}` and verify 2x tile scaling on both axes. Non-finite matrix input raises
`TypeError`. The complete deterministic WebRuntime headless suite passes **36/36**.

`fixtures/web/canvas-pattern-loop.js` uses a cyan/orange checker pattern as the paint for
a 52 px `RW` headline, shifts the pattern horizontally on each timestamp, and animates a
white accent. A debug-profile run at 160x80, two frames and 10 fps emitted two distinct
frames with final hash `e73aaa195163de23`. The
final rendered frame contained 241 colors, 170 orange-pattern pixels and 204
cyan-pattern pixels, including the exact source colors. Raw functional output is in
[canvas-pattern-loop.json](canvas-pattern-loop.json). Debug timings are not release
performance claims.

Independent-axis and transparent-outside `no-repeat` spread remain explicit gaps. This
change does not add a performance or token claim.
