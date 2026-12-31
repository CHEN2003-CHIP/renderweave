# General WebGL blend equations on the resident GPU path

The native WebGL compositor now supports constant-free RGB/Alpha factor recipes with
separate `ADD`, `SUBTRACT`, `REVERSE_SUBTRACT`, `MIN` and `MAX` equations. This replaces
the previous `FUNC_ADD`-only admission and preset-only state.

## Execution contract

- `GpuBlendState` stores RGB/alpha source and destination factors plus independent RGB
  and alpha operations. `GpuBlendMode::Custom` joins the named presets in the same hashed
  lazy pipeline cache, while presets that normalize back to an existing named tuple keep
  their existing identities.
- WebGL factor codes are parsed directly into `Zero`, `One`, component/alpha,
  one-minus-component/alpha and `SrcAlphaSaturated` factors. Constant-color factors remain
  explicit errors until `blendColor` is implemented.
- `blendEquationSeparate` forwards both operations. GPU `BlendComponent`s map Add,
  Subtract, ReverseSubtract, Min and Max directly to wgpu. The CPU integer evaluator applies
  the same factors, rounds each scaled term, then performs the selected saturated
  operation independently for RGB and alpha. Depth/FBO/contour replay use this same state.
- The legacy TinySkia simple-triangle helpers still reduce unsupported recipes to their
  source-over/additive approximation; shader-linked WebGL programs use the complete
  generic path and benchmarks below exercise that path.

## Paired result: transparent Standard PBR with Subtract RGB and Add Alpha

Workload: `fixtures/web/three-blend-subtract.js`, twelve transparent Standard PBR cards,
24 triangles, 640x360, three frames at 10 fps, three fresh-process release pairs, RTX
4060 Laptop GPU on Vulkan, Rust 1.95. Materials use Three.js `CustomBlending` with
`SubtractEquation`, RGB factors `ONE, ONE`, alpha factors `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`
and `AddEquation` for alpha.

```text
node scripts/three-paired-benchmark.mjs --name three-subtract-blend-gpu-v1 \
  --fixture fixtures/web/three-blend-subtract.js --width 640 --height 360 \
  --frames 3 --fps 10 --runs 3 --gpu-reconcile 0 --gpu-defer 1 \
  --out-dir target/bench/subtract-native \
  --adapter "NVIDIA GeForce RTX 4060 Laptop GPU" --backend Vulkan
```

The GPU arm sets `RW_GPU_FRAGMENTS=1` and `RW_GPU_DEFER_BLEND=1`.

| Metric | Rust CPU | Deferred Rust GPU | Ratio |
|---|---:|---:|---:|
| Three-frame `render_ms`, median | 30,825.643 ms | **980.229 ms** | **31.45x** |
| Paired three-frame speedup, median | — | — | **31.54x** |
| Warm frame, median | 10,261.172 ms | **93.976 ms** | **109.19x** |

CPU samples ranged from 30,542.742 to 30,912.220 ms. GPU totals were tightly grouped at
966.193-983.932 ms; first frames took 780.372-798.191 ms and the six warm frames took
88.976-96.845 ms for twelve draws. Separate smoke runs showed higher cold-pipeline host
variance, so warm and paired distributions are both retained in raw data.

Every CPU frame hashes to `98c5ab8ccc83dfe0`; every GPU frame hashes to
`bcc8d88deccbba16`. Each pair differs in 6,196 of 230,400 pixels (2.69%), mean absolute
RGB difference is 0.009175, maximum channel difference is **1 level**, and no channel
exceeds one level. Raw records are in
[three-subtract-blend-benchmark.json](three-subtract-blend-benchmark.json).

The release GPU suite now passes **14/14**. Its new
`hardware_composite_session_applies_separate_blend_operations` verifies exact bytes for
Subtract, ReverseSubtract, Min and Max. The complete deterministic CPU WebRuntime
headless suite remains 39/39. This stage adds no token claim; semantic-editing token
benefits remain separately measured.
