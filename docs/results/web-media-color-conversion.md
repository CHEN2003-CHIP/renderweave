# Explicit RGB-to-BT.709 conversion for encoded media

After the filtered sampler change, region metrics still showed high-contrast video as
the main error source. The complete renderer was not the only variable: RenderWeave fed
RGBA to FFmpeg's default conversion, while HyperFrames explicitly selected its SDR
capture color filter. FFmpeg's default interpolated chroma with bicubic resampling;
HyperFrames used nearest chroma plus full-precision rounding.

## Controlled filter screen

A temporary runtime selector compared conversion filters on the same 1920x1080,
36-frame page and the same deterministic HyperFrames reference. Every candidate used
the same rendered frames, x264 preset, CRF, BT.709 tags and audio path. The selector
was removed before the final build.

| RGB to BT.709 flags | SSIM | PSNR | Mean absolute error | Above 16 levels | Bytes |
|---|---:|---:|---:|---:|---:|
| `bilinear+accurate_rnd` | **0.973586** | **27.0092 dB** | **3.130190** | 2.5890% | **582,822** |
| `area+accurate_rnd` | 0.973468 | 26.9851 dB | 3.134562 | **2.5832%** | 592,333 |
| `bicubic+accurate_rnd` | 0.973320 | 26.9680 dB | 3.150748 | 2.5924% | 593,166 |
| `lanczos+accurate_rnd` | 0.973197 | 26.9616 dB | 3.159300 | 2.5997% | 597,678 |
| prior default / `bicubic` | 0.973271 | 26.9603 dB | 3.257089 | 2.5981% | 589,922 |
| `neighbor+accurate_rnd` | 0.972563 | 26.8309 dB | 3.222439 | 2.7236% | 604,137 |

The HyperFrames-style nearest-neighbor experiment was rejected: it reduced PSNR and
SSIM and increased both error-area and file size. `area` had the smallest tail above 16
levels, but `bilinear+accurate_rnd` led the other quality metrics while producing the
smallest file. Raw screen data is in
[the filter screen](web-media-color-filter-screen.json).

Both `encode_scene` and `encode_rgba_frames` now use one fixed contract:

```text
format=gbrp,scale=out_color_matrix=bt709:out_range=tv:flags=bilinear+accurate_rnd
```

The existing transfer, primaries, matrix and limited-range tags remain explicit on the
H.264 stream. The two public encoding entry points cannot drift into different color
semantics.

## Final paired result

Three alternating fresh-process pairs with the final executable passed every release
gate. RenderWeave completed 3/3 and HyperFrames 0.10.81 completed 3/3.

| Metric | RenderWeave | HyperFrames | Result |
|---|---:|---:|---|
| External wall median | **2,029 ms** | 9,801 ms | **4.8305x / 79.30% lower** |
| Wall range | 2,028-2,060 ms | 9,652-9,895 ms | all samples retained |
| Renderer receipt median | **1,917 ms** | n/a | includes delivery |
| Output bytes | **582,822 B** | 691,575 B | **15.73% smaller** |
| SSIM | **0.973586** | reference | passes >= 0.95 |
| RGB PSNR | **27.0092 dB** | reference | passes >= 24 dB |
| Mean absolute channel difference | **3.130190** | reference | down from 3.257089 |
| RGB channels above 16 levels | **2.5890%** | reference | down from 2.5981% |

Relative to the preceding bicubic-default build, PSNR rose **0.0489 dB**, SSIM rose
**0.000315**, mean absolute error fell **3.90%**, and output size fell **1.20%**. All
36 frames remained deterministic. The lowest per-frame PSNR rose from 26.4744 to
26.5269 dB and the highest from 27.9032 to 27.9505 dB.

## Region and cost boundary

The color conversion helped more than the video region alone:

| Region | Previous PSNR | Final PSNR | Previous MAE | Final MAE |
|---|---:|---:|---:|---:|
| Canvas chart | 35.47 dB | **35.73 dB** | 1.69 | **1.12** |
| Video | 19.65 dB | **19.71 dB** | 8.95 | **8.83** |
| Lower footer/video | 17.94 dB | **17.99 dB** | 9.75 | **9.60** |
| Title/header | 29.21 dB | 29.22 dB | 3.09 | 3.08 |
| Badge/gutter | 35.39 dB | 35.31 dB | 2.62 | **2.54** |
| Photo card | 33.76 dB | 33.75 dB | 2.54 | 2.56 |

The dominant video region remains the largest visual gap. Raw final region metrics are
in [the region diff](web-media-rich-1080-region-diff.json).

The quality gain has a measured runtime cost. Ten alternating pairs of isolated release
binaries kept renders in fresh paths and excluded post-measurement decode and hashing:

| Metric | Bicubic default | Bilinear/accurate | Change |
|---|---:|---:|---:|
| Renderer receipt median | 1,871.5 ms | 1,897.0 ms | **+25.5 ms / +1.36%** |
| External wall median | 1,958.4 ms | 1,991.45 ms | **+33.05 ms / +1.69%** |
| Paired receipt saving median | n/a | n/a | **-33.0 ms**, range -71 to +18 |
| Candidate faster | n/a | n/a | 2 / 10 receipts, 1 / 10 wall pairs |
| Output bytes | 589,922 | **582,822** | **-7,100 B / -1.20%** |
| Determinism | one hash in 10 / 10 | one hash in 10 / 10 | passed |

This stage is therefore retained as a visual-integrity and output-efficiency
improvement, not claimed as a speedup. It accepts roughly 1-2% renderer overhead while
the complete product remains about 4.83x faster than HyperFrames on this corpus. Raw
timings and binary hashes are in
[the conversion A/B](web-media-color-conversion-ab.json).

## Verification

The final build passed all **5** encoder integration tests and all **15** CLI integration
tests, including both native-scene and direct-RGBA encoding, real FFmpeg full decode,
metadata probing, external audio, cancellation/progress and the Web video path. No
language model ran, so token evidence does not change.
