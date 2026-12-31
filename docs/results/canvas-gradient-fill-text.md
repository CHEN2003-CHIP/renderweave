# Canvas2D gradient-filled text

> Historical stage: solid and gradient text now share the TinySkia vector path described
> in [canvas-text-shaping.md](canvas-text-shaping.md). Fontdue is no longer used by the
> Canvas2D WebRuntime backend.

`fillText` now accepts Canvas gradients in addition to solid colors. Gradient fills use
the vector glyph outline path introduced for `strokeText`; solid fills retain the
existing cached Fontdue coverage-bitmap path.

## Contract

- Fontdue still owns glyph positioning, kerning, horizontal metrics, alignment and
  baseline selection for both paths. The resolved system face supplies the same cached
  raw bytes for `ttf-parser` outline extraction.
- `build_glyph_outline` is now shared by gradient fill and stroke text. It maps quadratic
  and cubic contours through `px / units_per_em`, the Fontdue pen position and the font-Y
  to canvas-Y flip.
- Gradient fill calls TinySkia `fill_path` with `FillRule::Winding`, the ordinary
  `inner.paint(fill_style)` shader, current transform and clip. Linear/radial gradient
  stops, global alpha, composite mode, transforms and clipping therefore behave as they
  do for other filled paths.
- A missing gradient shader remains transparent black through the existing `PaintStyle`
  contract. Text alignment, baseline, invalid-coordinate status and unavailable-font
  handling are unchanged.

## Verification

The existing rendered-text test now clears the canvas after its solid and alignment
frames, installs a red-to-blue linear gradient and fills `RW` at 48 px. It observes 55
columns containing red-dominant pixels and 18 columns containing blue-dominant pixels,
with both thresholds asserted. The complete deterministic WebRuntime headless suite
passes **35/35**.

`fixtures/web/canvas-gradient-text.js` fills an animated `Rust` headline with a
cyan-to-magenta-to-yellow three-stop gradient. A debug-profile run at 160x80, two frames
and 10 fps emitted two distinct frames with final hash `b8c133206549c6a8`. Its final
rendered frame contained 300 distinct colors, including 120 cyan-dominant, 296
magenta-dominant and yellow-region pixels. Raw functional output is in
[canvas-gradient-text.json](canvas-gradient-text.json). Debug timings are not treated as
release-performance evidence. Shaping remains the existing single-line local-font path;
full HarfBuzz shaping and `@font-face` loading remain separate gaps.
