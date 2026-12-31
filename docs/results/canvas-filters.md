# Canvas2D CSS filters

`CanvasRenderingContext2D.filter` now belongs to Rust draw state rather than being
ignored. It survives save/restore/reset, rejects unsupported or malformed assignments,
and transforms source pixels before shadow generation and final clip/composite.

## Supported contract

The parser accepts ordered chains of:

- `blur(px)`
- `brightness()`, `contrast()`, `grayscale()`, `sepia()`, `saturate()`
- `hue-rotate(deg|rad|grad|turn)`
- `invert()`, `opacity()`
- `drop-shadow(offset-x offset-y [blur] [color])`, with color before or after lengths
- numeric or percent amounts, with CSS default values for omitted arguments

Color operations run on straight-alpha values and premultiply back into RGBA8. Blur runs
on premultiplied RGBA channels so transparent edges do not acquire dark color fringes.
As with shadows, blur values through 32 px use a separable Gaussian kernel; larger radii
use three box passes. Function order is preserved.

Drop-shadow is a chain operation: it blurs the current premultiplied source alpha,
bilinear-samples subpixel offsets, premultiplies the selected color, and outputs the
shadow composited behind the processed source. This differs from the Canvas `shadow*`
drawing attributes, which composite an offset shadow before a separate unfiltered source.
The CSS drop-shadow blur length is used directly as Gaussian standard deviation; Canvas
`shadowBlur` instead uses half that value.

The shared isolated-source path applies filters to the same drawing operations as shadows,
including rectangles, paths, strokes, text and drawImage. Filters are then shadowed and
composited through the current clip and composite mode. `url()`, SVG reference filters
and arbitrary nested CSS functions remain explicit unsupported syntax;
an invalid assignment leaves the previous valid filter unchanged.

## Verification

The deterministic headless suite passes **55/55**. Its filter test asserts grayscale,
sepia interpolation, brightness, opacity, invalid-value retention, ordered chaining,
Gaussian blur halo/center pixels, nested `rgba()` drop-shadow arguments, drop-shadow
source preservation and halo, invalid drop-shadow retention, save/restore and return to
`none`.

## Real Chrome visual oracle

`fixtures/web/canvas-filter.js` combines grayscale, sepia plus brightness, hue rotation
plus saturation, and blurred opacity at 96x96 and explicit time 0.1 seconds. Rust and
installed Chrome 159 headless with GPU disabled rendered the same canvas geometry. The
first comparison exposed a reversed partial-sepia interpolation; correcting it changed
the result to:

| Metric | Result |
|---|---:|
| Channels compared | 27,648 |
| PSNR | **54.339 dB** |
| Mean squared error | **0.239439** |
| Mean absolute channel difference | **0.083695** |
| Maximum channel difference | 18 |
| Channels above four levels | 83 |
| Channels above sixteen levels | 1 |

Raw values are in [chrome-canvas-filter-oracle.json](chrome-canvas-filter-oracle.json).
The oracle fixture does not include drop-shadow, so its numeric score applies only to
the listed color/opacity/blur functions. This supports visual maturity for that fixed
fixture without claiming arbitrary-site
filter compatibility or byte identity. No new performance or token claim is made.

Drop-shadow has a separate 96x96 Chrome oracle in
[chrome-canvas-drop-shadow-oracle.md](chrome-canvas-drop-shadow-oracle.md): after an
oracle-driven fix that uses the drop-shadow blur length directly as Gaussian standard
deviation, it measured 53.159 dB PSNR, mean absolute channel difference 0.082682, maximum
14 and no channels above sixteen. It remains separate from the color-only filter score.
