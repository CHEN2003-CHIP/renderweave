# Delivery roadmap

This page separates implemented, verified capabilities from planned work. The project is
still pre-1.0 and does not claim full HTML, CSS, browser or media compatibility.

## Verified now

- Versioned immutable Scene IR with canonical SHA-256 revisions.
- Integer-microsecond rational frame scheduling and dirty-frame plans.
- Deterministic CPU rectangle rendering with source-over alpha and reusable buffers.
- Embedded DejaVu Sans text: wrapping, alignment, line height and bounded glyph cache.
- Explicit HTML5 inline-CSS subset and keyframes with two-dimensional translation,
  opacity and standard cubic-bezier timing.
- Content-addressed LZ4 frame cache with checksums and corrupt-entry repair.
- Streaming FFmpeg H.264 MP4 encoding and real decode verification.
- Transactional single-node and multi-node semantic patches, including geometry and
  animation tracks.
- Local stdio MCP inspection, patch and render tools.
- Protocol payload token comparison using `cl100k_base`.
- Five successful real-model trials for one fill edit, reporting system/runtime overhead,
  cached and uncached input, output, reasoning tokens and wall time.
- Opt-in wgpu/Vulkan fragment prototype over validated Naga IR: restricted opaque
  single-triangle state, explicit CPU fallback, 1280x720 throughput and SSIM/PSNR measured.
- Low-level `GpuBatch` shares submission/device-wait across independent fragment draws;
  a 240-draw 1280x720 uniform-shader microbenchmark reduced median latency 4.36% with
  identical checksums. It remains disconnected from WebRuntime scheduling.
- Real Three.js 0.160 `MeshNormalMaterial` passes CPU and GPU+reconcile after translating
  parameter precision qualifiers and hardware fragment builtins. Four 1280x720 release
  runs measured 3.06x lower total time and 9.54x lower warm-frame time than Rust CPU,
  with the same final hash; Chrome SwiftShader remains faster on this fixture.
- Fixed-length scalar/vector uniform arrays now round-trip flat WebGL uploads into CPU
  `Value::Array` and WGSL uniform layout, with true active `size` and `name[0]` lookup.
  CPU/GPU pixel gates pass. Composite leaf reflection, nested CPU values, bool-to-uint
  lowering and std140 member packing add real Three.js `MeshLambertMaterial` support.
  Four 640x360 release pairs measured 13.42x lower total time and 109.06x lower
  warm-frame time than Rust CPU; Chrome SwiftShader remains faster on this fixture.
  `MeshPhongMaterial` and a two-PointLight scene also pass CPU/GPU gates; one multi-light
  640x360 release pair measured 20.28x total and 21.51x render speedup.
  Smoothstep adds a passing stride-64 SpotLight gate; StandardMaterial BRDF also passes
  within one-level rounding. PhysicalMaterial exposed private-global leakage between
  reused CPU fragment invocations; resetting initialized globals per invocation brings
  clearcoat within one-level CPU/GPU agreement and adds a passing Physical gate.
  Textured Standard PBR with `vMapUv`, a non-comparison sampler and light structs stays
  within one-level CPU/GPU rounding. Analytic varying derivatives propagate through
  helpers, `dFdy` uses WebGL's Y-up window convention on both backends, and GPU coverage
  reconciliation receives the same derivative state as full CPU rasterization. A real
  lit NormalMap now agrees between CPU and GPU within one channel level on every frame.
  Its 160x90 final frame reaches 48.315 / 48.303 dB against the Chrome SwiftShader
  screenshot for CPU / GPU+reconcile; the small residual is at coverage boundaries.
  Directional PCF shadows pass through a Rust CPU framebuffer with an RGBA8 texture,
  DEPTH_COMPONENT16 renderbuffer, constant sampler arrays, matrix-array uniforms and
  corrected step operand order. The deterministic 160x90 final frame matches Chrome's
  SwiftShader screenshot at zero differing pixels. This adds the twelfth real Three.js
  scenario through the CPU path; hardware offscreen execution, point/spot/VSM shadows
  and comparison samplers remain open, and no shadow speedup is claimed.
- No-tool and real workspace-tool model trials with raw usage. The tool arm is a measured
  negative result for total tokens and identified patch-schema discoverability as a cost.
- Structured local MCP `patch_scene` trials: 5/5 success, one tool call each, 59.6% fewer
  total tokens than tool-based HyperFrames editing and 68.2% fewer than shell CLI patch.
- Atomic MCP `patch_nodes` two-node/two-property trials: 3/3 success, 90.0% fewer total
  tokens, 89.1% fewer output tokens and 6.20x lower wall time than source-file editing.
- Five structured MCP failure/recovery trials: missing-node errors caused no partial
  writes, corrected calls succeeded, and retry cost was measured separately.
- Five real-model MCP edit-and-preview tasks: 5/5 produced decoded 160x100 PNG through
  native Rust rasterization with two calls and separately reported total TCO.
- Three matched MCP edit-to-MP4 pairs: 6/6 produced decoded H.264 video; RenderWeave
  reduced total tokens 51.25%, output tokens 62.75% and wall time 2.04x against the real
  HyperFrames 0.10.81 CLI on the same 160x100, ten-frame task.
- The MP4 task reproduced with `deepseek-flash` (6/6): total tokens fell 34.92%,
  output tokens 50.92%, and wall time 2.61x, with the same stable per-arm MP4 hashes.
- A 27-node/two-edit MP4 task with 24 preserved tiles also completed 6/6 on each model.
  RenderWeave used 44,873 / 60,293 median total tokens versus HyperFrames 105,527 /
  161,699 for pro/flash, with 2.64x / 2.98x wall-time speedups and stable per-arm hashes.
- Cross-model structured MCP validation on `deepseek-flash`: 12/12 successful across
  single/batch and source-edit arms, with 55.2% and 52.5% total-token reductions.
- 27-node/6.8 KB large-scene MCP trial: 6/6 successful, 86.9% fewer total tokens and
  9.41x lower wall time than editing the 5.8 KB HyperFrames source.
- Ubuntu, Windows and macOS CI plus a dedicated real-FFmpeg job.

## Next engineering gates

1. Scene schema evolution tests, migration policy and published JSON Schema.
2. Tile-level cache and encoded-GOP reuse that beat empty native recomputation, not only
   improve cache hit counts.
3. CSS selectors, classes, variables, percentage layout, gradients, borders and richer
   transform composition.
4. Image and video layers with alpha, clipping, audio mixing and audio muxing.
5. Parallel workers, cancellation, crash-safe resume and bounded cache eviction.
6. Chromium compatibility backend with pinned fonts/renderer and conformance corpus.
7. Repeat the initial same-size HyperFrames comparison across larger fixtures and matched
   visual/codec quality, then add the pinned Chromium backend itself.
8. Extend the matched MP4 TCO gate to multi-file, long and media-heavy compositions and
   quality-normalized encoder settings; retain both cross-model result sets.
9. Connect GPU batch submission to WebRuntime state snapshots and deferred reconciliation,
   then extend the fragment prototype with broader conformance, persistent resources that
   beat reallocation, native GPU stencil and dedicated VRAM metrics.

## Quality contract

Performance claims must name the command, fixture, resolution, frame count, hardware,
toolchain, adapter/backend and renderer/encoder versions. RGBA kernels, raw frame caches and complete MP4
pipelines are reported separately. Token counts based on a tokenizer are labelled as
payload counts; model reasoning and retry costs require model trials.
