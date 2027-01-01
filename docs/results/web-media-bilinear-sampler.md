# Filtered bilinear sampling for replaced media

The 1080p media-rich page previously used Vello's bicubic `ImageQuality::High` for
every replaced image and video frame, including magnification. Region-level decoding
showed that this was the wrong place to spend work: the video region measured
**19.61 dB** while the Canvas chart measured **35.47 dB**, the photo card 33.95 dB and
the title 29.22 dB. Eight-by-six tile attribution placed most squared error in the
right-bottom video tiles. This contradicted the earlier aggregate explanation that
font masks were the dominant remaining error.

## Implementation

`DecodedImageWidget` now uses the CSS `image-rendering: auto` filtered bilinear
semantics for scene sampling. Before handing pixels to Vello, `prepared_pixels`
materializes the CSS display size: reductions use the existing separable Lanczos3
filter and enlargements use the triangular kernel. Vello therefore samples a texture
near 1:1 instead of repeating a multi-tap kernel across every output pixel.

This is a renderer change rather than a fixture-specific setting. It applies to decoded
images and video frames using the existing object-fit, object-position, border and clip
geometry. It does not change the image decoder, H.264/AAC encoder or CSS cascade.

## Visual result

The refreshed complete 1080p run kept the same thresholds, fixture, CRF, encoder and
frame count. Against the pinned Chrome/HyperFrames reference, the whole-frame metrics
changed slightly in a positive direction:

| Metric | Bicubic baseline | Filtered bilinear | Change |
|---|---:|---:|---:|
| SSIM | 0.973217 | **0.973271** | +0.000054 |
| RGB PSNR | 26.9335 dB | **26.9603 dB** | +0.0268 dB |
| Mean absolute channel difference | 3.258164 | **3.257089** | -0.001075 |
| Channels above 16 levels | 2.6076% | **2.5981%** | -0.0095 percentage points |
| Output bytes | 582,548 | 589,922 | +7,374 (+1.27%) |

The localized result is mixed and remains visible in the raw reports:

| Region | Before PSNR | After PSNR |
|---|---:|---:|
| Title/header | 29.22 dB | 29.21 dB |
| Canvas chart | 35.47 dB | 35.47 dB |
| Photo card | 33.95 dB | 33.76 dB |
| Video | 19.61 dB | 19.65 dB |
| Right footer/lower video | 17.92 dB | 17.94 dB |

The GPU-oriented bicubic path was therefore not universally worse. The filter fixes
the dominant video direction slightly, reduces whole-frame error, and costs one
percent more output bytes while making photo sampling slightly worse. Those tradeoffs
are retained rather than presenting a single improved score without its boundaries.
Raw evidence is in the
[before](web-media-rich-1080-region-diff-before-sampler.json),
[after](web-media-rich-1080-region-diff.json) and
[complete paired run](web-media-rich-1080-benchmark.json) reports.

## Controlled performance result

HyperFrames wall time varies between benchmark batches, so the cross-product speedup
is not used to claim the sampler improvement. Two RenderWeave release binaries were
instead alternated on the same host, page, 1920x1080 geometry, 36 frames, one worker,
medium libx264 and CRF 18. Each observation wrote a fresh output; post-measurement
decode and hashing were excluded from timing.

| Metric | Bicubic baseline | Filtered bilinear | Result |
|---|---:|---:|---|
| External wall median, 10 runs | 2,163.95 ms | **1,977.70 ms** | **186.25 ms / 8.61% lower** |
| Renderer receipt median, 10 runs | 2,073.00 ms | **1,889.50 ms** | **183.50 ms / 8.85% lower** |
| Paired receipt saving median | n/a | n/a | **180.50 ms**, range 154-316 ms |
| Paired wall saving median | n/a | n/a | **188.70 ms**, range 145.6-311.1 ms |
| Candidate faster | n/a | n/a | **10 / 10 receipts and 10 / 10 wall pairs** |
| Determinism | one hash in 10 / 10 | one hash in 10 / 10 | passed |

The baseline executable SHA-256 was
`7c0920856b23350ae0d01ce38a67e77f7016065254a7320a0c95fda08f7ab50d`;
the candidate was
`c67893c8ca370426f67110563d6a705de674cb2ffc1420d3c0978b117a08afbb`.
Every one of the 20 outputs completed a full video+audio decode. Raw timing samples,
order and hashes are in the [A/B JSON](web-media-sampler-ab.json).

## Verification and boundary

The deterministic CPU WebRuntime headless suite passed **62 / 62** after the change.
The complete paired 1080p run still passed its SSIM, PSNR, speedup, size, completion
and deterministic-output gates. The new performance result is tied to this complete
render workload; it does not establish the same percentage for a different video
codec, GPU compositor, source resolution or codec quality.

The two audit utilities are checked in under `scripts`:
`video_region_diff.py` localizes RGB error by named boxes and disjoint tiles, while
`web_media_binary_ab.py` alternates two binaries with fresh outputs and validates each
result. No language model ran in this stage, so no new token claim is made.
