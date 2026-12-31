# Canvas output versus real Chrome

The Canvas radial-gradient and rounded-rectangle fixture was rendered once by the Rust
WebRuntime and once by installed Chrome 159 headless with GPU disabled, then compared as
96x96 RGB frames.

## Command boundary

Rust produced `frame-0001.ppm` at explicit time 0.1 seconds through
`rw-web-three-bench` using `fixtures/web/canvas-ring-rounded.js`. The reproducible
`scripts/canvas_oracle_suite.py` generated a matching default-backing-store HTML page,
waited for Chrome 159's screenshot to become stable, and used Pillow 8.4.0 plus NumPy to
compare RGB channels. Chrome ran with `--headless=new --no-sandbox --disable-gpu
--hide-scrollbars --force-device-scale-factor=1 --window-size=96,96` and the suite's
compositor readiness flags. This supersedes the earlier manually captured geometry.

## Result

| Metric | Result |
|---|---:|
| Dimensions | 96x96 RGB |
| Channels compared | 27,648 |
| Mean squared error | **0.164858** |
| PSNR | **55.960 dB** |
| Mean absolute channel difference | **0.064959** |
| Maximum channel difference | 13 |
| Channels above four levels | 73 |
| Channels above sixteen levels | 0 |

The result establishes high overall visual agreement between the independent Rust and
Chrome rasterizers on radial gradients, rounded paths, animated fill placement and
background blending. No channel exceeds sixteen levels. The maximum value and threshold
counts are retained, and the result does not claim byte identity.

Raw values are in [chrome-canvas-oracle.json](chrome-canvas-oracle.json). This evidence
adds no performance or token claim.
