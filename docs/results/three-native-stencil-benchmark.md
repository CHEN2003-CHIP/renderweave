# Native GPU stencil and paired Three.js result

This stage moves eight-bit stencil comparison and update into the wgpu render pass used by
the resident WebGL compositor. The measured Three.js fixture enables transparent PBR
materials, depth testing, and per-material stencil replacement at the same time. It is a
new fixture and report; earlier depth-only captures remain historical evidence for the
states they actually measured.

## Execution contract

- The adapter requests wgpu `DEPTH32FLOAT_STENCIL8` when available and uses
  `Depth32FloatStencil8` for resident draw targets. An adapter without that feature keeps
  the original `Depth32Float` backend and falls back to the CPU stencil path. No
  production crate uses `unsafe`.
- `GpuStencilState` carries front and back comparisons, all eight WebGL update
  operations, separate front/back write masks, a shared read mask, winding, and the
  dynamic reference. The reference is excluded from pipeline identity.
- Nonzero CPU stencil seeds are uploaded without unsafe by grouping screen-aligned
  instances by value and using dynamic stencil reference with a cached replacement
  pipeline. Cleared seeds only need the render-pass clear.
- Equal front/back write masks compile one pipeline. Different masks compile ordered
  front-only and back-only pipelines; draw ranges switch pipelines without reordering
  triangles. Color, depth, and stencil remain resident across draws and are read back
  once at session finish.
- Unblended stencil draws use an internal premultiplied-replacement state: RGB applies
  `SRC_ALPHA, ZERO`, while alpha uses `SRC_ALPHA_SATURATE, ZERO`. This reproduces WebGL's
  straight-alpha fragment write into the premultiplied canvas target without changing the
  shader. It is admitted for the opaque default canvas with a full color mask.
- The CPU contour coordinator replays the same stencil comparison, fail/depth-fail/pass
  operation, face winding, reference, and write mask before replacing edge colors. Hardware
  stencil is written back to the default WebGL canvas after reconciliation.

## Conformance results

The release GPU integration suite passes **21/21**. Six new tests directly cover:

1. persistent `REPLACE`, `EQUAL`, and a zero write mask across ordered draws;
2. depth failure updating stencil while preserving color and the nearer depth;
3. `KEEP`, `ZERO`, `REPLACE`, `INCREMENT`, `DECREMENT`, `INVERT`,
   `INCR_WRAP`, and `DECR_WRAP`;
4. separate front/back write masks and `frontFace(CW)` with ordered triangle output.
5. premultiplied replacement of a straight-alpha fragment into an arbitrary existing
   RGBA8 destination.
6. synchronous per-draw compositor calls that seed, reject, and accept retained depth and
   stencil across separate returned frames.

The deterministic headless suite passes **54/54**, including
`webgl_native_stencil_persists_with_and_without_blending`. That test passes in the default
CPU arm and with:

```powershell
$env:RW_GPU_FRAGMENTS='1'
$env:RW_GPU_DEFER_BLEND='1'
cargo test -p renderweave-web --test headless webgl_native_stencil_persists_with_and_without_blending -- --nocapture
```

With `RW_GPU_TRACE=1`, the RTX 4060 Laptop adapter reports
`depth32float_stencil8=true`, and the draw trace reports
`native_blend=true ... depth=true ... stencil=true blend=true`. The Canvas test trace
additionally shows unblended `stencil=true blend=false` draws passing through that native
admission. A
two-frame 160x90 run of the Three.js fixture reports 24 blended/depth/stencil admissions,
followed by
`gpu deferred contour replay draws=12` for each frame, and exits successfully.

## Paired performance

Workload: `fixtures/web/three-blend-stencil.js`, twelve transparent Standard PBR cards
with depth test, blend, and stencil replacement enabled; 640x360, three frames at 10 fps,
three fresh-process pairs, Rust 1.95 release, RTX 4060 Laptop GPU through Vulkan.

```powershell
node scripts/three-paired-benchmark.mjs `
  --name three-native-stencil-gpu-v1 `
  --fixture fixtures/web/three-blend-stencil.js `
  --width 640 --height 360 --frames 3 --fps 10 --runs 3 `
  --gpu-reconcile 0 --gpu-defer 1 `
  --out-dir target/bench/native-stencil `
  --adapter "NVIDIA GeForce RTX 4060 Laptop GPU" --backend Vulkan
```

| Metric | Rust CPU | Deferred native GPU | Ratio |
|---|---:|---:|---:|
| Three-frame `render_ms`, median | 30,584.076 ms | **982.784 ms** | **31.12x** |
| Paired three-frame speedup, median | — | — | **30.71x** |
| Warm frame, median | 10,219.474 ms | **98.924 ms** | **103.31x** |

The CPU total range was 30,089.191-30,821.097 ms. GPU totals were 3,886.713, 982.784,
and 979.791 ms. The first GPU process contains a 3,672.435 ms first frame, while the
other first frames are 791.144 and 783.749 ms; all six later GPU frames are
92.543-115.524 ms. The median includes this observed cold outlier rather than discarding
it. Short jobs should therefore still be expected to pay first-use pipeline cost.

All three pairs report the same CPU hash `0eb2da5c619245f4` and GPU hash
`96179778aa79bb5b`. Their final frames differ at 32,153 pixels (13.955%), with mean
absolute RGB channel difference 0.051602, maximum channel difference **2 levels**, 35
channels above one level, and none above four. This is bounded non-byte identity, not
PSNR or Chrome equivalence.

Raw records are in
[three-native-stencil-benchmark.json](three-native-stencil-benchmark.json). Backend
performance is independent of model usage: this stage makes no new token claim and leaves
the existing measured MCP workflow results unchanged.

## Remaining boundary

The accelerated persistent stencil path is currently admitted for default-canvas draws
with `RW_GPU_FRAGMENTS=1` and `RW_GPU_DEFER_BLEND=1`, either with blending enabled or with
an unblended full color mask. Blended deferred framebuffer stencil attachments are
covered separately in [webgl-fbo-stencil.md](webgl-fbo-stencil.md). Synchronous per-draw
stencil and depth state is covered in [webgl-per-draw-stencil.md](webgl-per-draw-stencil.md).
Unblended framebuffer stencil draws still use the deterministic CPU compositor. The new APIs
and correctness evidence establish the native mechanism; they do not claim every WebGL
stencil application is accelerated or that the overall Chrome/HyperFrames goal is done.
The paired performance table above measures the blended fixture; the unblended extension
has direct GPU numeric and Canvas trace evidence but no separate throughput claim.
