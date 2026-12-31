# General two-circle Canvas radial gradients

`createRadialGradient(x0, y0, r0, x1, y1, r1)` previously supported only concentric
two-circle geometries through TinySkia's radial shader. Non-concentric non-zero inner
circles now render through an isolated coverage pass.

## Rendering contract

- Each covered device pixel is inverse-transformed into current user coordinates.
- The implementation solves the two-circle radial quadratic for gradient parameter
  `t`, then interpolates sorted color stops with padding before the first and after the
  last stop.
- Stop alpha and source coverage premultiply into RGBA8. Resolved pixels proceed through
  the existing Canvas filter, shadow, clip and composite-operation chain.
- Concentric gradients retain their direct TinySkia shader path. General off-center
  gradients use the same API and work for fills, strokes, paths and text.

## Verification

`canvas_off_center_radial_gradient_solves_two_circle_geometry` asserts the inner white,
middle orange and outer blue stops of a non-concentric gradient. The 96x96 Chrome fixture
also renders opposing offsets and a circular-clipped second gradient.

Against real Chrome 159 headless:

| Metric | Result |
|---|---:|
| Channels compared | 27,648 |
| PSNR | **55.627 dB** |
| Mean squared error | **0.177988** |
| Mean absolute channel difference | **0.082718** |
| Maximum channel difference | 25 |
| Channels above four levels | 29 |
| Channels above sixteen levels | 1 |

The fixture joins the reproducible six-case suite, which now covers 165,888 RGB channels
at an aggregate **52.488 dB PSNR**. See [canvas-oracle-suite.md](canvas-oracle-suite.md).
This is fixed-fixture visual evidence without a timing or token claim.
