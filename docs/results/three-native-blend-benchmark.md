# Native WebGL blending and reusable targets on transparent Three.js scenes

This report records the first multi-triangle transparent WebGL scene whose interior
pixels are shaded and blended inside RenderWeave's Rust GPU backend. It extends the
hardware path beyond opaque depth-tested shadows to the normal and additive blending
states used by real Three.js materials.

## Environment and workload

- Windows x86-64, Rust 1.95 release, Node.js 24.10.0.
- NVIDIA GeForce RTX 4060 Laptop GPU, Vulkan discrete adapter.
- SHA-256-pinned Three.js 0.160.0
  (`76dea8151bc9352aef3528b4262e249b2604f62543828328db978d060d61a495`).
- `fixtures/web/three-blend.js`: twelve transparent `MeshStandardMaterial` cards, 24
  triangles, roughness 0.38, metalness 0.18, ambient plus directional lighting. Eight
  cards use normal alpha blending and four use additive blending. Opacity cycles through
  0.28, 0.40, 0.52 and 0.64. Depth test and depth writes are disabled, the destination
  is the default opaque WebGL canvas, scissor is off and all four color channels writable.
- 640x360, three frames at 10 fps, three fresh-process CPU/GPU pairs. The CPU arm uses
  the default deterministic interpreter. The GPU arm sets `RW_GPU_FRAGMENTS=1` and leaves
  `RW_GPU_RECONCILE` unset so native blending is admitted.

`render_ms` sums three in-process `render_at_time` calls and excludes process startup,
document construction and PPM output. Every later frame across all three pairs defines
the warm-frame sample. Complete samples, hashes and channel-difference buckets are in
[three-native-blend-benchmark.json](three-native-blend-benchmark.json).

## Result

| Metric | Rust CPU | Rust native GPU blend | Ratio |
|---|---:|---:|---:|
| Three-frame `render_ms`, median | 40,708.601 ms | **1,306.414 ms** | **31.16x** |
| Paired three-frame speedup, median | — | — | **31.25x** |
| Warm frame, median | 14,870.444 ms | **192.342 ms** | **77.31x** |

The CPU arm showed substantial external host load: total render samples were
40,533.844, 40,708.601 and 40,821.146 ms. All samples are retained. The GPU arm stayed
tightly grouped at 1,286.599, 1,306.414 and 1,310.398 ms. Its first frame took
903.710-923.754 ms to construct the base and lazy blend pipelines; subsequent frames
took 191.193-195.943 ms for all twelve draws, including RGBA8 upload/readback and edge
coordination. Observed paired speedups range from 31.25x to 31.64x; the table reports
the median rather than the best case. An earlier run under lower CPU load measured
34,293.760 ms CPU and roughly the same 192.9-205.1 ms GPU warm work; the larger ratio
here follows the slower CPU baseline and is not attributed to target reuse.

This is a workload-specific gain, not a claim that every native-blended job is faster.
The paired [simple-material result](three-native-blend-basic-benchmark.json) uses the
same twelve-card topology at 160x90/15 frames. Three fresh-process pairs measured CPU
374.009 ms total versus GPU 983.046 ms, so the short job is 2.63x **slower** on GPU because
its first frame spends 707.674-744.430 ms constructing pipelines. Once warm, GPU median
frame time was 17.822 ms versus CPU 22.417 ms, a 1.26x GPU render advantage. Target reuse
reduced the previously observed simple-material warm time near 20.4-20.9 ms to
15.8-17.9 ms in the direct probe. PBR wins overall because GPU removes expensive BRDF
evaluation; simple material only wins in steady state after compilation is amortized.

## Renderer changes

1. `GpuPipeline` lazily constructs SourceOver and Additive render pipelines only when a
   blended draw reaches the GPU backend. Opaque programs do not pay the additional
   startup cost. SourceOver uses `SRC_ALPHA / ONE_MINUS_SRC_ALPHA` for color and
   `ONE / ONE_MINUS_SRC_ALPHA` for alpha. Additive uses `SRC_ALPHA / ONE` for color and
   `ONE / ONE` for alpha.
