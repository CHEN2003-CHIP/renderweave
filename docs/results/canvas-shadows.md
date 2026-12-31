# Canvas2D shadows

Canvas shadow properties were previously JavaScript-only state. They now live in the
Rust `DrawState`, participate in save/restore and reset, and alter rendered pixels.

## Rendering contract

- `shadowColor`, `shadowBlur`, `shadowOffsetX` and `shadowOffsetY` cross the host
  boundary. Invalid colors, negative/non-finite blur, and non-finite offsets are ignored.
- A shadow-enabled draw renders its source coverage into a transparent isolation target.
  The original clip is applied once when shadow and source are composited, and the
  original composite operation is restored for that final pair.
- Source alpha derives the shadow mask. Shadow RGB is premultiplied with the selected
  shadow color and alpha, offset in canvas pixels, then composited before the source.
- Blur standard deviation is `shadowBlur / 2`. Blur values through 32 px use a separable
  Gaussian kernel. Larger blurs use three separable box passes to keep work bounded.
- The shared host path covers `fillRect`, `strokeRect`, current-path fill/stroke,
  encoded Path2D fill/stroke, solid/gradient fill text, vector stroked text and
  `drawImage`. `clearRect` and `putImageData` retain their specified non-shadow behavior.

Offsets are currently rounded to whole canvas pixels. Large-blur box convolution is an
approximation of a Gaussian rather than byte-identical browser output. These are recorded
quality boundaries, not hidden API fallbacks.

## Verification

The deterministic headless suite passes **53/53**. The new tests assert offset shadow
pixels, Gaussian halo coverage, source-over-source ordering, save/restore, ignored invalid
blur values, and shadows from filled paths, stroked rectangles, system-font text and
OffscreenCanvas image sources.

## Real Chrome visual oracle

`fixtures/web/canvas-shadow-blur.js` combines an offset blurred rectangle, a partially
transparent stroke shadow, an arc with a hard offset shadow, and a blurred triangular
path. Rust and installed Chrome 159 headless with GPU disabled rendered the same fixture
at 96x96 and explicit time 0.1 seconds. Pillow compared all 27,648 RGB channels.

| Metric | Result |
|---|---:|
| PSNR | **51.012 dB** |
| Mean squared error | **0.515046** |
| Mean absolute channel difference | **0.160590** |
| Maximum channel difference | 17 |
| Channels above four levels | 114 |
| Channels above sixteen levels | 1 |

The single >16 channel and most larger differences occur on independently rasterized
stroke/path edges and blur tails. The result supports strong visual agreement on this
fixture; it is not a timing, arbitrary-site, filters or byte-identity claim.

Raw comparison values are in
[chrome-canvas-shadow-oracle.json](chrome-canvas-shadow-oracle.json). This stage adds no
new performance or model-token claim.
