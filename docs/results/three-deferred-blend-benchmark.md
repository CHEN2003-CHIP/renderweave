# Resident GPU target for batched WebGL transparency

> Historical boundary: this report records the depth/stencil-free state measured when the
> deferred path was introduced. Later depth, mask, blend and stencil extensions are
> tracked in the [industrialization scorecard](../industrialization-scorecard.md).

This report covers the opt-in `RW_GPU_DEFER_BLEND=1` path. It keeps one normalized RGBA8
GPU target resident across consecutive native-transparent WebGL draws, uploads the
existing canvas once, encodes every draw immediately in order, then submits and reads back
once when a result is observed. CPU contour coordination is deferred and replayed without
using the intermediate GPU frames.

## Why this path exists

The per-draw native path measured about 192.342 ms per warm 640x360 transparent-PBR frame
after target reuse. Each of twelve meshes still paid a full-frame upload, submit/wait,
readback and decode. Pipeline caching removed cold compilation for later documents but did
not remove this per-draw transport. The resident session removes repeated synchronization
while preserving the stable per-draw path as the default.

## Execution contract

- `GpuCompositeSession::new` uploads the initial premultiplied RGBA8 canvas into one RGBA8
  color target and creates one command encoder. Subsequent draws use `LoadOp::Load`.
- Each `push` binds the Program's current uniform and texture snapshot immediately. It
  encodes vertex buffers, shader resources, native SourceOver/Additive pipeline, optional
  hardware scissor and one draw into the same target without submitting.
- `finish` copies the final color/depth target once, submits once, maps once and decodes once.
- Program modules/uniforms and sampled texture bytes are captured for each queued draw, so
  later JavaScript uniform uploads, texture edits or program deletion cannot alter replay.
- A pending batch is flushed before the canvas snapshot, `readPixels`, `clear`, framebuffer
  bind, or draw whose WebGL state is not native-blend eligible. A draw-level GPU admission
  failure flushes prior draws before the current draw falls back to CPU.

Native GPU blending cannot expose a sparse coverage mask after loading an existing target.
The Web layer therefore records a 0.05-pixel contour-candidate union. For each pixel when
it first enters that union, CPU replay starts from the original destination and applies all
queued draws in submission order through the end of the batch, including later interior
coverage. This full-suffix rule fixed an intermediate version that stopped at the first
contour draw and incorrectly overwrote pixels subsequently painted by later meshes. Only
union pixels replace the hardware result; all other pixels remain GPU-computed.

## Paired result: transparent Standard PBR

Workload: `fixtures/web/three-blend.js`, twelve transparent Standard PBR cards, 24
triangles, 640x360, three frames at 10 fps, three fresh-process pairs, RTX 4060 Laptop GPU
on Vulkan, Rust 1.95 release.

| Metric | Rust CPU | Deferred Rust GPU | Ratio |
|---|---:|---:|---:|
| Three-frame `render_ms`, median | 30,488.768 ms | **957.724 ms** | **31.83x** |
| Paired three-frame speedup, median | — | — | **31.71x** |
| Warm frame, median | 10,212.874 ms | **94.241 ms** | **108.37x** |

GPU totals were tightly grouped at 954.470-986.143 ms. First frames took
771.291-791.173 ms, including base/blend pipeline construction and full contour replay;
later frames took 89.422-99.115 ms for all twelve draws. Compared with the separately
captured per-draw target-reuse GPU arm (1,306.414 ms total and 192.342 ms warm median),
deferred submission reduces absolute GPU work by about 1.36x overall and 2.04x per warm
frame. CPU load differed between captures, so the CPU/GPU ratio is reported separately and
not attributed solely to batching.

The final frame is deterministic but not byte-identical to CPU. CPU hash is
`0eb2da5c619245f4`, deferred GPU hash is `96179778aa79bb5b`. Across all three pairs,
32,153 of 230,400 pixels differ (13.96%); 35,632 of 691,200 RGB channels differ, mean
absolute difference is 0.051602 levels, maximum difference is **2 levels**, only 35
channels exceed one level, and none exceeds two. Raw timing and difference buckets are in
[three-deferred-blend-benchmark.json](three-deferred-blend-benchmark.json).

## Paired result: basic material and cold-start boundary

The 160x90, 15-frame, three-pair basic-material arm uses the same twelve-card topology:

| Metric | Rust CPU | Deferred Rust GPU | Result |
|---|---:|---:|---:|
| Warm frame, median | 22.455 ms | **7.487 ms** | **3.00x faster GPU** |
| Total render, median | **365.828 ms** | 819.459 ms | GPU 2.24x slower |

The GPU first frame was 684.946-781.213 ms, dominated by lazy pipeline construction.
After that, the batch server warm frame is about 2.38x faster than the earlier per-draw
target-reuse result of 17.822 ms. This confirms batching substantially improves steady
state, but does not replace process-local pipeline cache for short first jobs.

Final pixels differ in 2,173 of 14,400 pixels (15.09%) and 2,731 RGB channels, all by at
most one level; mean absolute RGB difference is 0.063218. Raw results are in
[three-deferred-basic-benchmark.json](three-deferred-basic-benchmark.json).

## Admission and remaining gates

Deferred execution is explicit because it changes CPU replay cost and holds snapshots for
the current batch. It currently admits only the existing opaque default-canvas,
SourceOver/Additive, depth/stencil-free, full-color-mask path. Offscreen FBO blending,
depth/stencil blends, arbitrary factors, multiple resident framebuffers, asynchronous
overlap and dedicated VRAM accounting remain open. The stable per-draw path remains
available by omitting `RW_GPU_DEFER_BLEND`, and `RW_GPU_RECONCILE=1` still selects the full
CPU compositor. Token accounting is unchanged.

## Reproduce

```powershell
cargo build --release -p renderweave-web --bin rw-web-three-bench
node scripts/three-paired-benchmark.mjs `
  --name three-transparent-pbr-deferred-blend-v1 `
  --fixture fixtures/web/three-blend.js `
  --width 640 --height 360 --frames 3 --fps 10 --runs 3 `
  --gpu-reconcile 0 --gpu-defer 1 `
  --out-dir target/bench/blend-gpu-deferred-final `
  --adapter "NVIDIA GeForce RTX 4060 Laptop GPU" --backend Vulkan
```

Use `fixtures/web/three-blend-basic.js --width 160 --height 90 --frames 15` for the
basic-material arm.
