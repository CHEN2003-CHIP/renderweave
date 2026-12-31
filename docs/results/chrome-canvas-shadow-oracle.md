# Canvas shadow output versus real Chrome

The Rust WebRuntime and installed Chrome 159 headless rendered
`fixtures/web/canvas-shadow-blur.js` at explicit time 0.1 seconds. Both pages used the
same default canvas backing store with a 96x96 CSS viewport. Chrome ran with
`--headless=new --no-sandbox --disable-gpu --hide-scrollbars
--force-device-scale-factor=1 --window-size=96,96`. Pillow converted Rust's final PPM
frame and Chrome's screenshot to RGB and compared every channel.

Rust's release run initialized in 54.108 ms and rendered two frames in 11.732 ms total;
those numbers include fixture setup and are not a paired performance claim.

The fixture contains offset, Gaussian blur, partial-alpha, stroke and path shadow cases.
Results are:

| Metric | Result |
|---|---:|
| Dimensions | 96x96 RGB |
| Channels compared | 27,648 |
| Mean squared error | **0.515046** |
| PSNR | **51.012 dB** |
| Mean absolute channel difference | **0.160590** |
| Maximum channel difference | 17 |
| Channels above four levels | 114 |
| Channels above sixteen levels | 1 |

The maximum and outlier counts are retained. This is one fixed shadow fixture; it does
not establish Chrome equivalence for filters, fractional offsets, large blur radii,
arbitrary fonts or complete sites. Raw values are in
[chrome-canvas-shadow-oracle.json](chrome-canvas-shadow-oracle.json).
