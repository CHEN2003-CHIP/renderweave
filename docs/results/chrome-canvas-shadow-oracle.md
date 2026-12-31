# Canvas shadow output versus real Chrome

The Rust WebRuntime and installed Chrome 159 headless rendered
`fixtures/web/canvas-shadow-blur.js` at explicit time 0.1 seconds. Both pages used the
same default canvas backing store with a 96x96 CSS viewport. Chrome ran with
`--headless=new --no-sandbox --disable-gpu --hide-scrollbars
--force-device-scale-factor=1 --window-size=96,96`. Pillow converted Rust's final PPM
frame and Chrome's screenshot to RGB and compared every channel.

Rust's release run initialized in 54.108 ms and rendered two frames in 11.732 ms total;
those numbers include fixture setup and are not a paired performance claim.

The fixture contains integer and subpixel offsets, Gaussian blur, partial-alpha, stroke
and path shadow cases. Replacing one integer offset with 4.5/-2.5 px made the comparison
harder and lowered the former integer-only result.
Results are:

| Metric | Result |
|---|---:|
| Dimensions | 96x96 RGB |
| Channels compared | 27,648 |
| Mean squared error | **0.767180** |
| PSNR | **49.282 dB** |
| Mean absolute channel difference | **0.174588** |
| Maximum channel difference | 28 |
| Channels above four levels | 145 |
| Channels above sixteen levels | 10 |

The maximum and outlier counts are retained. This is one fixed shadow fixture; it does
not establish Chrome equivalence for filters, large blur radii,
arbitrary fonts or complete sites. Raw values are in
[chrome-canvas-shadow-oracle.json](chrome-canvas-shadow-oracle.json).
