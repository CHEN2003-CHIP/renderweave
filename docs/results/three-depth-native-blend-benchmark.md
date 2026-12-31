# Depth-aware resident GPU blending

> Historical boundary: this capture predates the native stencil stage and measured the
> depth-only admission listed below. Current stencil state and the paired result are in
> [three-native-stencil-benchmark.md](three-native-stencil-benchmark.md).

This result extends the opt-in resident WebGL transparency path from depth-free
compositing to persistent depth tests and writes. It targets the common browser case in
which transparent materials keep depth testing enabled while disabling depth writes. The
measured fixture uses alpha blending, a 32-bit depth target, `LESS`/`LEQUAL` comparisons
and the same CPU contour coordinator as the earlier native path.

## Execution contract

- `GpuCompositeSession::new_with_depth` accepts top-row-first premultiplied RGBA8 pixels
  and optional top-row-first depth values. A depth-free session or an all-`1.0` seed is
  initialized by a depth-only clear pass.
- wgpu forbids copying bytes directly into `Depth32Float`. Existing non-default CPU depth
  is therefore initialized without `unsafe`: a cached depth-only pipeline clears to `1.0`
  and rasterizes one screen-aligned instance per pixel with the supplied depth. Normal
  cleared sessions skip this seed pass.
- Each queued draw snapshots either depth-disabled `Always` state or one of WebGL's eight
  comparison functions plus `depthMask`. Pipelines compile lazily and stay bounded to the
  blend/depth state combinations. Render passes use `LoadOp::Load`, so later draws observe
  earlier depth writes.
- Final hardware depth is read back with the color attachment and synchronized into the
  default canvas depth buffer. The CPU contour replay initializes every candidate pixel
  from the same original depth snapshot and applies the ordered draws with the same test
  and write rules before replacing a contour color.
- Admission remains explicit: default opaque RGBA8 canvases, full color mask, scissor,
  viewport, SourceOver/Additive blending, no stencil and no partial masks. Depth-enabled
  framebuffer objects, stencil blending and arbitrary blend factors stay on the CPU path.

## Paired result: transparent Standard PBR with depth testing

Workload: `fixtures/web/three-blend-depth.js`, twelve transparent Standard PBR cards, 24
triangles, `depthTest: true`, `depthWrite: false`, 640x360, three frames at 10 fps, three
fresh-process pairs, RTX 4060 Laptop GPU on Vulkan, Rust 1.95 release.

Command:

```text
node scripts/three-paired-benchmark.mjs --name three-depth-native-blend-gpu-v1 \
  --fixture fixtures/web/three-blend-depth.js --width 640 --height 360 --frames 3 \
  --fps 10 --runs 3 --gpu-reconcile 0 --gpu-defer 1 \
  --out-dir target/bench/depth-native \
  --adapter "NVIDIA GeForce RTX 4060 Laptop GPU" --backend Vulkan
```

The GPU arm sets `RW_GPU_FRAGMENTS=1` and `RW_GPU_DEFER_BLEND=1`.

| Metric | Rust CPU | Deferred Rust GPU | Ratio |
|---|---:|---:|---:|
| Three-frame `render_ms`, median | 30,082.090 ms | **1,030.330 ms** | **29.20x** |
| Paired three-frame speedup, median | — | — | **29.20x** |
| Warm frame, median | 10,035.090 ms | **97.408 ms** | **103.02x** |

CPU totals were 29,755.358-30,279.901 ms. GPU totals were 985.324-1,091.477 ms;
first frames took 793.598-890.251 ms and included lazy pipeline construction and contour
work. The six measured warm GPU frames were 91.550-101.480 ms for all twelve draws. This
is an algorithmic software-BRDF comparison, not a claim that GPU blending is faster for
every cheap shader or cold short job.

The final CPU hash is `0eb2da5c619245f4` and the GPU hash is `96179778aa79bb5b` in every
pair. These are the same hashes as the earlier depth-free deferred result. All three pairs
report 32,153 differing pixels, mean absolute RGB difference 0.051602, maximum channel
difference **2 levels**, 35 channels above one level and none above four. The result is
deterministic and bounded, not byte-identical. Relative to the separate depth-free
capture (957.724 ms total, 94.241 ms warm), enabling read-only depth changed medians by
about 7.6% and 3.4% respectively while preserving the exact GPU pixel hash; host load
differed between captures, so this is an observed overhead bound rather than a controlled
microbenchmark. Raw records are in
[three-depth-native-blend-benchmark.json](three-depth-native-blend-benchmark.json).

## Integrated depth-write smoke

`fixtures/web/three-blend-depth-write.js` changes the same materials to
`depthWrite: true`. One 160x90, two-frame pair measured 1,467.766 ms CPU versus 919.382 ms
GPU (1.60x total) and 736.515 versus 31.399 ms warm (23.46x). Final frames differ in 1,770
pixels (12.29%), mean absolute RGB channel difference is 0.043634, and the maximum channel
difference is **1 level**. This is one small smoke pair used to validate
the integrated write/readback path, not a general throughput claim. Raw data is in
[three-depth-write-smoke.json](three-depth-write-smoke.json).

The release GPU suite also directly verifies depth seeding, an all-`1.0` clear seed,
read-only comparison, depth writes and readback in
`hardware_composite_session_retains_depth_between_ordered_draws`; all 12 tests pass. The
Web headless test
`webgl_deferred_native_blend_honors_persistent_depth_test_and_writes` is a bridge-level
regression for a rejected middle draw and an accepted nearer draw. The measured Three.js
fixtures above exercise the same integrated path through the real DOM/WebGL bridge. No
new token claim is derived from this backend work; existing structured MCP and
edit-to-video token trials remain separately measured.
