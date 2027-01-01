# 1280x720 media-rich Chrome/HyperFrames comparison

> **Published RC10 refresh:** The checked-in JSON now records the downloaded
> `v0.1.0-rc.10` Windows executable: median **1,578 ms**, SSIM **0.979192**, PSNR
> **28.2339 dB**, **20.29%** smaller than HyperFrames, all gates passed. The sections
> below preserve the earlier feature-by-feature history; see the
> [published binary matrix](rc10-public-binary-matrix.md) for the current artifact.

The first media-rich comparison covered one 640x360 page. This corpus adds a second
resolution while preserving the complete workload: DOM/GSAP animation, web font,
responsive PNG selection, CSS bitmap and SVG backgrounds, Canvas 2D chart, H.264 video,
local WAV and stereo AAC delivery.

`fixtures/web/media-rich-720/index.html` keeps the canonical 640x360 layout units inside
a two-times root transform and declares a 1280x720 composition and caption. Both Rust
and HyperFrames therefore exercise the same scene at four times the pixel area. The
runner now exposes fixture, dimensions, FPS, frame count, duration and CRF explicitly.
The raw [720p JSON](web-media-rich-720-benchmark.json) records all expanded fixture and
GSAP hashes, executable versions, commands, timings, output hashes and per-frame scores.

## Complete-delivery result

Three alternating fresh-process repetitions ran both arms at one CPU worker, medium
libx264, CRF 18, 24 fps and 36 frames over 1.5 seconds. HyperFrames 0.10.81 supplied the
pinned Chrome headless reference.

| Metric | RenderWeave | HyperFrames 0.10.81 | Result |
|---|---:|---:|---|
| Complete video+audio renders | 3 / 3 | 3 / 3 | both decoded fully |
| External wall median | **1,587 ms** | **9,910 ms** | **6.2445x faster**, **83.99% less time** |
| Wall range | 1,538-1,659 ms | 8,408-10,977 ms | every run retained |
| Renderer receipt median | **1,463 ms** | n/a | includes H.264/AAC delivery |
| Output bytes, every run | **342,880 B** | **420,950 B** | **18.55% smaller** |
| Output hash stability | identical 3 / 3 | identical 3 / 3 | deterministic per arm |
| Active 440 Hz RMS | 0.01082155 | 0.01082366 | tone and silent edges preserved |
| 440 Hz purity | 0.99999874 | 0.99999980 | both above the 0.9 gate |

At 1280x720 RenderWeave still uses the shared FFmpeg/libx264/AAC encoder. The measured
gain is the Rust script/DOM/Canvas/media pipeline plus orchestration relative to Node,
Chrome capture and HyperFrames orchestration. It is not a native Rust codec or a generic
website speed claim.

## Chrome visual agreement

FFmpeg decoded every RGB channel of all 36 frames from the first successful pair:

| Metric | Result |
|---|---:|
| SSIM | **0.970852** |
| RGB PSNR | **26.3789 dB** |
| Mean absolute channel difference | 3.486467 |
| Channels above 16 levels | 2,903,372 / 99,532,800 (2.917%) |
| Per-frame PSNR range | 25.8876-27.3150 dB |
| Maximum channel difference | 255 |

The output declares limited-range BT.709 across range, matrix, transfer and primaries.
Replaced `<img>`/`<video>` Widgets now clip to all four computed CSS corner radii with
proportional CSS overlap correction. This removes the square video corners visible at
720p while preserving the surrounding rounded card and border. A dedicated RGBA PNG
headless test guards the clip geometry; real FFmpeg/FFprobe tests guard the color
contract on both encoder entry points.

The remaining error is still visible in detailed pixel comparisons. Chrome's heavier
Windows font masks differ from the Rust grayscale stack, and high-contrast video edges
are sensitive to resampling and H.264 chroma conversion. SSIM above 0.97 on this
integration corpus is useful production evidence, not a declaration of byte-identical or
arbitrary-site Chrome parity.

## Reproduction

```sh
cargo build --release -p renderweave-cli --bin rweave
node scripts/web_media_rich_benchmark.mjs \
  --fixture fixtures/web/media-rich-720 \
  --width 1280 --height 720 --fps 24 --frames 36 --duration 1.5 \
  --repetitions 3 \
  --renderweave target/release/rweave.exe \
  --work-dir target/bench/media-rich-720-final \
  --result docs/results/web-media-rich-720-benchmark.json
```

The checked release executable SHA-256 is
`79a58cc5cfc452e608325c175c1d6db94967186f9028fb1b0bf3f8125a6b7cee`.

## Token boundary and progress

No language model ran, so this stage adds no token percentage. Existing structured-edit
model trials remain the token evidence: 51.25% fewer total tokens on the matched small
pro-model MP4 task, 34.92% on flash and 86.9% on the large scene. A media-rich agent
workflow still requires its own matched trial before making a token claim for this page.

The verified high-resolution corpus, color contract and replaced-element clipping move
the management planning estimate from about **93% to about 94%**. This remains a
planning estimate rather than a Chrome conformance percentage.
