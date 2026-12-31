# Depth-aware resident GPU compositing into offscreen targets

This result extends the opt-in deferred WebGL blend session from the default canvas to
RGBA8 texture framebuffers with `DEPTH_COMPONENT16` renderbuffer attachments. It covers
real `WebGLRenderTarget` workflows that keep depth testing and depth writes enabled.

## Execution contract

- A framebuffer color attachment is still converted from WebGL bottom-first storage to
  the top-row-first RGBA8 seed consumed by the GPU session. Final RGBA8 color is reversed
  back into attachment storage after the batch.
- When an attached depth renderbuffer is present, its bottom-first `f32` rows are reversed
  into a top-row-first seed for `GpuCompositeSession::new_with_depth`. The seed length,
  attachment dimensions and default-canvas depth length are checked before admission.
- Each draw snapshots the active comparison function and `depthMask`. A framebuffer with
  no depth attachment follows WebGL's effective behavior: depth comparison and writes are
  ignored even if `DEPTH_TEST` remains enabled.
- After one submit and readback, color and depth are written back independently. Depth
  rows are reversed again before replacing the renderbuffer contents, so a later CPU
  fallback draw observes the depths written by the GPU batch.
- The path remains explicit under `RW_GPU_DEFER_BLEND=1`. Stencil attachments, depth
  textures, other renderbuffer formats, partial color masks and asynchronous submission
  remain on the deterministic CPU path.

## Paired result: transparent Standard PBR into a depth-enabled RenderTarget

Workload: `fixtures/web/three-blend-target-depth.js`, twelve transparent Standard PBR
cards rendered into a 640x360 RGBA8 RenderTarget with `depthBuffer: true`,
`depthTest: true`, `depthWrite: true` and no stencil, then sampled to the default canvas.
Protocol: three frames at 10 fps, three fresh-process release pairs, RTX 4060 Laptop GPU
on Vulkan, Rust 1.95.

Command:

```text
node scripts/three-paired-benchmark.mjs --name three-depth-fbo-gpu-v1 \
  --fixture fixtures/web/three-blend-target-depth.js --width 640 --height 360 \
  --frames 3 --fps 10 --runs 3 --gpu-reconcile 0 --gpu-defer 1 \
  --out-dir target/bench/depth-fbo \
  --adapter "NVIDIA GeForce RTX 4060 Laptop GPU" --backend Vulkan
```

The GPU arm sets `RW_GPU_FRAGMENTS=1` and `RW_GPU_DEFER_BLEND=1`.

| Metric | Rust CPU | Deferred Rust GPU | Ratio |
|---|---:|---:|---:|
| Three-frame `render_ms`, median | 31,757.107 ms | **1,059.729 ms** | **29.97x** |
| Paired three-frame speedup, median | — | — | **29.92x** |
| Warm frame, median | 10,574.704 ms | **101.625 ms** | **104.06x** |

CPU totals were 31,708.119-31,822.311 ms. GPU totals were 1,031.588-1,074.693 ms;
first frames took 835.490-870.479 ms, including lazy pipeline creation and contour replay.
All six measured warm GPU frames took 97.100-102.331 ms for twelve material draws plus
RenderTarget presentation. These figures apply to the expensive software PBR shader;
short basic-material jobs can still lose to cold compilation.

Every CPU final frame hashes to `c40908d818f63603`; every GPU frame hashes to
`99c3a9e1c7675c18`. Across all pairs, 24,234 of 230,400 pixels differ (10.52%), mean
absolute RGB channel difference is 0.069327, maximum difference is **6 levels**, 345
channels exceed four levels and none exceeds sixteen. This matches the earlier observed
boundary for RGBA8 RenderTarget quantization plus nearest texture presentation and is not
a byte-identity claim. Raw records are in
[three-depth-fbo-benchmark.json](three-depth-fbo-benchmark.json).

## GPU-write to CPU-continuation conformance probe

Color agreement alone does not prove that depth rows were written back correctly. The
shared WebGL probe `fixtures/web/webgl-fbo-depth-continuation.js` performs two deferred
transparent draws that write different depths into top and bottom FBO regions. It then
disables blending and submits a nearer opaque draw through the CPU path. That draw must be
rejected where the top region stored a nearer depth and accepted where the bottom region
stored a farther depth. The page reads the FBO with `readPixels` and throws unless those
two colors match the required semantics; this assertion runs in both CPU and GPU arms
and is also included by the Rust headless regression
`webgl_fbo_deferred_depth_writeback_continues_on_cpu_path`.

At 64x64 and two frames, the release CPU arm measured 24.636 ms total and 12.100 ms warm;
the GPU arm measured 702.466 ms total and 11.202 ms warm. Cold pipeline construction makes
the tiny GPU job slower overall, while its warm frame is 1.08x faster. Final frame hashes
are identical (`d37b9e54c7ed0490`), with zero differing pixels. Raw data is in
[webgl-fbo-depth-continuation.json](webgl-fbo-depth-continuation.json). No token claim is
derived from this renderer work.
