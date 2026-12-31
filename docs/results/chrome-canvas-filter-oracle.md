# Canvas filter output versus real Chrome

The Rust WebRuntime and Chrome 159 headless rendered
`fixtures/web/canvas-filter.js` at explicit time 0.1 seconds. Both pages preserved the
same default canvas backing store and 96x96 CSS viewport. Chrome used
`--headless=new --no-sandbox --disable-gpu --hide-scrollbars
--force-device-scale-factor=1 --window-size=96,96`. Pillow compared Rust's final PPM
frame with the Chrome screenshot across every RGB channel.

The fixture exercises grayscale, partial sepia and brightness, hue rotation and
saturation, and blurred opacity. The first oracle run caught an implementation error where
partial sepia interpolated in the wrong direction. Correcting that matrix and rerunning
produced:

| Metric | Result |
|---|---:|
| Dimensions | 96x96 RGB |
| Channels compared | 27,648 |
| Mean squared error | **0.239439** |
| PSNR | **54.339 dB** |
| Mean absolute channel difference | **0.083695** |
| Maximum channel difference | 18 |
| Channels above four levels | 83 |
| Channels above sixteen levels | 1 |

Raw values are in [chrome-canvas-filter-oracle.json](chrome-canvas-filter-oracle.json).
The maximum and all threshold counts remain visible. This is one small filter fixture,
not a broad CSS filter or font/rasterizer equivalence claim.
