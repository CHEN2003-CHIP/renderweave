# 1920x1080 media-rich Chrome/HyperFrames release gate

This corpus exercises the complete supported delivery path at three times the
canonical scene's linear dimensions: DOM and GSAP animation, a local webfont, responsive
PNG selection, PNG/SVG CSS backgrounds, animated Canvas 2D chart and text, local H.264
video, and delayed 440 Hz WAV mixed to stereo AAC. The page keeps the canonical 640x360
layout units inside a `scale(3)` root transform.

The checked-in [raw JSON](web-media-rich-1080-benchmark.json) records the expanded fixture
and GSAP hashes, exact tool and executable hashes, commands, timing samples, output
hashes, per-frame metrics, audio analysis and every release-gate check.

## Complete-delivery result

Two arms ran in alternating fresh-process pairs with one CPU worker, medium libx264,
CRF 18, 24 fps and 36 frames over 1.5 seconds. HyperFrames 0.10.81 used pinned Chrome
headless and software rendering.

| Metric | RenderWeave | HyperFrames 0.10.81 | Result |
|---|---:|---:|---|
| Complete video+audio renders | 3 / 3 | 3 / 3 | every output fully decoded |
| External wall median | **2,029 ms** | **9,801 ms** | **4.8305x faster**, **79.30% less time** |
| Wall range | 2,028-2,060 ms | 9,652-9,895 ms | every sample retained |
| Renderer receipt median | **1,917 ms** | n/a | includes H.264/AAC delivery |
| Output size, every run | **582,822 B** | **691,575 B** | **15.73% smaller** |
| Output SHA-256 | identical 3 / 3 | identical 3 / 3 | deterministic per arm |
| Active 440 Hz RMS | 0.01082155 | 0.01082366 | requested tone preserved |
| 440 Hz purity | 0.99999874 | 0.99999980 | both above the 0.9 gate |

Both implementations share the system FFmpeg/libx264/AAC encoder boundary. The measured
gain therefore covers the Rust script, DOM, Canvas, media and orchestration pipeline
relative to Node, Chrome capture and HyperFrames orchestration. It is not a native Rust
codec claim or a general website speed claim.

HyperFrames varied substantially across benchmark batches: the preceding bicubic
baseline batch measured a 12,864 ms median with a 9,518-16,691 ms range, while this
filtered-bilinear batch measured 9,495 ms with a 9,473-10,532 ms range. Cross-batch
wall ratios are not treated as sampler gains. A separate alternating 10-pair run of the
old and new RenderWeave binaries measured the renderer change directly; see
[filtered bilinear sampling](web-media-bilinear-sampler.md). The final color-conversion
change has its own 10-pair A/B and accepts a measured 1.36% receipt cost while
improving visual error and reducing output bytes; see
[explicit RGB-to-BT.709 conversion](web-media-color-conversion.md).

## Chrome visual agreement

FFmpeg decoded all RGB channels of all 36 frames from the first successful pair.

| Metric | Result |
|---|---:|
| SSIM | **0.973586** |
| RGB PSNR | **27.0092 dB** |
| Mean absolute channel difference | **3.130190** |
| Channels above 16 levels | 5,797,933 / 223,948,800 (2.589%) |
| Per-frame PSNR range | 26.5269-27.9505 dB |
| Maximum channel difference | 255 |

The result is useful integration evidence and still visibly below pixel parity. A
region and tile audit shows that high-contrast video scaling remains dominant: its
region measured 19.71 dB while the Canvas chart measured 35.73 dB and the photo card
33.75 dB. Window font masks are a smaller contributor on this page. An SSIM score
above the gate does not establish equivalence for arbitrary pages, fonts, video
scaling states or browser APIs. Raw region evidence is in the
[region audit](web-media-rich-1080-region-diff.json).

## Enforced release gate

The benchmark now accepts numeric thresholds and exits non-zero when a requirement
fails. A negative smoke run with a missing comparison arm and an impossible SSIM target
returned exit code 1 and wrote `release_gate.passed: false`; the raw evidence is generated
under `target/bench` and intentionally is not committed. HyperFrames wall-time spread is
retained in both batches; this single-host result is not a general throughput claim.

This 1080p run required and passed:

| Requirement | Threshold | Actual |
|---|---:|---:|
| Complete renders, both arms | 3 / 3 each | passed |
| Deterministic output per arm | one SHA-256 | passed |
| SSIM | at least 0.95 | 0.973586 |
| RGB PSNR | at least 24 dB | 27.0092 dB |
| Wall-time speedup | at least 2x | 4.8305x |
| Output-size reduction | at least 10% | 15.73% |

These are release thresholds for this declared corpus and renderer boundary. Each new
corpus still needs its own baseline and threshold review.

## Reproduction

```sh
cargo build --release --locked -p renderweave-cli --bin rweave
node scripts/web_media_rich_benchmark.mjs \
  --fixture fixtures/web/media-rich-1080 \
  --width 1920 --height 1080 --fps 24 --frames 36 --duration 1.5 \
  --repetitions 3 \
  --renderweave target/release/rweave.exe \
  --work-dir target/bench/media-rich-1080-gated \
  --result docs/results/web-media-rich-1080-benchmark.json \
  --min-ssim 0.95 --min-psnr-db 24 --min-speedup 2 \
  --min-size-reduction-percent 10 --require-deterministic
```

The measured release executable SHA-256 is
`f787fc1c4e1c7b3367231f1db78b2658f35b5544a6933e4439ab0dabc7daf41c`.
The report also records the FFmpeg, FFprobe metadata and pinned browser executable hash.

## Token boundary and progress

No language model ran in this benchmark, so it adds no token percentage. Existing
structured-edit trials remain the token evidence and are not generalized to this page.
The original verified 1080p corpus and quality gate advanced the management planning
estimate from about 94% to 95%; the filtered media sampler advances it to 96%, and the
explicit color conversion advances it to **about 97%**. That estimate remains a
planning index rather than a Chrome conformance percentage.
