# Fixed-function WebGL blending beyond source-over

This slice replaces the native compositor's two-boolean blend model with explicit
fixed-function factors. It adds Screen and the premultiplied, multiplicative and
subtractive forms emitted by Three.js while retaining the same resident GPU session,
CPU oracle and contour coordinator.

## Execution contract

- The DOM bridge forwards all four RGB/alpha source and destination factors. It no longer
  infers alpha behavior from only the RGB factors or restricts calls to two presets.
- Admitted `FUNC_ADD` states are straight and premultiplied SourceOver/Additive,
  Multiply and premultiplied Multiply, Screen, and Subtractive. The last three follow
  Three.js r160's `blendFunc`/`blendFuncSeparate` tuples. Screen uses
  `ONE, ONE_MINUS_SRC_COLOR` for RGB and `ONE, ONE_MINUS_SRC_ALPHA` for alpha.
- `GpuBlendMode::factors` exposes the source/destination factors used by both backends.
  wgpu maps them directly to its color and alpha `BlendComponent`s and lazily caches each
  mode. The CPU path evaluates the same factors in integer 8-bit arithmetic and saturates
  at each channel, including the factor-specific alpha equation.
- The deterministic fragment paths, per-draw FBO update, deferred contour replay and
  hardware-composited correction all call the same factor evaluator. The legacy TinySkia
  simple-triangle helpers still represent only source-over/additive; modern shader-linked
  WebGL programs use the general path.
- Only `FUNC_ADD`, explicit constant-free factors, full color masks and the previously
  admitted target shapes are enabled. Constant blend color, subtract/reverse-subtract
  equations, min/max equations and arbitrary factor pairs remain explicit fallbacks or
  errors.

## Paired result: transparent Screen-blended Standard PBR

Workload: `fixtures/web/three-blend-screen.js`, twelve transparent Standard PBR cards,
24 triangles, 640x360, three frames at 10 fps, three fresh-process release pairs, RTX
4060 Laptop GPU on Vulkan, Rust 1.95. Materials use Three.js `CustomBlending` with the
Screen factors above over an opaque cleared canvas.

Command:

```text
node scripts/three-paired-benchmark.mjs --name three-screen-native-blend-v1 \
  --fixture fixtures/web/three-blend-screen.js --width 640 --height 360 \
  --frames 3 --fps 10 --runs 3 --gpu-reconcile 0 --gpu-defer 1 \
  --out-dir target/bench/screen-native \
  --adapter "NVIDIA GeForce RTX 4060 Laptop GPU" --backend Vulkan
```

The GPU arm sets `RW_GPU_FRAGMENTS=1` and `RW_GPU_DEFER_BLEND=1`.

| Metric | Rust CPU | Deferred Rust GPU | Ratio |
|---|---:|---:|---:|
| Three-frame `render_ms`, median | 40,720.461 ms | **1,076.406 ms** | **37.83x** |
| Paired three-frame speedup, median | — | — | **37.67x** |
| Warm frame, median | 14,693.675 ms | **99.590 ms** | **147.54x** |

CPU samples varied with host load from 34,894.762 to 40,901.375 ms, so the ratio-of-
medians and paired median are both reported. GPU totals were tightly grouped at
1,045.962-1,081.106 ms; first frames took 844.608-884.030 ms and six warm frames took
96.736-102.228 ms for twelve draws. The gain is specific to the expensive software PBR
composition workload and does not remove the cold-pipeline penalty for tiny jobs.

Every CPU final frame hashes to `42e1513242089000`; every GPU frame hashes to
`bf64d8406895155e`. Exactly 6,813 of 230,400 pixels differ (2.96%), mean absolute RGB
channel difference is 0.010064, maximum difference is **1 level**, and no channel exceeds
one level. Raw records are in
[three-screen-blend-benchmark.json](three-screen-blend-benchmark.json).

The release GPU suite now has 13 passing tests. The new
`hardware_composite_session_applies_premultiplied_and_multiplicative_factors` verifies
exact 8-bit results for straight Multiply and premultiplied Additive, in addition to the
real Screen fixture and the existing ordered SourceOver/Additive coverage. A fresh
160x90 smoke of the original SourceOver/Additive fixture retained its earlier two-level
maximum difference. No token claim is derived from this renderer slice.
