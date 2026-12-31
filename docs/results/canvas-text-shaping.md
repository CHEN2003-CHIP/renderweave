# Rustybuzz shaping and unified Canvas text rasterization

Canvas text now uses one Rust-owned path from Unicode to pixels:

1. Rustybuzz 0.20.1 performs script/direction segmentation and GSUB/GPOS shaping.
2. Shaped glyph ids, advances and x/y offsets drive both layout and vector outlines.
3. `ttf-parser` supplies glyph contours and baseline metrics; TinySkia rasterizes solid,
   gradient and pattern fills as well as strokes.
4. Solid fills apply a 1/100 em round contour to reproduce the stem darkening observed
   in Chrome's grayscale platform text output. Gradient and pattern fills retain the
   raw outline.

The Fontdue rasterizer and its character-by-character layout path have been removed from
`renderweave-web`. Fontdue remains a dependency of the separate native scene renderer;
this change removes duplicate text layout and bitmap code from the WebRuntime only.

## Chrome comparison

The fixed `canvas-arabic-shaping.js` fixture draws connected 30px and 20px Arial Arabic
text. `scripts/canvas_oracle_suite.py` renders it through Rust and installed Chrome 159
headless at a 96x96 viewport. The canvas uses its default 300x150 backing store styled to
96x96, so the score includes browser and Rust CSS-compositor downsampling rather than
font rasterization alone.

| Metric | Result |
|---|---:|
| Channels compared | 27,648 |
| PSNR | **32.562 dB** |
| Mean squared error | **36.049** |
| Mean absolute channel difference | **0.524089** |
| Maximum channel difference | 220 |
| Channels above four levels | 386 |
| Channels above sixteen levels | 237 |

The first shaping implementation scored 22.947 dB. Diagnosis found that `top` and
`hanging` were positioned with the Windows clipping ascender instead of Chrome's em-box
position. Using `font-size + descender` raised the score to 31.789 dB. The scaled stem
darkening raised it to 32.562 dB. The final MSE is 89.1% below the first implementation.

This remains the weakest fixed-fixture visual boundary. A separate explicit 96x96
backing-store probe measured about 24.1 dB without CSS downsampling: both renders are
visually connected and aligned, but unhinted Rust coverage still differs from Chrome's
platform font masks at pixel level. That native probe is diagnostic rather than a
regression score; production conformance needs a larger font, size, script and transform
corpus and a platform text backend for closer grayscale equivalence.

Raw values are in
[canvas-oracle-suite.json](canvas-oracle-suite.json) and
[chrome-canvas-arabic-shaping-oracle.json](chrome-canvas-arabic-shaping-oracle.json).
This stage adds no timing or token claim.
