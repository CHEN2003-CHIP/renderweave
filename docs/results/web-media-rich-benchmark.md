# Media-rich web video: paired HyperFrames benchmark

> **Published RC10 refresh:** The checked-in JSON now records the downloaded
> `v0.1.0-rc.10` Windows executable: median **1,099 ms**, SSIM **0.964495**, PSNR
> **25.0877 dB**, **16.87%** smaller than HyperFrames, all gates passed. The sections
> below preserve the earlier feature-by-feature measurement history; see the
> [published binary matrix](rc10-public-binary-matrix.md) for the current artifact.

This release benchmark compares complete MP4 workflows on checked-in pages. Both
implementations render DOM/GSAP motion, Canvas 2D chart and text, local webfont, PNG and
SVG CSS backgrounds, responsive `<picture>`/`srcset`, local H.264 video and delayed local
WAV through an AAC mix. HyperFrames 0.10.81 supplies the pinned Chrome reference.

The refreshed canonical page is 640x360 at 24 fps for 36 frames. A second 1280x720
corpus variant reuses the same scene with a two-times root transform so the higher
resolution path exercises the same capabilities without silently dropping content. Its
separate [720p report](web-media-rich-720-benchmark.md) records the larger workload.
The [raw JSON](web-media-rich-benchmark.json) contains every repetition, order, media
hash, per-frame PSNR, audio measurement, tool version and expanded fixture hash.

## Refreshed 640x360 result

| Metric | RenderWeave | HyperFrames 0.10.81 | Result |
|---|---:|---:|---|
| Successful complete renders | 3 / 3 | 3 / 3 | no failed or rejected run |
| External process wall, median | **877 ms** | **8,158 ms** | **9.30x faster**, **89.25% less time** |
| Wall-time range | 872-899 ms | 8,016-8,419 ms | every run retained |
| Renderer receipt, median | **766 ms** | n/a | Rust sampling plus FFmpeg delivery |
| Output size, every run | **188,333 B** | **225,156 B** | **16.35% fewer bytes** |
| Video / audio | H.264 / stereo AAC 48 kHz | H.264 / stereo AAC 48 kHz | 36 frames, 1.5 s, full decode |
| Output bytes, SHA-256 | identical in 3 / 3 | identical in 3 / 3 | deterministic per arm |
| Active 440 Hz RMS | 0.01082155 | 0.01082366 | requested tone preserved |
| 440 Hz purity | 0.99999874 | 0.99999980 | silent edges passed `< 0.1x` RMS gate |

The wall comparison includes each product's startup and complete delivery work.
RenderWeave still hands frames and mixed audio to the same FFmpeg/libx264/AAC encoder;
the measured gain comes from the Rust page runtime, frame pipeline and orchestration.
No native Rust video codec is claimed. HyperFrames includes Node, pinned Chrome,
capture, audio and FFmpeg work. All arm outputs were new and RenderWeave used no frame or
artifact cache.

## Color contract and visual agreement

The refreshed encoder explicitly converts RGBA frames to limited-range BT.709 and writes
the matching H.264 VUI. Both the native encoder and caller-supplied RGBA frame path are
covered by a real FFmpeg/FFprobe regression that requires `color_range=tv`,
`color_space=bt709`, `color_transfer=bt709` and `color_primaries=bt709`. Previously the
Web output carried no color tags while the Chrome reference declared BT.709.

Replaced image/video Widgets also apply the node's four CSS border radii. The clip path
resolves horizontal and vertical radii, applies CSS proportional overlap correction and
builds four elliptical corner curves. A real RGBA PNG headless regression verifies that
an image inside a 20-pixel circular clip leaves the corner background visible while its
center remains red. On the media-rich page this fixes the visibly square H.264 video
inside the rounded Chrome card.

FFmpeg decoded all RGB frames from the first successful pair. Lower error means the
RenderWeave frame is closer to the Chrome reference.

| RGB metric | Previous 640x360 report | Refreshed result |
|---|---:|---:|
| SSIM, all decoded frames | 0.962336 | **0.964672** |
| PSNR | 24.7445 dB | **24.8210 dB** |
| Mean absolute channel difference | 4.315489 | 4.441339 |
| Channels above 16 levels | 1,073,396 / 24,883,200 (4.31%) | **1,070,083 (4.30%)** |
| Maximum channel difference | 255 | 255 |
| Per-frame PSNR range | 24.2249-26.1099 dB | 24.2887-26.2408 dB |

SSIM rose by 0.002336 and PSNR by 0.0765 dB, while mean absolute channel difference rose
by 0.12585 and the number of samples above sixteen levels fell slightly. The color
contract therefore improves structural and high-error metrics without uniformly
improving every mean-difference statistic. Output grew from 185,422 to 188,333 bytes
(+1.57%) and remained 16.35% smaller than the same-run HyperFrames output.

The result still falls short of arbitrary-page visual parity. Windows Chrome uses a
heavier font mask than the Rust/Parlay/TinySkia path, and video resampling plus H.264
chroma conversion at high-contrast color bars remain the dominant pixel errors. This
report claims improved structural agreement on this corpus, not equivalence to every
Chrome renderer state.

## Controls and reproduction

Both arms used one worker, software rendering, medium libx264, CRF 18 and the same AAC
settings. RenderWeave used `--preset medium --crf 18`; HyperFrames used `--quality looks
--crf 18 --workers 1 --no-browser-gpu --no-wait`. Repetition orders alternated. OS file
caches were naturally warm and neither arm used a render cache.

The runner verifies prerequisites and a SHA-256-pinned GSAP 3.15 file. GSAP remains a
downloaded test prerequisite. Width, height, FPS, frame count, duration, fixture and CRF
are now explicit controls rather than hidden constants.

```sh
cargo build --release -p renderweave-cli --bin rweave
node scripts/web_media_rich_benchmark.mjs \
  --repetitions 3 \
  --gsap target/e2e/gsap.min.js \
  --renderweave target/release/rweave.exe \
  --work-dir target/bench/media-rich-640-bt709 \
  --result docs/results/web-media-rich-benchmark.json
```

The refreshed release executable SHA-256 is
`79a58cc5cfc452e608325c175c1d6db94967186f9028fb1b0bf3f8125a6b7cee`.

## Token boundary and progress

No language model ran for this render benchmark, so it adds **no token percentage**.
The existing real-model edit-to-MP4 evidence remains separately bounded: 51.25% lower
total tokens on the matched small pro-model task, 34.92% on flash and 86.9% on the large
structured edit. Wider media-rich agent workflows still need their own matched trials.

The verified BT.709 contract, replaced-element rounded clipping and second resolution
corpus close a visual and evidence gap without invoking a browser in the Rust delivery
path. The management planning estimate moves from about **93% to about 94%**.
