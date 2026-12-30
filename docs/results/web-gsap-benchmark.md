# GSAP Web Runtime vs Chrome capture benchmark

Measured 2026-12-30 on the same Windows x86-64 workstation. This benchmark answers a
narrow question: for one ordinary HTML/CSS page animated by unmodified GSAP 3.15.0, how
does the Rust Blitz/Vello path compare with Chrome's warm headless capture path? It is
not presented as a general HyperFrames speed-up.

## Shared workload

- `fixtures/web/gsap-bench.html`: 1280x720 dark stage, rounded card, border, shadow,
  four text styles, orb, two progress bars and badge; explicit Arial avoids generic-font
  fallback differences between systems.
- `fixtures/web/gsap-scene.js`: unmodified GSAP timeline with card `x/y/rotation/opacity`,
  orb `x/y/scale`, both bars' `scaleX`, badge `y/opacity` and `back.out` easing.
- 30 frames at 10 fps (3 seconds). Both implementations sample the same absolute times.
- GSAP 3.15.0 is the SHA-256-verified distribution described in `docs/script-runtime.md`.
- Rust: release `rw-web-gsap-bench`, Blitz 0.3.0-beta.6, Stylo/Taffy/Parley, Vello CPU
  0.4 through AnyRender 0.19, QuickJS-NG through RQuickJS 0.15.
- Chrome: installed Chrome 159, `--headless=new --disable-gpu`, fresh profile, CDP
  `Runtime.evaluate` plus `Page.captureScreenshot(format=png, optimizeForSpeed=true)`.

Documents, selectors and the timeline authoring function are shared. The entry bootstrap
differs only because the Rust runtime receives scripts through its host while Chrome
loads the same scripts from generated `<script>` tags.

## Three warm trials

Rust values are milliseconds from the release probe. Chrome values are milliseconds from
the CDP driver. Each row is a separate fresh process/browser; OS file caches and the
toolchain build cache were warm.

| Implementation | Trial | Init | 30 frames | Peak working set |
|---|---:|---:|---:|---:|
| Rust + Blitz + Vello CPU | 1 | 20.11 ms | 697.11 ms | 130.95 MB |
| Rust + Blitz + Vello CPU | 2 | 16.23 ms | 701.43 ms | 131.00 MB |
| Rust + Blitz + Vello CPU | 3 | 16.80 ms | 697.15 ms | 130.89 MB |
| Chrome 159 + CDP PNG capture | 1 | 51.04 ms | 1490.35 ms | 559.20 MB |
| Chrome 159 + CDP PNG capture | 2 | 50.99 ms | 1503.12 ms | 555.40 MB |
| Chrome 159 + CDP PNG capture | 3 | 51.51 ms | 1505.13 ms | 548.80 MB |

| Median comparison | Rust | Chrome | Ratio |
|---|---:|---:|---:|
| Initialization | 16.80 ms | 51.04 ms | **3.04x faster** |
| 30-frame loop | 697.15 ms | 1503.12 ms | **2.16x faster** |
| Init + frame loop | 713.95 ms | 1554.16 ms | **2.18x faster** |
| Peak working set | 130.95 MB | 555.40 MB | **4.24x lower** |

The frame loop reduces wall time by about 53%; peak working set is about 76% lower on
this page. All three Rust processes produced 30 distinct frames and the same FNV-1a
64-bit pixel hash `f54113da2a635a15`. All three Chrome processes produced 30 screenshots.

## Visual agreement

Decoding the Rust PPM sequence and Chrome PNG sequence with FFmpeg 9.1 `ssim` and `psnr`
gave:

- SSIM All **0.992999** (R 0.992416, G 0.993218, B 0.993364).
- Average PSNR **34.26 dB**, minimum **32.80 dB**.

Visual inspection confirms matching placement, rotation, card shadow, orb, both animated
bars, badge and text line breaks. Residual differences are concentrated in glyph raster
edges, antialiasing, gradients/box-shadow blur and subpixel color conversion. This is a
strong result on the fixture, not a claim of pixel identity or complete CSS conformance.

## What the numbers include and exclude

The Rust `Init` includes HTML/CSS parsing, first style/layout, GSAP and scene JS loading,
and timeline construction. Its loop includes each JS seek, incremental style/layout,
Vello CPU rasterization and a bitmap snapshot. It excludes PPM disk writes, video
encoding and container muxing; those happen after the timed loop.

Chrome `Init` includes navigation, parsing and GSAP initialization through the page-ready
probe. Its loop includes JS seek, browser paint and CDP PNG encoding/transfer. Those
capture costs are part of Chrome's real headless-to-file path, but differ from Rust's
in-memory RGBA output. Chrome working set is the peak sampled sum of its reachable
process tree (browser, renderer, GPU/utility processes) through Windows CIM; Rust is the
peak `PeakWorkingSet64` of one process. The accounting boundaries are different, so the
memory result is an order-of-magnitude workflow observation.

This is not yet the HyperFrames CLI gate. HyperFrames adds Node startup, project
compilation, its composition contract, browser control and video encoding. Its old
explicit-subset comparison remains in `docs/results/hyperframes-baseline.md`. A fair
HyperFrames project must render the same unmodified fixture before a whole-tool speed
claim is made.

## Reproduce

```bash
cargo build --release -p renderweave-web --bin rw-web-gsap-bench
target/release/rw-web-gsap-bench \
  fixtures/web/gsap-bench.html target/e2e/gsap.min.js fixtures/web/gsap-scene.js \
  1280 720 30 10 target/bench/rust-gsap

node scripts/chrome-gsap-bench.mjs \
  --chrome "<path-to-chrome>" --html fixtures/web/gsap-bench.html \
  --gsap target/e2e/gsap.min.js --scene fixtures/web/gsap-scene.js \
  --width 1280 --height 720 --frames 30 --fps 10 --out-dir target/bench/chrome-gsap
```

`scripts/chrome-gsap-bench.mjs` uses only Node 24 built-ins and reports peak process-tree
working set on Windows. The Rust result includes per-frame timings and a pixel hash.
