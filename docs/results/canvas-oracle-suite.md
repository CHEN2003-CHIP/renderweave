# Reproducible Canvas Chrome oracle suite

`scripts/canvas_oracle_suite.py` replaces four manually reproduced comparisons with one
repeatable gate. It builds neither renderer as part of the run: it requires an existing
release `rw-web-three-bench`, the pinned Three package and installed Chrome. For every
fixture it renders Rust to PPM, waits for Chrome's screenshot to become stable, verifies
96x96 RGB dimensions, and compares every channel with Pillow and NumPy.

Run:

```powershell
python scripts/canvas_oracle_suite.py
```

The command writes raw per-case data to `docs/results/canvas-oracle-suite.json` and
returns nonzero on missing prerequisites, subprocess failure, unstable screenshots or
dimension errors. It never deletes previous output directories.

| Fixture | PSNR | Mean absolute difference | Maximum | Channels >4 | Channels >16 |
|---|---:|---:|---:|---:|---:|
| radial/roundRect | 55.960 dB | 0.064959 | 13 | 73 | 0 |
| conic gradients | 50.835 dB | 0.098307 | 27 | 106 | 14 |
| off-center two-circle radial | 55.627 dB | 0.082718 | 25 | 29 | 1 |
| Canvas shadows | 49.282 dB | 0.174588 | 28 | 145 | 10 |
| color/opacity/blur filters | 54.339 dB | 0.083695 | 18 | 83 | 1 |
| chained subpixel drop-shadow | 53.159 dB | 0.082682 | 14 | 104 | 0 |
| shaped Arabic text | 32.562 dB | 0.524089 | 220 | 386 | 237 |
| **Aggregate** | **40.756 dB** | **0.158720** | **220** | — | — |

The aggregate is channel-weighted over 193,536 RGB samples. It is a regression metric
for these fixed fixtures, not a benchmark, arbitrary-site compatibility score or
byte-identity claim. The Arabic canvas uses its default 300x150 backing store styled to
96x96, so the score includes CSS compositor downsampling. This evidence stage adds no
performance or token claim.
