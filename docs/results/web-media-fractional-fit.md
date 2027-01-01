# Preserve fractional object-fit geometry across prepared media textures

The content-box fix removed the large video drift, but a second geometry issue remained
for `object-fit: cover`. The 320x180 source inside a 600x336 content box fits to
600x337.5. Pixel storage requires an integer 600x338 prepared texture, and the previous
transform then recomputed cover from those rounded texture dimensions. It displayed
600x336 with no vertical crop, effectively turning the fractional cover result into a
different aspect ratio.

## Implementation

`prepared_pixels` returns both the integer stored texture dimensions and the fitted
floating-point display size calculated from the original source dimensions.
`media_object_transform` maps the prepared texture to that preserved fit and computes
object-position from the original layout geometry. Rounding now affects only storage,
not CSS sizing or crop.

This preserves fractional width, height and object-position for all replaced images
and video, including cover, contain, scale-down and fill. The complete deterministic
WebRuntime headless suite passes **63 / 63**, and strict Clippy passes with warnings as
errors.

## Quality result

The final paired run completed 3/3 per arm and passed all release gates.

| Metric | Rounded-fit geometry | Fractional-fit geometry | HyperFrames |
|---|---:|---:|---:|
| SSIM | 0.981848 | **0.982101** | reference |
| RGB PSNR | 29.3880 dB | **29.4738 dB** | reference |
| Mean absolute channel difference | 2.759204 | **2.746121** | reference |
| Channels above 16 levels | 2.2300% | **2.2196%** | reference |
| Lowest / highest frame PSNR | 28.8717 / 30.7159 | **28.9954 / 30.7455 dB** | reference |
| Output bytes | 580,315 | 582,328 | 691,575 |

The paired product result reports RenderWeave **2,038 ms** median and HyperFrames
**12,792 ms**, but this batch's HyperFrames range was 9,614-14,009 ms. That large spread
is retained; the cross-product ratio is not used to attribute this change.

Only the video-related regions changed:

| Region | Rounded-fit PSNR | Fractional-fit PSNR | Rounded MAE | Fractional MAE |
|---|---:|---:|---:|---:|
| Video | 22.51 dB | **22.64 dB** | 6.50 | **6.39** |
| Right footer/lower video | 24.14 dB | **24.38 dB** | 4.69 | **4.59** |
| Title/header | 29.22 dB | 29.22 dB | 3.08 | 3.08 |
| Canvas chart | 35.73 dB | 35.73 dB | 1.12 | 1.12 |
| Photo card | 33.75 dB | 33.75 dB | 2.56 | 2.56 |

Raw region evidence is in [the final region diff](web-media-rich-1080-region-diff.json)
and [the full paired run](web-media-rich-1080-benchmark.md).

## Controlled cost and decision

Ten AB/BA pairs used isolated release binaries with fresh outputs:

| Metric | Rounded-fit binary | Fractional-fit binary | Change |
|---|---:|---:|---:|
| Renderer receipt median | 1,899.0 ms | 1,912.5 ms | **+13.5 ms / +0.71%** |
| External wall median | 1,988.0 ms | 2,010.75 ms | **+22.75 ms / +1.14%** |
| Paired receipt saving median | n/a | n/a | **-8.0 ms**, range -115 to +65 |
| Paired wall saving median | n/a | n/a | **-23.45 ms**, range -116.1 to +59.1 |
| Candidate faster | n/a | n/a | 5 / 10 receipts, 4 / 10 wall pairs |
| Output bytes | 580,315 | 582,328 | **+2,013 B / +0.35%** |
| Determinism | one hash in 10 / 10 | one hash in 10 / 10 | passed |

This stage is retained as CSS geometry correctness and a small visual improvement. It
does not claim a speedup: the measured cost is below one percent on renderer receipts
and about one percent on external wall time. Raw binary hashes, order and all samples
are in [the fractional-fit A/B](web-media-fractional-fit-ab.json). The management
estimate remains about 98%; no language model ran and no token claim changes.
