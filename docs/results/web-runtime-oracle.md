# Rust Web Runtime single-frame oracle

Measured 2026-12-30 on Windows x86-64 against `fixtures/web/ordinary.html`: 1280x720,
CSS variables, class selectors, Flex, Grid, border radius, box shadow and system-font
text. This is a single-frame correctness and resource probe, not a full-video benchmark.

## Implementations

- Rust: `rw-web-probe` release build using Blitz 0.3.0-beta.6, Stylo/Taffy/Parley and
  Vello CPU 0.4 through `anyrender_vello_cpu` 0.19.
- Chromium oracle: installed Chrome 159, `--headless=new --disable-gpu --no-sandbox`,
  fresh profile per trial, 1280x720 PNG, virtual-time budget 1000 ms.
- Both read the same local HTML after OS file caches were warm. No GPU or video-encoding
  timing is included.

## Observed results

| Metric | Rust Blitz + Vello CPU | Chromium 159 |
|---|---:|---:|
| Process wall | 62–76 ms across warm probe trials | 608–647 ms |
| Peak memory | 17.2 MB `PeakWorkingSet64` | 518–565 MB summed working set |
| Output | 1280x720 RGB PPM | 1280x720 PNG, 21,156 bytes |

The Rust probe was held alive for 1000 ms in three separate memory trials to expose
Windows `PeakWorkingSet64`; all three measured 17.2 MB. Chromium memory is the sampled
sum of its newly-created process tree every 5 ms. The units are captured differently,
so the useful conclusion is order-of-magnitude separation on this simple page, not a
precise universal memory ratio.

Decoded comparison against the Chromium screenshot produced SSIM All **0.9807** and
average PSNR **23.99 dB**. Visual inspection confirms matching placement, wrapping,
rounded corners and shadow. Differences are concentrated in font/edge antialiasing and
subtle colour/readback differences; this is not yet pixel-identical.

## Proven and not yet proven

Proven on this probe:

- Ordinary class/CSS-variable/Flex/Grid HTML renders headlessly with no browser process.
- CSS animations sample deterministically at explicit times without wall-clock sleeps.
- QuickJS reads Blitz computed styles and CSSOM geometry through the DOM bridge; an
  unmodified GSAP 3.15 timeline drives a real box from 30 to 70 to 110 px with distinct
  Vello output at each sample.
- One simple page uses drastically less process memory than full Chrome on this machine.

Not yet proven:

- complete HTML/CSS conformance;
- full JavaScript/GSAP plugin coverage, complete Canvas 2D, WebGL, Three.js or video layers;
- multi-frame throughput against HyperFrames' warm browser worker model;
- GPU memory, long-running leaks or concurrency scaling;
- whole-project replacement. This experimental runtime is not yet selected by the default
  RenderWeave CLI/MCP path.

The next gate is a multi-frame CSS animation benchmark with the same warm-process and
pixel-quality protocol, followed by DOM/JavaScript runtime integration.

## Warm-document animation sequence

`rw-web-anim-probe` now reuses one `WebDocument`, including its DOM, style/layout state,
font resources and Vello CPU renderer, across a 30-frame CSS animation. Fixture:
`fixtures/web/animation.html`, 1280x720, 10 fps over 3 seconds. The ordinary page uses
CSS variables, a radial gradient, Flex/Grid-like centering, border radius, box shadow,
system text and a `translateX` keyframe animation.

Release observation:

| Stage | Result |
|---|---:|
| Parse + initial style/layout/renderer construction | 5.924 ms |
| 30 frames, render timing excludes PPM disk writes | 492.635 ms |
| Warm render time per frame | 16.421 ms |

Frames 0, 15 and 29 produced three distinct SHA-256 hashes. This establishes useful
in-process frame reuse, but it is not yet a HyperFrames comparison: the measurement
excludes video encoding, audio, disk output and Chromium capture protocol differences.
