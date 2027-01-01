# Media-rich web video: paired HyperFrames benchmark

This release benchmark compares complete MP4 workflows on one checked-in page. Both
implementations render the same DOM/GSAP motion, Canvas 2D chart and text, local webfont,
PNG and SVG CSS backgrounds, responsive `<picture>`/`srcset` candidate, H.264 `<video>`,
and delayed local WAV through an AAC mix. HyperFrames 0.10.81 supplies the pinned Chrome
reference. This is stronger integration evidence than a rectangle or single API probe,
but it is still one 640x360, 24 fps, 1.5-second page.

The [raw JSON](web-media-rich-benchmark.json) records all three repetitions, both
orders, media hashes, per-frame PSNR, audio measurements, tool versions, fixture hashes,
and environment details.

## Result

| Metric | RenderWeave | HyperFrames 0.10.81 | Result |
|---|---:|---:|---|
| Successful complete renders | 3 / 3 | 3 / 3 | no failed or rejected run |
| External process wall, median | **917 ms** | **7,689 ms** | **8.39x faster**, **88.07% less time** |
| Wall-time range | 910–923 ms | 7,682–12,660 ms | slower Chrome outlier retained |
| Output size, every run | **185,422 B** | **225,156 B** | **17.65% fewer bytes** |
| Video / audio | H.264 / stereo AAC 48 kHz | H.264 / stereo AAC 48 kHz | 36 frames, 1.5 s, full decode |
| Output bytes, SHA-256 | identical in 3 / 3 | identical in 3 / 3 | deterministic per arm |
| Active 440 Hz RMS | 0.01082155 | 0.01082366 | requested tone preserved |
| 440 Hz purity | 0.99999874 | 0.99999980 | silent edges passed `< 0.1x` RMS gate |

The wall comparison includes each product's process startup and full delivery work.
RenderWeave still hands frames and mixed audio to the same FFmpeg/libx264/AAC encoder;
the gain is the page runtime, browser replacement, frame pipeline and orchestration. It
does not include a native Rust video codec. HyperFrames includes Node, pinned Chrome
headless shell, capture, audio and FFmpeg work. All outputs were new files; RenderWeave
had no frame or artifact cache directory.

This refresh includes the later frame-sampled runtime-audio preflight. RenderWeave's
median rose from the earlier 769 ms snapshot to 917 ms: **+148 ms / 19.2%** on this
page with an audible track, while it still delivered in under one second. The preflight
records timeline-time audio mutations without decoding video frames twice; pages with
no audio nodes or audio-capable scripts skip it. The slowdown is reported as the cost
of deterministic dynamic-audio correctness rather than hidden as an unchanged number.

## Visual agreement

FFmpeg decoded all RGB frames from the first successful pair. Lower error means the
RenderWeave frame is closer to the Chrome reference.

| RGB metric | Value |
|---|---:|
| SSIM, all decoded frames | **0.962336** |
| PSNR, all 24,883,200 channels | **24.7445 dB** |
| Mean absolute channel difference | 4.315489 |
| Channels above 16 levels | 1,073,396 / 24,883,200 (4.31%) |
| Maximum channel difference | 255 |
| Per-frame PSNR range | 24.2249–26.1099 dB |

The score is below RenderWeave's isolated Canvas/DOM oracle results. It does not show
visual parity with Chrome. The remaining differences are concentrated in DOM and Canvas
text masks, rounded clipping and video resampling; Windows Chrome uses a heavier font
mask than the Rust/Parlay/TinySkia path. The checked-in page explicitly declares a block
box for `<picture>` so both engines size its content frame identically. Rust's default
inline layout for that wrapper and arbitrary `<picture>` media queries remain open.

This integration run also motivated a production image path in `renderweave-web`: large
decoded images and video frames displayed below their intrinsic size are prefiltered
once with separable Lanczos resampling and retained by the Widget, followed by Vello's
high-quality sampler for later transforms. This removes the plain bilinear aliasing
visible during development. The formal score above is reported for the complete engine
against Chrome, without attributing the mixed page error to that one change.

## Controls and reproduction

Both sides used one worker, CPU/software rendering, H.264 at CRF 18, medium libx264
preset and the same AAC settings. RenderWeave used `--preset medium
--crf 18`; HyperFrames used `--quality looks --crf 18 --workers 1 --no-browser-gpu
--no-wait`. Repetition 1 ran RenderWeave first; repetition 2 reversed order;
repetition 3 ran RenderWeave first. OS file caches were naturally warm and were not
cleared or primed between runs.

Environment: Windows 10.0.19045 x64, AMD Ryzen 7 7735H, 16 logical CPUs, 16 GB RAM,
Node 24.10.0, FFmpeg/FFprobe 9.1 essentials, pinned Chrome headless shell 158.0.8127.107,
HyperFrames 0.10.81 and RenderWeave 0.1.0 release.

The runner verifies executable/fixture prerequisites and a SHA-256-verified GSAP 3.15
build (`92bb9a96476f983d212a2bc4f54c889039c1696dd4461d40a736860938570fbb`). GSAP is a
downloaded test prerequisite like the other downloaded browser tools, so it stays out
of Git; pass an identical file explicitly when the warm `target/e2e` cache is absent.

```sh
cargo build --release -p renderweave-cli --bin rweave
node scripts/web_media_rich_benchmark.mjs \
  --repetitions 3 \
  --gsap target/e2e/gsap.min.js \
  --result docs/results/web-media-rich-benchmark.json
```

## Token boundary and industrialization estimate

This render comparison makes no language-model call. It adds no new token percentage;
the existing real-model edit-to-MP4 results remain the token evidence, separately
measured at 51.25% fewer total tokens for the small pro-model task, 34.92% for flash,
and 86.9% for the large-scene structured edit. A future media-rich agent-to-MP4 trial is
still required to claim token savings on this page family.

The management scorecard moves conservatively from about 66% to **about 67%**. Complete
media-rich HyperFrames execution is now measured rather than inferred from separate API
probes. The 24.74 dB visual result, default `<picture>` layout gap, single small page,
local-only assets and absent matched model run prevent a larger increase.
