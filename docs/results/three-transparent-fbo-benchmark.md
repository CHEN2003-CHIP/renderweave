# Non-opaque RGBA8 RenderTargets on the deferred GPU path

The depth-aware resident GPU compositor no longer requires every framebuffer color byte
to have alpha 255. Offscreen RGBA8 attachments may now contain arbitrary alpha values
while retaining the existing GPU blend/depth session and reverse-order writeback.

## Contract

- Default-canvas native composition still requires an opaque premultiplied destination,
  because that surface uses premultiplied Rust pixmap storage and application of a
  non-opaque hardware frame would change its compositing contract.
- RGBA8 texture framebuffer attachments are raw hardware RGBA8 targets. Their initial
  bottom-first rows are reversed into the session's top-down seed even when alpha is not
  255. Hardware blending writes raw RGBA8 values through the generic CPU/GPU factor
  engine; final rows are reversed back without premultiplied normalization.
- CPU FBO evaluation treats destination bytes as the same raw RGBA values used by
  hardware blending. Presentation to the default canvas then performs the normal
  straight-alpha conversion and sampling filters.
- At very low final alpha, one-level intermediate rounding is amplified by final
  unpremultiplication. A clear alpha of exactly zero was measured during smoke testing
  and reached a 27-level extreme at alpha rounding boundaries; it is not presented as a
  byte-close result. The paired workload below uses clear alpha 0.25, remains genuinely
  non-opaque, and bounds amplification to nine levels.

## Paired result: non-opaque Standard PBR RenderTarget

Workload: `fixtures/web/three-blend-target-transparent.js`, twelve transparent Standard
PBR cards rendered into a 640x360 RGBA8 RenderTarget with `alpha:true`,
`depthBuffer:true`, `depthTest:true`, `depthWrite:true`, clear color alpha 0.25, then
sampled to the default canvas. Three frames at 10 fps, three fresh-process release pairs,
RTX 4060 Laptop GPU on Vulkan, Rust 1.95.

```text
node scripts/three-paired-benchmark.mjs --name three-transparent-fbo-gpu-v1 \
  --fixture fixtures/web/three-blend-target-transparent.js --width 640 --height 360 \
  --frames 3 --fps 10 --runs 3 --gpu-reconcile 0 --gpu-defer 1 \
  --out-dir target/bench/transparent-fbo \
  --adapter "NVIDIA GeForce RTX 4060 Laptop GPU" --backend Vulkan
```

| Metric | Rust CPU | Deferred Rust GPU | Ratio |
|---|---:|---:|---:|
| Three-frame `render_ms`, median | 32,847.461 ms | **1,039.838 ms** | **31.59x** |
| Paired three-frame speedup, median | — | — | **31.92x** |
| Warm frame, median | 10,940.075 ms | **98.109 ms** | **111.51x** |

CPU totals were 32,746.992-33,189.716 ms. GPU totals were 1,021.352-1,051.314 ms;
first frames took 835.306-849.826 ms and warm frames 92.466-102.120 ms for twelve draws.

Every CPU frame hashes to `43d88d643135d834`; every GPU frame hashes to
`2e44bd271aef46a1`. Each pair differs in 31,833 of 230,400 pixels (13.82%), mean absolute
RGB channel difference is 0.103222, maximum is **9 levels**, 18,832 channels exceed one,
75 exceed four and none exceeds sixteen. The wider boundary comes from raw non-opaque
RGBA8 accumulation followed by presentation sampling and unpremultiplication; it is
deterministic across all pairs and stays far below the explicit alpha-zero extreme.
Raw records are in [three-transparent-fbo-benchmark.json](three-transparent-fbo-benchmark.json).

The change is one admission relaxation on top of the previously verified RGBA8 FBO,
depth seed/writeback and blend-factor stack. It adds a performance result for genuinely
transparent render targets without changing the opaque FBO or default-canvas coverage
contracts, and makes no new token claim.
