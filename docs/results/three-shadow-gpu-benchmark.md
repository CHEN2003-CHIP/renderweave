# Directional shadow: paired Rust CPU/GPU result

This report records the first real Three.js scene whose offscreen shadow-map pass and
textured receiver both execute through RenderWeave's Rust GPU backend. It is a paired
backend result on one fixture, not a general shadow or HyperFrames compatibility claim.

## Environment and workload

- Windows x86-64, Rust 1.95 release, Node.js 24.10.0.
- NVIDIA GeForce RTX 4060 Laptop GPU, Vulkan discrete adapter.
- SHA-256-pinned Three.js 0.160.0 (`76dea8151bc9352aef3528b4262e249b2604f62543828328db978d060d61a495`).
- `fixtures/web/three-shadow.js`: one 64x64 directional PCF map, a Lambert receiver,
  a double-sided white caster and a moving light-space shadow projection.
- 640x360, three frames at 10 fps, three fresh-process CPU/GPU pairs. The GPU arm sets
  `RW_GPU_FRAGMENTS=1` and `RW_GPU_RECONCILE=1`; the CPU arm leaves both unset.

`render_ms` is the sum of three in-process `render_at_time` calls. It excludes process
startup, document construction and PPM output. The first frame includes lazy pipeline
construction; warm-frame medians use every later frame across all three pairs. Complete
per-frame samples and generated frame differences are in
[three-shadow-gpu-benchmark.json](three-shadow-gpu-benchmark.json).

## Render result

| Metric | Rust CPU | Rust GPU+reconcile | Ratio |
|---|---:|---:|---:|
| Three-frame `render_ms`, median | 37,145.253 ms | **761.969 ms** | **48.75x** |
| Paired three-frame speedup, median | — | — | **49.03x** |
| Warm frame, median | 12,308.124 ms | **18.100 ms** | **680.03x** |

The CPU samples were 55,535.978, 37,145.253 and 36,805.386 ms. The first is a visible
outlier with a slower initialization and first frame; the table keeps it in the raw data
and reports the median. GPU samples were tightly grouped at 761.969, 757.664 and
769.602 ms. About 720 ms of each GPU run is first-use pipeline construction; subsequent
frames are 17.87-18.74 ms including full-frame readback and coverage reconciliation.

The GPU path is also stable across fresh processes: every CPU run ends in
`5323fdb0ab11f27f` and every GPU run ends in `135beb46011562a3` under the bench's FNV
frame hash. The hashes differ because the paths are not byte-identical: the complete
final GPU frame differs from CPU in 76,672 of 230,400 pixels (33.28%). Every differing
pixel changes by at most one 8-bit channel level, only one channel differs per pixel,
and mean absolute difference over all RGB channels is 0.110926 levels. This is measured
one-level rounding at full scene output, not equality and not a claimed SSIM value.

## What changed in the renderer

1. Offscreen render targets now pass through the same hardware fragment backend when
   their WebGL state is admitted. Hardware color and depth are copied back into the Rust
   framebuffer, preserving the texture for the later receiver draw.
2. Multi-triangle opaque full-viewport draws can use the hardware pipeline with culling
   and a depth-tested `LessEqual` pipeline. The CPU coverage coordinator reconciles
   only measured edge differences before exposing the frame.
3. The GPU clone of the Naga fragment module normalizes uniform-address-space layout.
   The real Three.js screen had a 24-byte struct-array stride; WebGPU requires a
   32-byte aligned stride for that array. Reflection offsets and uploaded bytes use the
   same normalized layout, and later structure members are realigned. The CPU
   interpreter keeps its original layout.
4. GPU-copy interpolation defaults now explicitly match the center sampling emitted by
   the generated vertex WGSL module.

`RW_GPU_TRACE=1` on the conformance test shows successful hardware compilation and
execution for all three draws in this frame: the 64x64 offscreen depth-map pass, the
textured Lambert receiver and the projected caster. The existing pixel gate requiring
shadowed region, lit receiver and visible caster passes. All 12 real Three.js gates and
all 31 WebRuntime headless tests pass with GPU+reconcile enabled at the time of writing
(the shadow report itself was captured when the suite contained 30).

## Boundary

Hardware admission remains explicit and conservative. Multi-triangle offscreen draws
require reconciliation, a full viewport, no blend or stencil, and either disabled depth
or `LessEqual`; unsupported state falls back to the deterministic CPU compositor.
Point/spot/VSM/cascade shadows, native comparison samplers and general mixed-state
offscreen batches remain open.

This result proves a large backend speed gain for the pinned directional-shadow
workload. It does not yet compare equal full-frame output against Chrome or HyperFrames,
does not make the Web Runtime the default CLI/MCP renderer and does not change token
accounting. The separately measured token benefits remain the native semantic patch and
structured MCP edit paths recorded in the README and trial reports.

## Reproduce

Build the release benchmark once, then let the harness run alternating paired arms,
retain every frame and write the raw JSON:

```powershell
cargo build --release -p renderweave-web --bin rw-web-three-bench
node scripts/shadow-benchmark.mjs `
  --width 640 --height 360 --frames 3 --fps 10 --runs 3 `
  --out-dir target/bench/shadow-gpu-final `
  --adapter "NVIDIA GeForce RTX 4060 Laptop GPU" --backend Vulkan
```

For the state-level conformance trace:

```powershell
$env:RW_THREE_PATH = (Resolve-Path 'target/e2e/three/package/build/three.module.js').Path
$env:RW_GPU_FRAGMENTS = '1'
$env:RW_GPU_RECONCILE = '1'
$env:RW_GPU_TRACE = '1'
cargo test -p renderweave-web --release --test three `
  three_renderer_draws_directional_shadow_map -- --ignored --nocapture
```