2. Native compositing creates a normalized RGBA8 render attachment, seeds it with the
   existing premultiplied canvas bytes, loads it instead of clearing to NaN, applies the
   selected hardware blend state and reads the complete frame back. Using RGBA8 rather
   than the RGBA16F opaque prototype quantizes each blended operation at browser width,
   halves color transfer size and reduced measured difference in this workload.
3. Hardware scissor is applied in top-left target coordinates. Only opaque default
   targets, disabled depth/stencil, full color masks and the two supported blend equations
   are admitted. Framebuffers, partial masks, depth/stencil blends and other factors use
   the deterministic CPU path.
4. `GpuCompositor` retains the `GpuBatch` RGBA8 color/depth target allocation across
   sequential draws on a canvas. Each draw still seeds the full existing destination,
   submits synchronously, returns a complete frame and runs CPU edge coordination; this
   is target reuse rather than deferred batching. Resizing drops the compositor. A PBR
   probe kept identical pixel hashes and roughly unchanged warm time, while the simple
   material probe improved its steady-state GPU frame cost.
5. A 0.05-pixel edge band is recomputed by the CPU after the GPU draw. It replays only
   candidate contour pixels in triangle submission order with the same integer
   premultiplication, saving the hardware result for the entire interior. A one-pixel
   band removed the outliers but doubled warm cost; 0.05 pixels retains the same observed
   maximum difference while keeping PBR GPU warm time near 192 ms.
6. WebGL `blendFuncSeparate` now recognizes the exact factor tuples emitted by Three.js
   for NormalBlending and AdditiveBlending. It records the same internal equations used
   by CPU compositing and the native pipelines; unsupported tuples still raise
   `INVALID_ENUM` instead of being silently approximated.

## Correctness boundary

Both arms are deterministic across fresh processes: every CPU final frame hashes to
`0eb2da5c619245f4`, every final GPU frame hashes to `d6e65bc6d3ad4931`, and all three
GPU pairs produce identical difference counts.

The final frames are not byte-identical. Of 230,400 pixels, 32,253 differ (14.00%), most
by one channel level. Across 691,200 RGB channels, 35,748 differ, mean absolute difference
is 0.051769 levels, and maximum difference is **2 levels**. Only 35 channels exceed one
level; none exceeds two. The earlier uncoordinated RGBA8 prototype reached a maximum of
121 on five contour channels. The narrow CPU edge coordinator removes those coverage
outliers, but RGBA8 hardware fixed-point blending and CPU integer premultiplication can
still round differently by one or two levels inside translucent overlaps.

The basic-material 160x90 pairs are tighter at one-level rounding: 2,199 of 14,400 pixels
differ (15.27%), 2,759 channels differ, mean absolute RGB difference is 0.063866 levels,
and maximum difference is one level. CPU final hash `6f911fe267c4802e` and GPU final hash
`47f583fa3ce72eb1` are stable across all three fresh processes.

Setting `RW_GPU_RECONCILE=1` disables this native blend branch and retains the complete
CPU compositor as the deterministic fallback; it does not provide the 31.16x native
blend speed claim. No general pixel-identity claim is made for the fast native branch.

The separately recorded token advantages are unaffected: they come from semantic scene
patches and structured MCP calls. This rendering change adds substantial render work to
the verified boundary but no new model-token measurement.

## Reproduce

```powershell
cargo build --release -p renderweave-web --bin rw-web-three-bench
node scripts/three-paired-benchmark.mjs `
  --name three-transparent-pbr-webgl-blend-v1 `
  --fixture fixtures/web/three-blend.js `
  --width 640 --height 360 --frames 3 --fps 10 --runs 3 `
  --gpu-reconcile 0 --out-dir target/bench/blend-gpu-reuse-final `
  --adapter "NVIDIA GeForce RTX 4060 Laptop GPU" --backend Vulkan
```

`scripts/shadow-benchmark.mjs` remains a compatibility entry point for the earlier
reconciled shadow command; both use the same paired harness.
