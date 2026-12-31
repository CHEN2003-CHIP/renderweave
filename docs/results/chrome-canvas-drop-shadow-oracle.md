# Canvas drop-shadow output versus real Chrome

The Rust WebRuntime and Chrome 159 headless rendered
`fixtures/web/canvas-filter-drop-shadow.js` at explicit time 0.1 seconds. Both used
the same default canvas backing store and 96x96 CSS viewport. Chrome ran with
`--headless=new --no-sandbox --disable-gpu --hide-scrollbars
--force-device-scale-factor=1 --window-size=96,96`. Pillow compared Rust's final PPM
frame with the Chrome screenshot.

The fixture includes a 4 px blurred translucent shadow, a fractional negative offset
combined with grayscale, and a hard color-first drop-shadow on a quadrilateral. The first
comparison measured 41.104 dB and exposed an incorrect blur mapping: CSS drop-shadow uses
its blur length as the Gaussian standard deviation, unlike Canvas `shadowBlur` where this
implementation uses half. Correcting that mapping produced:

| Metric | Result |
|---|---:|
| Dimensions | 96x96 RGB |
| Channels compared | 27,648 |
| Mean squared error | **0.314164** |
| PSNR | **53.159 dB** |
| Mean absolute channel difference | **0.082682** |
| Maximum channel difference | 14 |
| Channels above four levels | 104 |
| Channels above sixteen levels | 0 |

Overall placement, colors, subpixel offsets and blur tails agree closely on this fixture.
It remains separate from the 54.339 dB color-only filter oracle. It does not establish
Chrome-equivalent large-radius drop-shadow tails, arbitrary
sites, timing or token savings. Raw values are in
[chrome-canvas-drop-shadow-oracle.json](chrome-canvas-drop-shadow-oracle.json).
