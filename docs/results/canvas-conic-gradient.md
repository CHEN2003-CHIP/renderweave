# Canvas conic gradients

`CanvasRenderingContext2D.createConicGradient(startAngle, x, y)` now creates the third
ordinary Canvas gradient kind alongside linear and radial gradients. Conic colors rotate
clockwise from `startAngle` in the current user coordinate system.

## Rendering contract

- The draw is first isolated into a source coverage mask. For every covered device pixel,
  the inverse current transform recovers its user-space position and conic angle.
- Sorted color stops interpolate across `[0, 1)`, including repeated offsets, partial
  alpha and wrapped sectors. Stop alpha and source coverage premultiply into RGBA8.
- The resolved pixels become the source for the existing Canvas filter, shadow, clip and
  composite-operation pipeline. This works for fills, strokes, path fills and text rather
  than only rectangles.
- Non-finite arguments are rejected with `TypeError`. Gradient objects retain identity
  through `save/restore` and update when color stops are added.

## Verification

`canvas_conic_gradient_rotates_colors_around_its_center` renders a five-stop wheel and
asserts orange on the right, green below, blue left and yellow above, plus rejection of
NaN arguments. The 96x96 Chrome fixture additionally applies conic gradients to a
translated/rotated rectangle.

Pillow compared all 27,648 RGB channels against Chrome 159 headless:

| Metric | Result |
|---|---:|
| PSNR | **50.835 dB** |
| Mean squared error | **0.536458** |
| Mean absolute channel difference | **0.098307** |
| Maximum channel difference | 27 |
| Channels above four levels | 106 |
| Channels above sixteen levels | 14 |

The additional fixture raises the reproducible five-case suite to **52.062 dB** across
138,240 RGB channels; see [canvas-oracle-suite.md](canvas-oracle-suite.md). This is fixed
fixture evidence, not arbitrary-site compatibility or a timing/token claim.
