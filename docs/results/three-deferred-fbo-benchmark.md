# Native transparent blending into an offscreen RGBA8 framebuffer

This result extends the resident GPU blend target beyond the default canvas. A real
Three.js scene renders twelve transparent Standard PBR cards into an offscreen RGBA8
`WebGLRenderTarget`; the resulting texture is then sampled by a full-screen material into
the default canvas. Both the offscreen blends and the final textured triangle execute on
the RTX 4060 Vulkan backend.

## Workload and protocol

- `fixtures/web/three-blend-target.js`, Three.js 0.160.0 SHA-256 pinned.
- Twelve transparent Standard PBR cards, 24 triangles: eight SourceOver and four additive,
  opacity 0.28-0.64, ambient plus directional light, depth test/write disabled.
- Offscreen RGBA8 texture target 640x360, nearest filtering, no depth or stencil buffer,
  opaque `#14243a` clear. After binding the default framebuffer, a single covering triangle
  samples the target texture and writes the final frame.
- `RW_GPU_FRAGMENTS=1`, `RW_GPU_DEFER_BLEND=1`, no reconcile; CPU arm uses the deterministic
  interpreter. Three fresh-process pairs, three frames at 10 fps, Rust 1.95 release.

## Result

| Metric | Rust CPU | Resident-GPU FBO | Ratio |
|---|---:|---:|---:|
| Three-frame `render_ms`, median | 31,277.549 ms | **1,035.982 ms** | **30.19x** |
| Paired three-frame speedup, median | — | — | **30.22x** |
| Warm frame, median | 10,388.415 ms | **108.580 ms** | **95.68x** |

GPU totals were 1,036.184, 1,035.982 and 1,034.999 ms. First frames took
816.465-820.778 ms for pipeline construction, offscreen contour replay and final present;
later frames took 106.600-109.977 ms. Compared with the default-canvas deferred PBR result
at 94.241 ms warm, the offscreen round trip adds about 14 ms for FBO row conversion, opaque
attachment update and textured presentation. CPU and GPU hashes are stable per arm:
`614ca4cbd0674c3c` and `16dc7fe71ded2a76`.

Raw timing and difference buckets are in
[three-deferred-fbo-benchmark.json](three-deferred-fbo-benchmark.json).

## Correctness boundary

The FBO is bottom-row-first in WebGL storage while native GPU sessions operate top-row-first.
Admission therefore converts the opaque attachment to a top-down seed, runs the same
SourceOver/Additive session and reverses the final bytes when writing the texture back.
Binding another framebuffer flushes before the switch; `readPixels` flushes the bound
target before reading it. The final textured triangle is a single covering triangle so it
remains on the general GPU path without requiring multi-triangle reconciliation.

The full frame is not byte-identical. Of 230,400 pixels, 27,985 differ (12.15%); across
691,200 RGB channels, 34,561 differ with mean absolute difference 0.070880 levels. Maximum
difference is **6 levels**. 11,211 channels exceed one level, 1,774 exceed two, 336 exceed
four, and none exceeds six. This boundary is wider than the default-canvas result (maximum
two levels) because the FBO contents are quantized and sampled through the render-target
texture before presentation. It is recorded separately and not generalized to other
target formats or filters.

## Admission

This slice admits opaque RGBA8 texture color attachments with alpha exactly 255, full
viewport, full color mask, disabled depth/stencil and the existing SourceOver/Additive
equations. Transparent FBO destinations, depth/stencil blends, renderbuffer color
attachments, mixed state and arbitrary factors remain on the CPU path or outside the
verified corpus. `RW_GPU_RECONCILE=1` continues to select the complete CPU compositor.
Token accounting is unchanged.

## Reproduce

```powershell
cargo build --release -p renderweave-web --bin rw-web-three-bench
node scripts/three-paired-benchmark.mjs `
  --name three-transparent-fbo-deferred-blend-v1 `
  --fixture fixtures/web/three-blend-target.js `
  --width 640 --height 360 --frames 3 --fps 10 --runs 3 `
  --gpu-reconcile 0 --gpu-defer 1 `
  --out-dir target/bench/blend-target-deferred-final `
  --adapter "NVIDIA GeForce RTX 4060 Laptop GPU" --backend Vulkan
```
