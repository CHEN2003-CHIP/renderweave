# Process-local GPU pipeline reuse across Three.js documents

The target-reuse result left a measured bottleneck: a new Three.js program spends roughly
0.7-0.9 seconds constructing GPU pipelines before its first frame. This report verifies a
safe process-local cache that lets independent documents with the same normalized shader
share compiled `GpuPipeline` objects.

## Scope and mechanism

wgpu 31 exposes a persistent `PipelineCache`, but creating one with initialized disk data
requires an unsafe API. This workspace forbids unsafe code, so cross-process disk cache is
not claimed or bypassed. The implemented cache is process-local and uses safe shared
ownership.

The cache key is SHA-256 over the GPU-normalized clone of the Naga fragment module. The
normalization already includes bool lowering, uniform layout alignment and explicit
interpolation sampling. The cached `Arc<GpuPipeline>` owns shader modules, layouts, base
pipelines and the lazily initialized SourceOver/Additive pipelines. Uniform values,
textures, vertices, bind groups and framebuffers remain per draw. Program objects retain
their existing local `OnceLock` fast path and only query the global cache on first GPU
use. Capacity is bounded to 64 entries with FIFO eviction; counters expose entries,
hits, misses and evictions.

The [low-level GPU test](../../crates/renderweave-glsl/tests/gpu.rs) constructs two
independent Programs from one shader pair. The first increases misses by one; the second
increases hits by one without another miss, and both frames are identical.

## Multi-document result

`rw-web-three-repeat-bench` creates, initializes, renders frame zero and drops five fresh
Three.js documents in one process. Three processes are repeated for each arm. Every
document has its own DOM, WebGL state, program object and pixmap; no document or frame
target is reused. `first_frame_ms` includes the document's first GPU draw and all native
blend/readback work, but excludes process startup.

| Arm | First document frame | Cache-hit document frame | First-to-cached gain |
|---|---:|---:|---:|
| PBR, 640x360 | 892.809 ms | **230.362 ms** | **3.88x** |
| Basic, 160x90 | 674.075 ms | **33.930 ms** | **19.87x** |

All PBR processes report cache hits `0,1,2,3,4` and misses `1,1,1,1,1`: one compile and
four hits per process. Every PBR document and process produces the same
`9dde9aa4a6017a5a` frame hash. All basic-material processes show the same counters and
one stable GPU hash. This establishes that reuse comes from the compiled pipeline while
rendering remains independent and deterministic.

For the simple material, the cache-hit GPU frame median is **33.930 ms** versus **37.881
ms** on the CPU repeat arm, a **1.12x** GPU frame advantage. The CPU and GPU hashes differ
because the native blend path retains its measured one/two-level rounding boundary. The
first document still pays 662.772-674.075 ms of GPU pipeline construction; process-local
reuse improves subsequent work inside a server, worker pool or long-lived renderer, not
a fresh one-document process.

Raw per-document initialization, frame timings, cache counters and hashes are in
[three-pipeline-cache-benchmark.json](three-pipeline-cache-benchmark.json).

## Boundary and reproduction

The cache lives only for one process and one selected wgpu adapter. A restart rebuilds
pipelines. Executable code, shader normalization, target formats or pipeline state changes
must invalidate old assumptions, so a durable cache requires a versioned key and a safe
backend API before it can be enabled. Dedicated VRAM accounting for cached pipelines is
not available from wgpu here; the 64-entry bound is the current memory guard.

```powershell
cargo build --release -p renderweave-web --bin rw-web-three-repeat-bench
$env:RW_GPU_FRAGMENTS = '1'
target/release/rw-web-three-repeat-bench.exe `
  target/e2e/three/package/build/three.module.js fixtures/web/three-blend.js `
  640 360 5
Remove-Item Env:RW_GPU_FRAGMENTS
```

Replace the fixture and dimensions with `fixtures/web/three-blend-basic.js 160 90` for
the simple-material arm. Omit `RW_GPU_FRAGMENTS` for the CPU repeat arm. Token accounting
is unchanged: this cache reduces render construction work and introduces no model tokens.
