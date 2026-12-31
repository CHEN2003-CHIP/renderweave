# WebGL constant blend color on the resident GPU path

The native blend engine now supports constant-color factors and the
`CanvasRenderingContext2D`-equivalent WebGL `blendColor` state used by Three.js
`CustomBlending`.

## Execution contract

- `GpuBlendState` carries normalized 8-bit RGBA blend color. `GpuBlendFactor` adds
  `ConstantColor`, `OneMinusConstantColor`, `ConstantAlpha` and
  `OneMinusConstantAlpha`; CPU evaluation uses source/destination components or the
  scalar alpha exactly as WebGL specifies.
- `WebGLRenderingContext.blendColor` clamps finite channels to `[0,1]`, maps non-finite
  channels to zero, and updates the queued recipe. The DOM binding and context method are
  no longer a no-op.
- wgpu's pipeline key normalizes the dynamic blend color to zero, so changing color does
  not compile a new pipeline. Each render pass sets the actual blend constant. Color
  factors read RGB from the constant; alpha factors read alpha.
- wgpu exposes one `Constant` factor but not distinct constant-color/constant-alpha
  factors on RGB. A recipe using only constant-alpha factors on RGB derives a gray
  constant vector `[alpha,alpha,alpha,alpha]`; alpha equations still see real alpha.
  Recipes mixing constant-color and constant-alpha factors in the RGB component are
  rejected explicitly because one hardware constant cannot represent both. This is a
  documented hardware mapping boundary, not silent misrendering.

## Paired result: constant-color Standard PBR

Workload: `fixtures/web/three-blend-constant.js`, twelve transparent Standard PBR cards,
24 triangles, 640x360, three frames at 10 fps, three fresh-process release pairs, RTX
4060 Laptop GPU on Vulkan, Rust 1.95. Materials use Three.js `CustomBlending` with RGB
factors `CONSTANT_COLOR, ONE_MINUS_CONSTANT_COLOR`, alpha factors
`SRC_ALPHA, ONE_MINUS_SRC_ALPHA`, and `blendColor = (0.5, 0.25, 0.75)`.

```text
node scripts/three-paired-benchmark.mjs --name three-constant-blend-gpu-v1 \
  --fixture fixtures/web/three-blend-constant.js --width 640 --height 360 \
  --frames 3 --fps 10 --runs 3 --gpu-reconcile 0 --gpu-defer 1 \
  --out-dir target/bench/constant-native \
  --adapter "NVIDIA GeForce RTX 4060 Laptop GPU" --backend Vulkan
```

| Metric | Rust CPU | Deferred Rust GPU | Ratio |
|---|---:|---:|---:|
| Three-frame `render_ms`, median | 30,794.661 ms | **974.676 ms** | **31.59x** |
| Paired three-frame speedup, median | — | — | **31.59x** |
| Warm frame, median | 10,313.764 ms | **93.858 ms** | **109.89x** |

CPU samples were 30,620.254-31,337.248 ms. GPU totals were 964.878-1,037.297 ms;
first frames took 780.275-850.562 ms and warm frames 90.171-94.653 ms for twelve draws.

Every CPU frame hashes to `373bfd5076cda2d8`; every GPU frame hashes to
`14d9d26ce2a90b81`. Each pair differs in 39,726 of 230,400 pixels (17.24%), mean absolute
RGB difference is 0.061639, maximum channel difference is **4 levels**, 275 channels
exceed one level and no channel exceeds four. This is wider than Add-only source-over:
twelve hardware constant multiplies accumulate bounded rounding before the final RGBA8
readback while the CPU follows its independent integer oracle. Raw records are in
[three-constant-blend-benchmark.json](three-constant-blend-benchmark.json).

The release GPU suite passes **15/15**. The new
`hardware_composite_session_applies_constant_blend_color_factors` checks exact bytes for
constant RGB with one-minus destination weighting and for constant-alpha RGB derivation.
The deterministic CPU WebRuntime suite remains 39/39. No new token claim follows from
this renderer stage.
