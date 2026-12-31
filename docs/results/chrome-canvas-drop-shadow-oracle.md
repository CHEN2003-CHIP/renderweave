# Canvas drop-shadow output versus real Chrome

The Rust WebRuntime and Chrome 159 headless rendered
`fixtures/web/canvas-filter-drop-shadow.js` at explicit time 0.1 seconds. Both used
the same default canvas backing store and 96x96 CSS viewport. Chrome ran with
`--headless=new --no-sandbox --disable-gpu --hide-scrollbars
--force-device-scale-factor=1 --window-size=96,96`. Pillow compared Rust's final PPM
frame with the Chrome screenshot.

The fixture includes a 4 px blurred translucent shadow, a fractional negative offset
combined with grayscale, and a hard color-first drop-shadow on a quadrilateral. Results:

| Metric | Result |
|---|---:|
| Dimensions | 96x96 RGB |
| Channels compared | 27,648 |
| Mean squared error | **5.042390** |
| PSNR | **41.104 dB** |
| Mean absolute channel difference | **0.276620** |
| Maximum channel difference | 52 |
| Channels above four levels | 429 |
| Channels above sixteen levels | 148 |

Overall placement and colors agree visually, while high-contrast antialiased and blurred
tails retain larger differences between the independent coverage and blur
implementations. This is weaker than the 54.339 dB color-only filter oracle and is kept
as its own fixture. It does not establish Chrome-equivalent drop-shadow tails, arbitrary
sites, timing or token savings. Raw values are in
[chrome-canvas-drop-shadow-oracle.json](chrome-canvas-drop-shadow-oracle.json).
