# Canvas text spacing controls

The Canvas2D context now exposes `letterSpacing` and `wordSpacing` as stateful text
layout properties, used consistently by metrics and every text paint path.

## Contract

- Both properties live in Rust `DrawState`, so save/restore and `reset()` restore their
  values together with font and paint state. DOM getters serialize finite pixel values as
  `<number>px`.
- Setters accept `normal`, empty string, finite unitless values or finite `px` values.
  Invalid lengths are ignored without replacing the previous value. Negative finite
  lengths are accepted for tightening. `em` and `%` resolve against the current Canvas
  font pixel size at assignment time; `rem` resolves against the runtime's 16 px root.
- Glyph positioning adds `wordSpacing` after U+0020 SPACE and then `letterSpacing` after
  each character. The adjusted pen positions feed `measureText`, solid coverage-bitmap
  fill, gradient/stroke vector outline fill and `strokeText`; there is no separate metric
  versus paint rule.

## Verification

`canvas_text_spacing_updates_metrics_rendered_width_and_save_restore` measures `A B` with
default spacing, 4 px letter spacing and then 12 px word spacing. It requires at least
10 px growth at each step, confirms an invalid replacement string leaves `4px` intact,
and verifies restore returns both properties to `0px`. At a 40 px font it then assigns
`0.25em` and `50%`, requires getters to serialize `10px` / `20px`, and checks at least
20 px / 15 px additional metric growth before restoring.

The test then renders `AB` without spacing and a second frame with 8 px letter spacing.
The bright-pixel horizontal extent of the second frame must exceed the first by at
least 6 px. The complete deterministic WebRuntime headless suite passes **43/43**.

This is visual/layout API coverage without a release-performance or token claim.
