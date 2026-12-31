# Canvas2D vector-outline `strokeText`

> Historical stage: the Fontdue positioning described below was later replaced by
> Rustybuzz shaping and one shared TinySkia outline path. See
> [canvas-text-shaping.md](canvas-text-shaping.md) for the current backend and scores.

Canvas2D now implements `strokeText` with real glyph outlines. The previous explicit
failure is removed for local system fonts and no bitmap-only approximation is used.

## Contract

- The system-font resolver now caches both the existing Fontdue face and the original
  font bytes with the selected fontdb face index. `ttf-parser` is a direct Web Runtime
  dependency at the already pinned 0.25.1 version, so it does not introduce another font
  parser build.
- Fontdue remains responsible for the established advance, kerning, ascent/descent,
  alignment and baseline positioning. For each character, `ttf-parser` supplies the
  glyph id and vector contours. `OutlineBuilder` scales em units by `px / units_per_em`,
  translates by the same pen position and flips font-up Y into canvas-down Y.
- The combined glyph path goes through TinySkia `stroke_path` with the current
  `strokeStyle`, line width, cap, join, miter, dash/offset, transform and clip. Solid and
  gradient stroke paints therefore share the ordinary path-stroking implementation.
- The bridge validates finite coordinates and returns the same explicit error categories
  as `fillText`: unavailable/mismatched local font or invalid coordinates. Empty strings
  succeed without changing pixels.

## Verification

The new `canvas_2d_stroke_text_uses_vector_outlines_width_join_and_paint` test draws
`Hi` with a 48 px bold local face, a 4 px round-join red stroke and a non-zero pen
position. Direct frame checks require more than 180 red stroke pixels and meaningful
horizontal and vertical bounds, while invalid `NaN` coordinates raise `IndexSizeError`.
A second frame clears the canvas and strokes the same text with a 6 px red-to-blue linear
gradient, requiring substantial red-dominant and blue-dominant coverage. The complete
deterministic WebRuntime headless suite passes **35/35**.

`fixtures/web/canvas-stroke-text.js` draws animated gradient-outline `RW` title text.
The debug-profile benchmark executable at 160x80, two frames and 10 fps emitted two
distinct frames with final FNV-1a hash `28e7f36e5f1cba11`. Its final rendered frame had
458 distinct colors, including 622 warm-dominant and 126 cool-dominant stroke pixels.
Raw functional output is in [canvas-stroke-text.json](canvas-stroke-text.json). These are
correctness observations in the debug profile, not release-performance claims. Current
text remains the existing single-line local-font path with Fontdue modest kerning; full
HarfBuzz shaping and font loading via `@font-face` remain separate gaps. Gradient fill
text is covered by `canvas-gradient-fill-text.md`.
