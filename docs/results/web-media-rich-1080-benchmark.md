# 1920x1080 media-rich Chrome/HyperFrames release gate

> **Published RC10 refresh:** The checked-in JSON now records the downloaded
> `v0.1.0-rc.10` Windows executable: median **2,252 ms**, SSIM **0.982101**, PSNR
> **29.4738 dB**, **15.80%** smaller than HyperFrames, all gates passed. The detailed
> sections below preserve controlled feature attribution; see the
> [published binary matrix](rc10-public-binary-matrix.md) for the current artifact.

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
| External wall median | **2,038 ms** | **12,792 ms** | **6.2767x faster**, **84.07% less time** |
| Wall range | 2,023-2,101 ms | 9,614-14,009 ms | every sample retained |
| Renderer receipt median | **1,924 ms** | n/a | includes H.264/AAC delivery |
| Output size, every run | **582,328 B** | **691,575 B** | **15.80% smaller** |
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
[explicit RGB-to-BT.709 conversion](web-media-color-conversion.md). The final
replacement content-box fix removes a six-pixel bar-boundary drift and raises video
region PSNR from 19.71 to 22.51 dB; see
[replaced-media geometry](web-media-replaced-content-box.md).
The final fractional-fit refinement preserves the original 600x337.5 cover geometry
instead of recomputing it from the integer 600x338 texture. It adds a controlled +0.71%
receipt cost and +1.14% wall cost; see
[fractional object-fit geometry](web-media-fractional-fit.md). HyperFrames wall time
also varied from 9,801 to 12,792 ms across adjacent batches, so product-level ratios
are retained as observed but are not used to attribute geometry changes.

## Chrome visual agreement

FFmpeg decoded all RGB channels of all 36 frames from the first successful pair.

| Metric | Result |
|---|---:|
| SSIM | **0.982101** |
| RGB PSNR | **29.4738 dB** |
| Mean absolute channel difference | **2.746121** |
| Channels above 16 levels | 4,970,748 / 223,948,800 (2.220%) |
| Per-frame PSNR range | 28.9954-30.7455 dB |
| Maximum channel difference | 255 |

The result is useful integration evidence and still visibly below pixel parity. A
region and tile audit shows that high-contrast video scaling remains dominant: its
region measured 22.64 dB while the Canvas chart measured 35.73 dB and the photo card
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
| SSIM | at least 0.95 | 0.982101 |
| RGB PSNR | at least 24 dB | 29.4738 dB |
| Wall-time speedup | at least 2x | 6.2767x |
| Output-size reduction | at least 10% | 15.80% |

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
`7875a46d5ebfdef0be756e6d27cbad32d14d7aa75e00cc662ea8f538a3c954eb`.
The report also records the FFmpeg, FFprobe metadata and pinned browser executable hash.

## Token boundary and progress

No language model ran in this benchmark, so it adds no token percentage. Existing
structured-edit trials remain the token evidence and are not generalized to this page.
The original verified 1080p corpus and quality gate advanced the management planning
estimate from about 94% to 95%; the filtered media sampler advanced it to 96%, explicit
color conversion to 97%, and the replaced-content box fix to **about 98%**. Fractional
fit refinement improves the same geometry stage without advancing the planning index.
That estimate remains a planning index rather than a Chrome conformance percentage.
