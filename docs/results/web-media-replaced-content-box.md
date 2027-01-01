# Replaced-media CSS content box and border geometry

After color conversion, the video region still measured only 19.71 dB while the
Canvas chart measured 35.73 dB. A boundary audit of the six vertical source color bars
found a systematic geometric error rather than a residual sampling-kernel error.

The native 320x180 clip has bar runs of 54, 54, 52, 54, 54 and 52 pixels. At a 600-pixel
display width those become approximately 101.25, 101.25, 97.5, 101.25, 101.25 and 97.5
pixels. The previous RenderWeave output had runs of 99, 104, 98, 103, 103 and 93, and its
last transition was six pixels right of the reference. The full measured runs are in
[the geometry audit](web-media-border-geometry.json).

## Root cause and implementation

The clip has `box-sizing: border-box`, a 202x114 CSS border box and a one-CSS-pixel
border. At scale three, its content box is 600x336 physical pixels at an offset of
(3, 3). `DecodedImageWidget::paint` received the 606x342 border box and applied object
fit and clipping to that full rectangle. Object-fit cover therefore enlarged the
320x180 source to 608x342 instead of drawing it in the 600x336 content box.

The replacement widget now resolves physical border insets, computes the content box,
prepares media at that content size and places the image transform at the content
origin. Border radii are reduced by the corresponding border widths and resolved against
the outer border box before clipping the content. A border style of `none` or `hidden`
resolves to zero; this matters because Stylo retains the computed `medium` width until
style resolution is applied.

The same calculation serves `<img>` and `<video>`, including asymmetric borders,
existing `object-fit` and `object-position`, transforms and gradients. After the change,
the observed bar runs are 102, 100, 98, 102, 100 and 97 pixels; every transition is
within two pixels of the scaled source and the six-pixel drift is gone.

## Complete-render result

Three alternating fresh-process pairs with the final executable completed 3/3 per arm
and passed every release gate.

| Metric | Previous color-only build | Content-box fix | HyperFrames |
|---|---:|---:|---:|
| SSIM | 0.973586 | **0.981848** | reference |
| RGB PSNR | 27.0092 dB | **29.3880 dB** | reference |
| Mean absolute channel difference | 3.130190 | **2.759204** | reference |
| Channels above 16 levels | 2.5890% | **2.2300%** | reference |
| Lowest / highest frame PSNR | 26.5269 / 27.9505 | **28.8717 / 30.7159 dB** | reference |
| Output bytes | 582,822 | **580,315** | 691,575 |
| Wall median | 2,029 ms | **2,084 ms** | 10,196 ms |

The final paired result is **4.8925x faster / 79.56% less wall time** than HyperFrames
0.10.81 and **16.09% smaller**. Absolute wall time is not used to attribute the change:
HyperFrames also varied from 9,801 to 10,196 ms across the adjacent batches. The
controlled two-binary result below supplies the performance comparison.

The effect is isolated to the incorrectly sized regions:

| Region | Before PSNR | After PSNR | Before MAE | After MAE |
|---|---:|---:|---:|---:|
| Video | 19.71 dB | **22.51 dB** | 8.83 | **6.50** |
| Right footer/lower video | 17.99 dB | **24.14 dB** | 9.60 | **4.69** |
| Title/header | 29.22 dB | 29.22 dB | 3.08 | 3.08 |
| Canvas chart | 35.73 dB | 35.73 dB | 1.12 | 1.12 |
| Photo card | 33.75 dB | 33.75 dB | 2.56 | 2.56 |

The complete [region audit](web-media-rich-1080-region-diff.json) and
[paired benchmark](web-media-rich-1080-benchmark.md) contain all samples. Video remains
the largest remaining visual gap, but its PSNR increased 2.80 dB and the lower region
increased 6.15 dB without changing other regions.

## Controlled performance and output size

Ten AB/BA pairs alternated the previous filtered-color binary and the content-box binary
with fresh output paths. Post-measurement decode and hashing were excluded from timing.

| Metric | Previous binary | Content-box binary | Result |
|---|---:|---:|---|
| Renderer receipt median | 1,984 ms | **1,943 ms** | **-41 ms / -2.07%** |
| External wall median | 2,073.8 ms | **2,030.2 ms** | **-43.6 ms / -2.10%** |
| Paired receipt saving median | n/a | n/a | **+21.0 ms**, range -121 to +131 |
| Candidate faster | n/a | n/a | **7 / 10 receipts and 7 / 10 wall pairs** |
| Output bytes | 582,822 | **580,315** | **-2,507 B / -0.43%** |
| Determinism | one hash in 10 / 10 | one hash in 10 / 10 | passed |

Every one of the 20 observations completed a full decode. Raw timings, hashes and order
are in [the controlled A/B](web-media-border-box-ab.json). This stage improves visual
accuracy, median render time and output size together; the paired spread is retained.

## Verification

A real RGBA PNG regression uses a 4-pixel color bar with a 4-pixel CSS border and
asserts the content begins after the border. Another assertion covers the opposite
case: `border-style: none` must leave replacement content at the full box edge. The
complete deterministic WebRuntime headless suite passes **63 / 63**. No language model
ran in this stage, so no new token claim is made.
