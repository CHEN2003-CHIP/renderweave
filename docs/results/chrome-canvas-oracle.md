# Canvas output versus real Chrome

The Canvas radial-gradient and rounded-rectangle fixture was rendered once by the Rust
WebRuntime and once by installed Chrome 159 headless with GPU disabled, then compared as
96x96 RGB frames.

## Command boundary

Rust produced `frame-0001.ppm` at explicit time 0.1 seconds through
`rw-web-three-bench` using `fixtures/web/canvas-ring-rounded.js`. A matching HTML page
invoked the same fixture at 0.1 seconds. Chrome 159 loaded that page with
`--headless=new --no-sandbox --disable-gpu --force-device-scale-factor=1
--window-size=96,96 --screenshot=...`. Pillow 8.4.0 converted both images to RGB and
computed absolute channel differences. This is one small visual oracle, not a timing or
full-site compatibility claim.

## Result

| Metric | Result |
|---|---:|
| Dimensions | 96x96 RGB |
| Channels compared | 27,648 |
| Mean squared error | **0.198098** |
| PSNR | **55.162 dB** |
| Mean absolute channel difference | **0.048358** |
| Maximum channel difference | 34 |
| Channels above four levels | 19 |
| Channels above sixteen levels | 4 |

The result establishes high overall visual agreement between the independent Rust and
Chrome rasterizers on radial gradients, rounded paths, animated fill placement and
background blending. Only 19 of 27,648 channels exceed four levels; the four larger
differences are consistent with independent curve anti-alias coverage/system font edge
rasterization rather than fill-color disagreement. The maximum value is retained, and
the result does not claim byte identity.

Raw values are in [chrome-canvas-oracle.json](chrome-canvas-oracle.json). This evidence
adds no performance or token claim.
