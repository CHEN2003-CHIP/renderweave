# Delivery roadmap

This page separates implemented, verified capabilities from planned work. The project is
still pre-1.0 and does not claim full HTML, CSS, browser or media compatibility.

## Current next gate: shared browser pools and deployment

The first browser-assisted delivery is implemented. `renderweave-chrome` owns a temporary
profile and persistent page, seeks through the HyperFrames `hf-seek` contract, uses
controlled begin-frame capture on compatible headless-shell binaries, spools one PNG at a
time, releases the browser and then encodes through the common FFmpeg boundary. On the
pinned 1080p `path-traced-3d` project, single-worker three-round medians measured 3.127 s
versus HyperFrames 8.135 s for 30 frames, sampled process-tree RSS 477 versus 615 MiB and
decoded output agreement at 45.17 dB PSNR. Two isolated begin-frame workers reduced wall
time to 2.680 s, while four workers were slower than two and used 1,340 MiB. Screenshot
mode can share one Chrome across two pages: 3.136 s and 475 MiB versus 3.223 s and
650 MiB for separate screenshot browsers. The three-frame task measured 1.579 versus
6.612 s.
The pure-Rust diagnostic remains a negative result. See
`results/chrome-assisted-backend.md`.

This passes the first quality/throughput/resource gate for one complex WebGL project. Run
control now includes atomic progress, cooperative cancellation, digest-checked PNG
checkpoints, corrupt-entry repair, resume and a bounded worker pool. Concurrent four-worker
fault injection stopped at 20 frames, reused 19 valid frames, repaired one corrupt frame
and produced byte-identical resumed/cache-only films. `doctor` reports browser version,
path and expected capture protocol, explicitly without claiming a GPU render probe.
Chrome is not shipped by the installer; callers provide it explicitly. Real Chrome
multiplexing showed begin-frame uses a browser-level compositor clock, so auto mode
isolates that path per worker; screenshot mode supports the shared multi-page pool.
Operating-system file leases serialize same-key checkpoint work across processes and a
budget evicts inactive old keys without removing the active key. Content-addressed
encoded segments reuse unchanged H.264 chunks after late-frame edits, then concatenate
without video re-encoding. Resource-aware automatic
protocol/isolation calibration, pixel-level capture skipping, concurrent segment encoding,
a background cache maintainer, explicit evidence-bounded worker planning (1/2 capture and
encode elbows under an operator memory budget),
browser provisioning, Linux/macOS and long-media pressure tests remain next. Rust keeps
ownership of plans, dependency identity, cached
frames, run control, observability, final encoding and Agent/MCP tools; Chrome remains an
executable dependency selected explicitly by the caller.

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
  Directional PCF shadows pass through the Rust framebuffer with an RGBA8 texture,
  DEPTH_COMPONENT16 renderbuffer, constant sampler arrays and matrix-array uniforms. The
  deterministic 160x90 CPU final frame matches Chrome's SwiftShader screenshot at zero
  differing pixels. `RW_GPU_FRAGMENTS=1 RW_GPU_RECONCILE=1` now also executes the
  offscreen shadow map, Lambert receiver and projected caster on hardware. GPU-copy
  uniform normalization pads a real Three.js 24-byte struct-array stride to 32 bytes
  and realigns following members without changing CPU IR. On 640x360/three frames,
  three release pairs measured 37,145.253 ms CPU versus 761.969 ms GPU+reconcile
  (48.75x total), warm frames 12,308.124 versus 18.100 ms (680.03x), and at most a
  one-level channel difference in every final GPU frame. Point/spot/VSM/cascade
  shadows and native comparison samplers remain open; raw evidence is in
  `docs/results/three-shadow-gpu-benchmark.json`.
- Native default-canvas WebGL blending now runs SourceOver and Additive fragment work in
  lazy wgpu pipelines over an RGBA8 target seeded from premultiplied canvas bytes.
  `blendFuncSeparate` accepts the exact Three.js normal/additive tuples while rejecting
  unsupported factors. A real 12-card transparent Standard PBR fixture (24 triangles)
  measured, over three paired 640x360/three-frame release runs, 40,708.601 ms CPU versus
  1,306.414 ms GPU (31.16x total) and 14,870.444 versus 192.342 ms warm frames (77.31x).
  GPU shading covers interiors; a 0.05-pixel CPU edge coordinator gives a maximum
  two-level channel difference with no outliers above two, while the fast path remains
  explicitly non-byte-identical. Simple-material small frames can regress on transfer
  overhead, and reconciled mode retains the CPU compositor. `GpuCompositor` now retains
  its RGBA8 color/depth target allocation across sequential draws. A 160x90/15-frame
  basic-material probe measured warm GPU frames at 17.822 ms versus 22.417 ms CPU
  (1.26x), while first-frame pipeline construction kept total time at 983.046 ms GPU
  versus 374.009 ms CPU; steady-state reuse does not make short jobs faster. Evidence is
  in `docs/results/three-native-blend-benchmark.json` and
  `docs/results/three-native-blend-basic-benchmark.json`.
- A bounded process-local compiled-pipeline cache now shares `Arc<GpuPipeline>` values
  across independent Programs and documents, keyed by SHA-256 of normalized Naga IR.
  Three processes each created five fresh DOM/WebGL documents and observed one miss plus
  four hits. PBR first-frame median fell from 892.809 ms on the first document to 230.362
  ms after cache hits (3.88x); basic material fell from 674.075 to 33.930 ms (19.87x),
  becoming 1.12x faster than the CPU repeat frame at 37.881 ms. PBR hashes remained
  identical across all documents and processes. The 64-entry FIFO cache is process and
  adapter local; durable cross-process cache remains open because wgpu's pre-populated
  persistent-cache API requires unsafe code. Evidence is in
  `docs/results/three-pipeline-cache-benchmark.json`.
- Opt-in resident-target batching now defers intermediate readbacks for consecutive native
  blends, snapshots per-draw Program/texture state and replays the full ordered CPU suffix
  only for contour-candidate pixels. On 640x360 transparent PBR, three paired runs measured
  30,488.768 ms CPU versus 957.724 ms GPU (31.83x total) and 10,212.874 versus 94.241 ms
  warm frames (108.37x). GPU warm time improved about 2.04x over the per-draw target-reuse
  result, with maximum final-frame channel difference two and no channel above two.
  Basic-material warm frames improved to 7.487 versus 22.455 ms CPU (3.00x), while cold
  pipeline construction still loses on 15-frame total time. `RW_GPU_DEFER_BLEND=1` remains
  explicit; evidence is in `docs/results/three-deferred-blend-benchmark.json`.
- Resident native blending now also covers opaque RGBA8 texture framebuffers through
  bottom/top row conversion, forced flushes on framebuffer dependency and GPU textured
  presentation. A transparent-PBR RenderTarget scene measured 31,277.549 ms CPU versus
  1,035.982 ms GPU (30.19x total) and 10,388.415 versus 108.580 ms warm frames (95.68x).
  Final-frame maximum channel difference is six levels with mean absolute RGB difference
  0.070880 after FBO quantization/sampling; transparent attachments, depth/stencil blends
  and other formats remain open. Evidence is in
  `docs/results/three-deferred-fbo-benchmark.json`.
- Scripted Web Runtime rendering is available through the product CLI
  `rweave render-web-preview` and MCP `render_web_preview`. Both write a decoded PNG and
  compact receipt; release tests exercise the actual binaries. A GPU Three.js smoke
  produced a 4,099-byte 160x90 PNG, and one full JSON-RPC request plus receipt measures
  292 bytes / 98 `cl100k_base` payload tokens. Evidence is in
  `docs/results/web-preview-tool.md`.
- `rweave render-web` and MCP `render_web` stream the same scripted runtime to H.264 MP4
  through the shared `encode_rgba_frames` boundary. Independent page workers may sample
  absolute frames concurrently and the encoder restores index order. A light 60-frame
  three-pair test measured 78 ms with one worker versus 65 ms with four (1.20x), with
  byte-identical MP4 SHA-256 and 60 decoded H.264 frames. A release GPU Three.js smoke produced
  a 4,776-byte, four-frame, 160x90, 10 fps H.264 file decoded by `ffprobe`; one complete
  two-worker tool request plus receipt measures 374 bytes / 119 `cl100k_base` tokens.
  Evidence is in `docs/results/web-video-tool.md` and `docs/results/web-video-workers.json`.
- Optional verified RGBA8 frame checkpoints (`--cache-dir` / MCP `cache_dir`) resume
  rendering after a restart. The 60-frame workers fixture measured 89 -> 71 ms warm
  (1.25x, 60 hits/0 misses); a scripted GPU PBR 4-frame job measured 914 -> 81 ms
  (11.28x, 4 hits/0 misses) with identical cold/warm MP4 hashes. Corrupt entries fail
  checksum checks and are repaired. This resumes frames before encoding, not a killed
  FFmpeg process; evidence is in `docs/results/web-video-checkpoints.json`.
- The same cache directory now stores verified completed MP4 artifacts plus SHA-256
  sidecars keyed by page/frame inputs and encoder configuration. Cold to artifact-warm
  medians measured 91 -> 2 ms on the 60-frame page (45.5x) and 935 -> 2 ms on the GPU PBR
  job (467.5x), with identical cold/warm bytes. Artifact hits are reported separately
  from frame hits; raw data is in `docs/results/web-video-artifact-cache.json`.
  Artifact checksum/copy uses streaming 64 KiB buffers, and generic RGBA checkpoints now
  default to a cross-worker LRU budget of 100,000 entries / 8 GiB with tested eviction.
  Completed artifacts have a separate 256-file / 32 GiB age-ordered budget that removes
  paired sidecars while protecting the active key.
- Opt-in resident GPU blending now preserves `Depth32Float` across ordered transparent
  draws. Initial depth is cleared or seeded through a depth-only render pass, every draw
  snapshots a WebGL comparison function and depth-write flag, CPU contour replay follows
  the same ordered depth rules, and hardware depth returns to the canvas. Three paired
  640x360 Standard-PBR runs with `depthTest: true` measured 30,082.090 ms CPU versus
  1,030.330 ms deferred GPU (29.20x total) and 10,035.090 versus 97.408 ms warm frames
  (103.02x), with maximum channel difference two and the same GPU hash as the depth-free
  capture. A depth-write smoke measured maximum difference one. Stencil, depth textures,
  partial masks and asynchronous GPU queues remain open. Evidence is in
  `docs/results/three-depth-native-blend-benchmark.md`; token accounting is unchanged.
- Offscreen RGBA8 framebuffers with `DEPTH_COMPONENT16` renderbuffers now enter the same
  resident depth batch. Bottom-first renderbuffer rows are reversed into a top-down seed
  and synchronized back for later CPU draws; framebuffers without depth ignore depth state
  as WebGL requires. Three paired 640x360 depth-writing Standard-PBR RenderTarget runs
  measured 31,757.107 ms CPU versus 1,059.729 ms deferred GPU (29.97x total) and
  10,574.704 versus 101.625 ms warm frames (104.06x), with maximum channel difference six
  after RenderTarget sampling. A GPU-write-to-CPU-continuation probe produced identical
  CPU/GPU hashes and zero differing pixels. Evidence is in
  `docs/results/three-depth-fbo-benchmark.md`; token accounting is unchanged.
- Non-opaque RGBA8 RenderTargets now retain raw RGBA hardware blending and reverse row
  writeback. Three paired 640x360 Standard-PBR transparent-clear runs measured
  32,847.461 ms CPU versus 1,039.838 ms deferred GPU (31.59x total) and 10,940.075 versus
  98.109 ms warm frames (111.51x), with maximum channel difference nine at clear alpha
  0.25. Alpha-zero smoke exposed a 27-level unpremultiplication boundary and is recorded
  rather than generalized. Evidence is in
  `docs/results/three-transparent-fbo-benchmark.md`; token accounting is unchanged.
- WebGL fixed-function blending now passes all four RGB/alpha factors through the DOM
  bridge and evaluates them in one CPU/GPU factor model. Source-over/additive straight and
  premultiplied forms, Multiply, premultiplied Multiply, Screen and Subtractive are
  admitted. Three paired 640x360 Screen-blended Standard-PBR runs measured 40,720.461 ms
  CPU versus 1,076.406 ms deferred GPU (37.83x total) and 14,693.675 versus 99.590 ms warm
  frames (147.54x); maximum channel difference was one and 6,813 pixels differed. All 13
  release GPU tests pass, including exact Multiply and premultiplied-Additive factors.
  Evidence is in `docs/results/three-screen-blend-benchmark.md`; token accounting is unchanged.
- Native WebGL blending now accepts arbitrary constant-free factor recipes with separate
  Add, Subtract, ReverseSubtract, Min and Max RGB/Alpha equations. Three paired 640x360
  Subtract-RGB/Add-Alpha Standard-PBR runs measured 30,825.643 ms CPU versus 980.229 ms
  deferred GPU (31.45x total) and 10,261.172 versus 93.976 ms warm frames (109.19x), with
  maximum channel difference one and 6,196 differing pixels. All 14 release GPU tests
  pass, including exact Subtract, ReverseSubtract, Min and Max bytes. Evidence is in
  `docs/results/three-subtract-blend-benchmark.md`; token accounting is unchanged.
- WebGL `blendColor` is live state and constant color/alpha factors map through normalized
  pipeline identities plus per-pass wgpu blend constants. Constant RGB weighting over
  twelve Standard-PBR draws measured 30,794.661 ms CPU versus 974.676 ms deferred GPU
  (31.59x total) and 10,313.764 versus 93.858 ms warm frames (109.89x), with maximum
  channel difference four and no channel above four. All 15 release GPU tests pass.
  Evidence is in `docs/results/three-constant-blend-benchmark.md`; token accounting is unchanged.
- Canvas2D `drawImage` accepts the standard 3-, 5- and 9-argument overloads. The source
  rectangle maps through one affine transform and shares antialiasing, smoothing,
  transform/clip, global alpha and blend state with existing full-source draws for both
  canvases and decoded images. The deterministic WebRuntime headless suite passes 33/33,
  including direct rendered-frame crop/size assertions. Evidence is in
  `docs/results/canvas-draw-image-crop.md`; this is coverage rather than a new performance
  or token claim.
- Canvas2D supports concentric radial gradients with `r0 > 0` by remapping color-stop
  positions from the `[r0,r1]` annulus into TinySkia's `[0,r1]` radial parameter. `arcTo`
  now computes tangent distance, center, start angle and oriented sweep and emits cubic
  Bézier segments. Negative radii throw `IndexSizeError`; degenerate corners become lines.
  The deterministic WebRuntime headless suite passes 34/34, including inner/mid/outer
  annulus pixels and a four-arc rounded rectangle. Off-center non-zero-inner-radius conics
  remain explicit errors. Evidence is in `docs/results/canvas-radial-arcto.md`; token
  accounting is unchanged.
- Canvas2D `strokeText` now builds real glyph contours from the cached system font bytes
  with `ttf-parser` and strokes them through TinySkia path state. Solid red and
  red-to-blue gradient outlined text pass direct rendered-frame
  assertions, including bounds and invalid-coordinate errors. The deterministic
  WebRuntime headless suite passes 35/35. Evidence is in
  `docs/results/canvas-stroke-text.md`; this is visual coverage without a new release
  performance or token claim.
- Gradient-filled `fillText` now uses the shared vector glyph outline builder and
  TinySkia `fill_path`; the later shaping stage moved solid fills to that same path.
  A rendered red-to-blue gradient headline produces both red- and blue-dominant ranges,
  and the deterministic WebRuntime headless suite remains 35/35. Evidence is in
  `docs/results/canvas-gradient-fill-text.md`; no new release performance or token claim.
- Canvas2D `createPattern` creates an owned premultiplied snapshot from a Canvas or decoded
  Image and paints it through TinySkia with `SpreadMode::Repeat`, current smoothing and
  global alpha. Pattern paint identity survives save/restore and can fill paths, strokes
  and text. Four-quadrant pixel tiling and source-mutation snapshot behavior are asserted;
  the deterministic WebRuntime headless suite passes 38/38. `CanvasPattern.setTransform`
  now applies finite affine pattern matrices, with translated and 2x-scaled tiles checked
  in rendered frames. `repeat-x`, `repeat-y` and `no-repeat` use cached transparent
  synthetic periods sized from inverse-transformed visible bounds, including translated
  origin clipping. Evidence is in
  `docs/results/canvas-repeating-pattern.md`; no new performance or token claim.
- DOMMatrix and DOMMatrixReadOnly expose 2D affine construction and immutable/self
  translate, scale, rotate, multiply, inverse and transformPoint operations. Canvas
  getTransform/currentTransform, matrix-object setTransform/transform and
  CanvasPattern.setTransform interoperate with TinySkia transforms. The deterministic
  WebRuntime headless suite passes 40/40. Evidence is in
  `docs/results/dommatrix-canvas-transforms.md`; no new performance or token claim.
  DOMPoint/DOMPointReadOnly extend the geometry layer with fromPoint, matrixTransform,
  serialization and standard DOMPoint return values from DOMMatrix.transformPoint;
  setMatrixValue parses CSS matrix()/affine matrix3d() strings.
- Canvas2D roundRect builds closed rounded subpaths from scalar/1-4 corner radii,
  shorthand expansion and automatic overlap scaling, reusing cubic-Bézier ellipse
  segments and all ordinary fill/stroke paint state. Rounded and sharp corner pixels are
  asserted in rendered frames; the deterministic headless suite passes 41/41. Evidence is
  in `docs/results/canvas-round-rect.md`; no new performance or token claim.
- An external 96x96 Chrome 159 software-render oracle on the radial/arc Canvas fixture
  measured 55.960 dB PSNR, mean absolute channel difference 0.064959, maximum 13 and
  73 of 27,648 channels above four levels and none above sixteen. Evidence is in
  `docs/results/chrome-canvas-oracle.md`; it is one visual fixture and adds no timing or
  token claim.
- Canvas2D reset and active-path point hit testing are available. Fill hit tests use
  temporary TinySkia Mask coverage with Winding/EvenOdd and active transforms; stroke
  hit tests use real line width/join/dash/transform coverage. reset restores state and
  clears bitmap/path. The deterministic WebRuntime suite passes 42/42. Path2D arguments
  remain explicit unsupported; evidence is in `docs/results/canvas-reset-hit-testing.md`.
- Canvas `toDataURL` and asynchronous `toBlob` now export deterministic PNG, JPEG and
  lossless WebP payloads. PNG/WebP unpremultiply RGBA8 before encoding; JPEG maps quality
  and composites transparency onto black. Semi-transparent data roundtrips through the
  Image loader, and Blob payloads are checked for MIME, size and PNG/JPEG/RIFF-WEBP
  signatures. Unsupported MIME types return explicit null/`data:,` fallbacks. The
  deterministic WebRuntime headless suite passes 40/40. Evidence is in
  `docs/results/canvas-png-export.md`; no new performance or token claim.
- Canvas WebP now uses libwebp's lossy VP8 encoder with the requested Canvas quality,
  lossless alpha and the Canvas default quality 0.92; the earlier lossless-only behavior
  is superseded. On a fixed 640x360 release benchmark, quality 92 was 9,624 bytes and
  44.652 dB PSNR at 13.308 ms median, versus 86,286 bytes and 106.439 ms for lossless:
  88.85% smaller and 8.00x faster. Evidence is in
  `docs/results/canvas-lossy-webp.md`; token accounting is unchanged.
- Canvas letterSpacing and wordSpacing are stateful Rust text controls used by
  measureText, solid/gradient fill and stroke outlines, with save/restore, reset,
  px/em/rem/percent/normal parsing and invalid-value retention. Metric deltas and rendered width growth are
  asserted; the deterministic headless suite passes 43/43. Evidence is in
  `docs/results/canvas-text-spacing.md`; no performance or token claim.
- Reusable Path2D objects now record compact commands in JS and decode to temporary Rust
  TinySkia paths for fill, stroke, clip and fill hit testing without changing active path
  state. SVG path strings (including relative/smooth/arc commands), copy construction,
  affine addPath transform and Path2D stroke hit testing work; rendered pixels verify all
  operations. Path2D.arcTo reuses tangent rounded geometry. The deterministic headless suite passes 48/48. Blob string parts now use
  UTF-8 and expose async text/bytes/arrayBuffer views with invalid-sequence replacement.
  Evidence is in `docs/results/canvas-path2d.md`; no performance or token claim.
- Native WebGL blending snapshots four-bit color write masks per draw in deferred and
  per-draw paths, keys lazy
  GPU pipeline variants by mask, preserves masked destination channels and applies the
  same rule during CPU contour suffix replay. The release GPU suite passes 15/15 with a
  masked retention/write byte assertion. Evidence is in
  `docs/results/webgl-native-color-mask.md`; no new performance or token claim.
- OffscreenCanvas provides detached 2D/WebGL surfaces, dimensions, convertToBlob and
  transferToImageBitmap. ImageBitmap now owns an immutable snapshot, transfer clears the
  source backing store, createImageBitmap supports ImageData/decoded Image sources and
  crop/resize, and closed bitmaps reject later Canvas or WebGL use. Snapshots pass through
  drawImage, CanvasPattern and WebGL texture
  upload. Rendered pixels, PNG conversion and lifecycle errors are asserted; the
  deterministic headless suite passes 59/59. Evidence is in
  `docs/results/offscreen-canvas.md`; no performance or token claim.
- Persistent native WebGL stencil now covers all eight update operations, separate
  front/back comparisons and write masks, winding, depth-fail updates, seeding and
  readback on `Depth32FloatStencil8` adapters, with matching CPU contour replay. Full-mask
  unblended draws now premultiply straight-alpha output through fixed-function factors
  without requiring WebGL blending. Framebuffer objects now accept independent or
  combined stencil renderbuffers with masked clear, completeness and CPU/GPU writeback.
  Synchronous per-draw compositor calls now seed and return depth/stencil while reusing
  the target allocation. The deterministic headless suite passes 59/59 and release GPU
  tests pass 21/21. A
  depth-and-stencil Standard-PBR fixture measured 30,584.076 ms CPU versus 982.784 ms
  GPU (31.12x total) and 103.31x on warm frames with maximum channel difference two.
  The accelerated admission remains opt-in in deferred and per-draw modes; unblended
  framebuffer stencil remains open. Evidence is in
  `docs/results/three-native-stencil-benchmark.md`; no new token claim.
- Canvas2D `shadowColor`, `shadowBlur`, `shadowOffsetX` and `shadowOffsetY` now
  belong to Rust draw state, survive save/restore/reset and render actual offset/blurred
  coverage for rectangles, paths, strokes, text and drawImage, with bilinear subpixel
  offsets. A 96x96 RGB oracle against Chrome 159 measured 49.282 dB PSNR, mean absolute
  channel difference 0.174588, maximum 28 and ten of 27,648 channels above sixteen.
  Large-blur box approximation remains an explicit limit. Evidence is in
  `docs/results/canvas-shadows.md`; no performance or token claim.
- Canvas2D CSS filter chains now apply ordered blur, brightness, contrast, grayscale,
  sepia, saturate, hue rotation, invert, opacity and subpixel drop-shadow before shadows
  and final clipping.
  Invalid or unsupported filters retain prior state. A 96x96 Chrome 159 oracle measured
  54.339 dB PSNR, mean absolute channel difference 0.083695, maximum 18 and one of 27,648
  channels above sixteen. Evidence is in `docs/results/canvas-filters.md`; no performance
  or token claim. A separate fractional-offset/blurred drop-shadow oracle exposed an
  incorrect blur mapping; using the CSS length directly as Gaussian standard deviation
  raised agreement to 53.159 dB PSNR, mean absolute channel difference 0.082682, maximum
  14 and no channels above sixteen.
- `scripts/canvas_oracle_suite.py` now reproduces radial/roundRect, shadows, color
  filters, drop-shadow, conic and general radial gradients plus shaped Arabic text in one
  stable-screenshot gate. Across 193,536 RGB channels the fixed-fixture aggregate is
  40.756 dB PSNR, mean absolute difference 0.158720 and worst channel difference 220;
  evidence is in `docs/results/canvas-oracle-suite.json`.
- createConicGradient renders clockwise stop interpolation through source coverage,
  inverse transforms, filters and shadows. A translated/rotated 96x96 Chrome fixture
  measured 50.835 dB PSNR, mean absolute difference 0.098307, maximum 27 and 14 channels
  above sixteen; evidence is in `docs/results/canvas-conic-gradient.md`.
- General two-circle radial gradients now solve non-concentric inner/outer circle
  geometry without the previous NotSupportedError. A 96x96 Chrome oracle measured
  55.627 dB PSNR, mean absolute difference 0.082718, maximum 25 and one channel above
  sixteen; evidence is in `docs/results/canvas-offcenter-radial-gradient.md`.
- Rustybuzz now performs GSUB/GPOS shaping before one shared TinySkia vector outline
  path, enabling connected Arabic forms and glyph offsets. Chrome-style em-box baseline
  placement and size-scaled grayscale stem darkening raised the Arabic fixture from
  22.947 to 32.562 dB PSNR, mean absolute difference 0.524089 and 237 channels above
  sixteen. Platform font masks remain the weakest visual gate. Evidence is in
  `docs/results/canvas-text-shaping.md`.
- Scripted Web video now composes static local HTML `<audio src>` tracks into one
  offline timeline with delay, source offset, duration, gain and loop controls; external
  `--audio` remains compatible and mixes with them. A release 160x90 six-frame probe
  produced exact 0.6s H.264/AAC streams, verified 440Hz and 880Hz frequency windows,
  overlap, requested gain, silence padding and loop repetition. Evidence is in
  `docs/results/web-audio-mix.md`; no new performance or model-token claim.
- Initialization-time runtime audio now joins that mix. HTMLAudioElement maps
  volume/muted/loop/currentTime to offline controls, Audio(src) and
  createElement('audio') produce real DOM nodes, and the engine snapshots connected
  nodes after scripts initialize. A release 160x90, 12-frame probe created no static
  audio tags yet decoded 660Hz at 0.200008 after currentTime=0.15, 880Hz at 0.059993
  on the bed's second loop pass, a 0.299952 gain ratio, silent edges and at most
  0.00000124 amplitude for muted/detached tones. One- and two-worker output bytes were
  identical. It also fixed all-delayed amix truncation with an internal stereo silence
  anchor. Evidence is in `docs/results/runtime-audio-mix.md`; frame-sampled changes
  inside __rw_set_time are covered next, while sub-frame curves, advanced Web Audio graphs,
  playback-control gating and remote audio remain open.
- Frame-sampled __rw_set_time audio automation now compiles stable DOM states into
  continuous audio segments. A probe advances media clocks without painting or decoding
  video RGBA twice. The release 160x90/23-frame fixture began with zero audio nodes and
  passed **19/19** checks across hook creation, gain 0.5->1, mute/resume at continuing
  source time, runtime seek, src replacement, loop repeats and removal. Single/two-worker
  SHA-256 matches. Warm artifact cache returned in 4 ms versus 209 ms cold; editing one
  WAV invalidated the alias and changed output bytes. Evidence is in
  `docs/results/audio-timeline-automation.md`; continuous sub-frame curves, full
  media-event parity and advanced Web Audio graphs remain open.
- A bounded offline Web Audio graph now renders inside Rust. QuickJS forwards
  AudioContext/AudioParam/Oscillator/Gain/ConstantSource state to Rust for topological
  48 kHz stereo synthesis, cycle rejection, parameter automation and deterministic WAV
  output into the existing mixer. A no-input-file release fixture passed **17/17**
  checks across four oscillator waveforms, gain/frequency automation, hook-created
  constant source and temp cleanup; one/two-worker SHA-256 matched. A second render
  measured both synthesized tones and a 990 Hz HTML audio track in final AAC. Evidence
  is in `docs/results/webaudio-graph.md`. Naive waveforms are not band-limited;
  convolution and Worklets remain open.
- Web Audio now includes stereo AudioBufferSource with fractional playbackRate
  interpolation, non-feedback DelayNode history and lowpass/highpass/bandpass/notch/
  allpass Biquad filters with dynamic parameters. A no-input-audio release fixture
  passed **14/14** checks: independent channels resampled to 660/1000 Hz, a 0.2s delay
  arrived at the expected time with 0.199979 amplitude, and 1 kHz lowpass/highpass
  responses matched second-order theory at 400/4000 Hz. One/two-worker SHA-256 matched.
  Evidence is in `docs/results/webaudio-buffers-effects.md`; that slice left feedback
  cycles open, which the next recurrence stage now closes for DelayNode graphs.
- Web Audio feedback loops now accept cycles whenever every path crossing the new edge
  includes a DelayNode; delay-free algebraic loops remain rejected. Cyclic delays read
  stored output as recurrence boundaries, participate in one deterministic per-sample
  schedule, and commit summed inputs afterward. A pure-script release fixture passed
  **10/10** checks with seven decoded AAC echoes from 0.399930 to 0.006245 RMS through a
  120ms delay and 0.5 feedback gain; adjacent amplitude ratios were 0.49897–0.50092.
  Exact PCM cases cover one- and two-delay loops and the one-sample feedback minimum at
  zero requested delay. One/two-worker SHA-256 matched. Evidence is in
  `docs/results/webaudio-feedback-delay.md`; convolution, AudioWorklets, nonlinear
  saturation and browser render-quantum parity remain open.
- StereoPannerNode now separates channel-layout propagation from sample values and
  implements the W3C mono equal-power and stereo crossfeed branches in Rust, with pan
  driven by the existing AudioParam schedules. A pure-script 160x90/46-frame release
  fixture passed **22/22** checks: mono center measured 0.282801 per side, hard pans
  measured 0.399992/0.399990 on the selected side with zero opposite, and a stereo
  660/1320Hz buffer combined both channels at hard pan while staying independent at
  center. Automated pan moved left/right RMS from 0.271680/0.078319 to
  0.078233/0.271820 and kept combined power at 0.079944/0.080007. Exact PCM tests cover
  every branch, out-of-range clamping and constant unit power across five automated
  samples; one/two-worker SHA-256 matched. Evidence is in
  `docs/results/webaudio-stereo-panner.md`; PannerNode/HRTF and layouts above six
  channels remain open.
- Web Audio graph edges now carry explicit output/input port indices. Internal frames
  preserve up to six channels through topology-derived layouts, with ChannelSplitter
  discrete fan-out, ChannelMerger per-port mono summing and W3C mono/stereo/quad/5.1
  speaker matrices. Factories support 1–6 ports and both defaults of 6. A release
  160x90/24-frame fixture passed **20/20** checks: two stereo tones swapped through
  splitter/Gain/merger ports, producing left 1320Hz at 0.159990 versus 0.16 and right
  660Hz at 0.199948 versus 0.2, with cross-channel residuals below 0.0000005. A 5.1
  merger produced expected front, center and surround amplitudes and excluded LFE
  550Hz; excluded residuals were at most 0.000015. Exact PCM tests cover invalid ports,
  filtered disconnect, stereo-to-mono merger input, mono-to-5.1 center upmix, six-channel
  Gain/Delay preservation and downmix matrices; one/two-worker SHA-256 matched. Evidence
  is in `docs/results/webaudio-channel-routing.md`; that slice left configurable channel
  layout properties open.
- AudioNode channelCount, channelCountMode and channelInterpretation are now Rust graph
  state. Gain, Delay and Biquad implement max, clamped-max and explicit channel counts
  with speaker/discrete mixing; StereoPanner uses the same state for mono/stereo branch
  selection, and Merger/Destination interpretation changes real channel conversion.
  Node-specific constraints surface as InvalidStateError in JavaScript. A release
  160x90/23-frame fixture passed **16/16** checks: max/count1 preserved independent left
  660Hz at 0.399973 and right 1320Hz at 0.199982; clamped-max produced 0.2/0.1 mono halves
  on both sides; explicit/discrete selected left 0.4 on both sides with 1320Hz excluded
  to 2.1e-7. Exact PCM cases cover all defaults, constraints, Gain modes, StereoPanner,
  Merger and Destination interpretation; single/two-worker hashes matched. Evidence is
  in `docs/results/webaudio-node-layout.md`; counts 7–32, configurable Destination count
  and multichannel Delay memory budgeting remain open.
- DynamicsCompressorNode now implements the Chromium kernel structure in safe Rust:
  288-frame look-ahead, exponential soft knee and ratio slope, linked stereo detection,
  32-sample envelope control, adaptive release, attack/release shaping, automatic makeup
  and dB metering. A release 160x90/40-frame fixture passed **10/10** checks: bypass440Hz
  measured 0.799916, threshold0/ratio20 measured 0.799980, and threshold-20 on the same
  0.8 input measured 0.581821 at ratio2 and 0.435892 at ratio20 with zero left/right
  delta. Exact DSP tests verify predelay, monotonically continuous curve and ratio4
  slope0.25, linked gain, envelope convergence and fast/slow attack/release. One/two-
  worker hashes matched. Evidence is in `docs/results/webaudio-dynamics-compressor.md`;
  manual makeupGain, sidechain and exact browser sample parity remain open.
- AudioNode-to-AudioParam modulation now joins audio edges in Rust topology and cycle
  checks, with speaker mono downmix, fan-in summation, exact disconnect, per-sample
  a-rate evaluation and 128-frame k-rate snapshots. A release fixture passed **11/11**
  checks: two LFOs at depths 0.35/0.15 produced 420/460Hz sidebands at
  0.174980/0.175002 and 400/480Hz at 0.074996/0.074995 around a 440Hz carrier at
  0.499946; ConstantSource pan modulation measured 1100Hz at 0.382187/0.923729 left/
  right. Exact PCM tests cover fan-in, stereo modulation averaging, disconnect, panner
  positioning, k-rate compressor threshold reduction and zero-delay cycle rejection.
  One/two-worker hashes matched. Evidence is in `docs/results/webaudio-param-modulation.md`;
  feedback-Delay parameter modulation, self-modulation and list-valued connect overloads
  remain open.
- ConvolverNode now implements a zero-added-block-latency hybrid partition engine: a
  128-coefficient direct FIR head plus 256-point FFT tail partitions with overlap-add.
  Mono/stereo input/IR mappings and W3C RMS normalization are implemented. A release
  160x90/14-frame fixture passed **9/9** checks using 12,000-sample mono and 5,761-sample
  stereo IRs: 80/240ms taps decoded at 0.321684/0.160828 against 0.32/0.16; stereo
  left660/right1320Hz measured 0.199300/0.200435 with cross-talk near 0.00277. Exact
  PCM matches independent time-domain convolution below 1e-9 across multiple partitions,
  including coefficient130 across the direct/FFT boundary; one/two-worker hashes matched.
  Evidence is in `docs/results/webaudio-convolver.md`; graph-wide convolution memory
  budgets and browser-identical floating-point parity remain open.
- AudioBuffer and AudioBufferSource now support one through six channels, and
  ConvolverNode accepts four-channel true-stereo IRs. Four partitioned FFT paths map
  left/right inputs through IR0..3 and accumulate before output IFFTs; mono input uses
  both virtual buses and receives the specification's extra 0.5 normalization. A release
  160x90/6-frame fixture passed **12/12** checks: L-to-L 0.199821, L-to-R 0.100102,
  R-to-L 0.149989 and R-to-R 0.200357, with opposite-tone residuals below 0.0001.
  Exact PCM verifies `[5,7]` through delta IR `[1,2,3,4]` produces 26/38, mono input
  produces 20/30 from all four buses, and quad BufferSource downmixes 0.1/0.2/0.3/0.4 to
  0.2/0.3. One/two-worker hashes matched. Evidence is in
  `docs/results/webaudio-true-stereo.md`; arrays above six channels, graph-wide
  convolution memory budgets and configurable multichannel destination remain open.
- WaveShaperNode now implements copied and locked Float32Array curves, null pass-through,
  specification linear interpolation/clamping for odd/even lengths, DC tails and fixed
  deterministic 2x/4x Blackman-windowed sinc oversampling. A release 160x90/29-frame
  fixture passed **11/11** checks: `tanh(4*x)` produced fundamental 1.215966 plus third
  0.297117 and fifth 0.107357 harmonics; 10kHz drive decoded 2kHz alias at 0.093753
  without oversampling, 0.033266 at2x and 0.032627 at4x with fundamental within8.4%.
  Direct PCM analysis requires2x alias below25% and4x below10%. One/two-worker hashes
  matched. Evidence is in `docs/results/webaudio-waveshaper.md`; browser-identical
  oversampling filters and AudioWorklets remain open.
- A fixed 640x360/24fps/72-frame complete WebAudio benchmark now gates measured pipeline
  performance. The source combines merged oscillators, stereo FFT convolution,
  compression, 4x wave shaping, LFO pan/gain modulation and Canvas/GSAP video. Five
  alternating fresh-process runs measured one-worker median wall 2,933ms and two-worker
  1,493ms: **1.965x wall / 49.10% lower wall**, **2.033x internal**, identical output
  SHA-256 across all ten runs. HyperFrames 0.10.81 produced valid video 5/5 but audio
  0/5; its 8,727ms median is only a non-equivalent 2.975x wall comparison, and SSIM
  0.739913 rejects visual-parity framing. Evidence is in
  `docs/results/webaudio-pipeline-benchmark.md`. No model ran, so measured token results
  are unchanged; worker scaling beyond two and longer arbitrary compositions remain
  open.
- A single-worker latency audit attributed about418ms of a 2,845ms directional render to
  WebAudio: convolver135ms, 4x oversampling73ms, compressor48ms; about85% remained in
  video/capture/encode. Five-run release candidates at convolver256/512 and512/1024
  partitions regressed receipt median from baseline2,822ms to2,898/2,880ms. Circular
  oversampling histories and symmetric FIR folding measured2,832/2,829ms without primary
  benefit. All production experiments were reverted with identical output hash.
  Evidence is in `docs/results/webaudio-render-optimization.md`; next single-worker work
  targets the measured video/encode bottleneck, while two workers remain the verified
  complete-pipeline speed path.
- The RGBA encoder now overlaps frame sampling with a separately owned FFmpeg stdin
  writer through a bounded two-frame channel, preserving ordered callbacks and the same
  x264 medium/CRF18 output. Ten AB/BA pairs of separately built release binaries measured
  receipt median2,888→2,864.5ms, paired median saving31.5ms, wall median3,002→2,979.5ms;
  the candidate won8/10 pairs and all20 output hashes matched. Worst-pair regressions and
  exact measurements are in `docs/results/encode-pipeline-optimization.md`; injected
  source-error cleanup is integration-tested. Future work should profile remaining
  per-frame DOM/Canvas/LUT capture rather than micro-optimize the smaller audio share.
- WebFrame now transfers its owned RGBA buffer directly into the encoder channel instead
  of cloning921,600 bytes per640x360 frame. Ten AB/BA pairs measured receipt median
  2,867.5→2,832.5ms, paired median saving28.5ms,9/10 receipt wins, wall paired median
  saving26.5ms and identical hashes across20 outputs. A cached direct QuickJS time-hook
  experiment failed a20-pair validation—candidate standalone median2,779.5ms versus
  baseline2,777ms with a+108ms outlier—and was fully reverted. Evidence is in
  `docs/results/web-frame-copy-optimization.md`; further gains require reducing actual
  Canvas/DOM paint and encoder work rather than ownership overhead.
- Canvas 2D ablation measured roughly355ms of removable draw work in waveform
  construction/stroking and text. A queued moveTo/lineTo batch candidate preserved exact
  output hashes but regressed the ten-pair single-worker receipt median2,774.5→2,805.5ms
  and wall median2,882.5→2,908.5ms; it was reverted. Evidence is in
  `docs/results/canvas2d-paint-audit.md`; optimization focus is now actual vector
  rasterization or reuse of unchanged Canvas surfaces, not host-call batching.
- Canvas fillText now caches up to256 final-coordinate glyph Paths per surface, keyed by
  font, text, origin and spacing. Cached hits avoid repeated shaping/outline construction
  while retaining identical tiny-skia fill and stem-darkening operations. Ten AB/BA pairs
  measured receipt median2,793→2,784.5ms, paired median saving15ms,7/10 receipt wins,
  wall paired median saving18ms and identical hashes across20 outputs. Evidence is in
  `docs/results/canvas-text-path-cache.md`; this only benefits repeated text, while the
  changing waveform path still requires vector rasterization work.
- Uncached WebAudio renders now start bounded page-frame producers before offline audio
  preparation finishes, then join both in the existing ordered encoder input. Two sets of
  ten AB/BA pairs measured one-worker receipt median2,790.5→2,364ms and two-worker
  1,343→1,097.5ms, with paired median savings421.5ms and260.5ms. All20 receipt pairs were
  faster and all40 outputs shared one SHA-256. Evidence is in
  `docs/results/webaudio-preflight-overlap.md`; cached runs keep the prior order and the
  time-hook audio probe remains serial. The management estimate is now about91%.
- AudioContext.createMediaElementSource now routes local HTML audio through the Rust
  graph and excludes it from the direct mix. A release 160x90/17-frame fixture bound a
  real 440 Hz WAV, applied gain 0.5 then 1.0 and a 0.1s Delay; all **9/9** checks
  passed, including silence before delay arrival, expected equal-power stereo
  amplitudes and silence after the visible end. One/two-worker SHA-256 matched.
  Evidence is in `docs/results/webaudio-media-source.md`; HTML video-embedded audio,
  remote streams and full media-event gating remain open.
- Static local `<video src>` elements now render as offline video layers with poster,
  delayed start, source offset, duration, rate and loop controls; unmuted container audio
  enters the same mix path. A release probe decoded a red/blue H.264 source at seven
  requested timestamps, looped it through ten frames and extracted 660Hz embedded AAC at
  amplitude 0.124886. Video and poster bytes participate in checkpoint keys. Evidence is
  in `docs/results/web-video-layer.md`; network media and shared or hardware decoding
  remain open.
- Constant-frame-rate video layers now keep a persistent sequential FFmpeg decoder per
  document/layer, restarting on loop wrap or backward seek; variable-rate media fall back
  to timestamp-accurate one-shot decode. A fixed 30-frame release comparison over five
  alternating pairs measured median encode-receipt time 1,818 ms one-shot versus 160 ms
  persistent (**11.36x**, 91.20% lower latency), with byte-identical SHA-256 across all
  ten outputs. Evidence is in `docs/results/web-video-layer.json`; this remains one small
  process-spawn-dominated fixture rather than a universal codec claim.
- Scripted sampling now prepares Rust video frames before invoking
  `__rw_set_time(seconds)`, exposing effective `currentTime`, native `duration` and
  `ended` to JavaScript. Direct `currentTime` assignment now stores a seek baseline in
  Rust and continues playback from it; negative values throw `TypeError`. A release
  nine-frame probe sought to 0.5s at timeline 0.6s, produced widths
  0,0,0,10,20,30,50,60,60px and reached ended after the requested position advanced to
  source end. Evidence is in `docs/results/video-clock.md`; this adds no performance or
  token claim.
- Image and video custom widgets now apply CSS `object-fit` fill/contain/cover/none/
  scale-down and directional `object-position`, then clip scaled content to the element
  box. A release 420x60 probe verified painted bounds and quadrant crops for six video
  cells plus an `<img>` cell against Chrome: **38.954 dB PSNR**, 1.157897 mean absolute
  channel error, with 0.536 for the uncompressed contain image. Evidence is in
  `docs/results/media-object-fit.md`; no performance or token claim is added.
- Existing local video layers now support scripted `video.src` replacement. The setter
  reprobes the file, swaps dimensions/widget/decode state, resets the clock and emits
  lifecycle events; invalid sources emit `error` without replacing the existing visual.
  A release 64x36 red to 48x30 green swap changed reported width 64 to 48, continued the
  clock 30/40px and preserved the old image across a missing-source attempt. Static
  script media literals join checkpoint hashes. Evidence is in
  `docs/results/video-source-swap.md`; initialization-time assignments now enter the
  runtime audio snapshot, while changes made later from the animation callback remain open.
- Initially video-free pages can now create, source and append video nodes from script.
  WebDocument retains media tools and creates a VideoLayer on first local `src`; a release
  probe verified rendering, one each of `loadedmetadata/canplay/load`, width 64x36,
  direct seek clock 40px and continuation to 60px. Evidence is in
  `docs/results/video-runtime-create.md`; initialization-time audio from runtime-created
  media is covered by the audio snapshot, while timeline-time remixing remains open.
- Static `<video><source src>` children are probed in DOM order with real FFprobe checks,
  allowing missing/corrupt local candidates to fall through to the first usable file;
  `<audio>` accepts direct or first local child source. A release probe skipped missing
  and invalid MP4s, displayed the green third candidate and decoded a 660Hz child-source
  audio track at amplitude 0.249525. Every video candidate enters checkpoint hashes.
  Evidence is in `docs/results/media-source-fallback.md`; dynamic/runtime source-child
  collections remain open.
- Recursive CSS dependency hashing now covers linked stylesheets, nested `@import`,
  inline and linked `url()` references, backgrounds and webfonts with canonical visited
  paths. A release cache probe reused an unchanged artifact, then invalidated both frame
  and completed-MP4 caches when only a background PNG changed (red center 237,67,65 to
  blue 35,97,234). Evidence is in `docs/results/css-cache-invalidation.md`.
- Static responsive image selection now supports `srcset` density/width descriptors,
  simple px/vw sizes, and `<picture>` min/max-width plus image MIME fallbacks at DPR=1.
  `HTMLImageElement.currentSrc` reports the selected source and all candidates enter
  cache hashes. Five 32x32 color candidates matched Chrome across 29,952 channels with
  zero difference. Evidence is in `docs/results/responsive-images.md`; arbitrary media
  queries and runtime srcset updates remain open.
- The first media-rich end-to-end HyperFrames comparison now renders the same
  640x360/24 fps/36-frame page through both complete pipelines: GSAP/DOM, Canvas 2D,
  local webfont, CSS PNG/SVG backgrounds, responsive picture, H.264 video and delayed
  440 Hz WAV in an AAC mix. Three alternating fresh processes completed 6/6; RenderWeave
  median wall was 917 ms versus 7,689 ms (**8.39x**, 88.07% less), output was 17.65%
  smaller, and each arm had a stable hash. Chrome-reference SSIM was 0.962336 and PSNR
  24.7445 dB, usable but below visual parity. Image/video downscaling now has cached
  Lanczos prefiltering in the Widget; the fixture explicitly sizes `<picture>`, so default
  inline picture layout remains open. No model ran and no token result is added. Evidence
  is in `docs/results/web-media-rich-benchmark.md`; the 917 ms median includes dynamic
  audio preflight (+148 ms versus the prior 769 ms page run). Management completion is
  now about 90% after verified single-worker render/encode overlap.
- Static local and data-URL SVG images now rasterize with pure-Rust resvg/usvg 0.50.0,
  aligned with Blitz's usvg/tiny-skia SVG stack, including gradients, paths, opacity, transforms, embedded
  images and system-font text. A 96x96 Chrome comparison measured 42.105 dB for shapes
  and 33.361 dB with Arial text; data-URL pixels equal the local-file render. Evidence is
  in `docs/results/svg-image.md`; scripted/SMIL SVG animation remains open.
- Blitz CSS background-image loading is connected to a deterministic local NetProvider.
  Relative file assets, base64 and percent-encoded data URLs load; HTTP/HTTPS remain
  disabled by default, non-files fail and local files over 64 MiB fail. A release 208x72 page with a translucent PNG tile, local
  gradient SVG and inline data SVG measured 46.620 dB PSNR versus Chrome, mean absolute
  channel difference 0.188657. Evidence is in `docs/results/css-local-assets.md`.
- Explicit network assets now use an allowlist plus mandatory pinned cache. Bodies are
  SHA-256 verified, normal renders never contact the server, refresh is separately
  gated and redirects are disabled. A release fixture fetched remote CSS plus its
  relative PNG and passed **13/13** checks: offline server-503 reuse reproduced v1
  red output and artifact hash; refresh produced green output and invalidated keys;
  unauthorized hosts and one-byte cache corruption were rejected. Streaming media and
  runtime fetch remain open. Evidence is in
  `docs/results/network-asset-cache.md`.
- Remote classic scripts and remote ES module graphs now execute from the same pinned
  allowlist cache. Relative HTTP(S) imports are canonicalized and recursively pinned;
  QuickJS loader lookup is restricted to that graph. A release fixture passed **14/14**
  checks with classic.js and entry.mjs importing dep.mjs, reproduced both pixel regions
  with the server returning 503, and invalidated after explicit refresh. Offline runs
  made zero requests and default no-policy execution was rejected. Evidence is in
  `docs/results/remote-script-cache.md`; dynamic-import execution, import attributes,
  bare packages, workers and WebAssembly remain open.
- Pinned allowlisted network files now feed HTML video/audio/posters with verified local
  paths. A release fixture fetched remote H.264+WAV and passed **13/13** checks: red
  picture and 660Hz audio reproduced offline with identical artifact hash while server
  returned 503; refresh changed to green/880Hz and invalidated caches. No-policy render
  was rejected. Evidence is in `docs/results/network-media.md`; remote poster/source
  fallback, live/range streams, HLS/DASH and DRM remain open.
- Local data-composition-src scenes now expand before Blitz DOM/layout into scoped
  instances with rewritten IDs, CSS/GSAP selectors, per-host timeline keys, visibility
  windows and relative asset paths. A release 3-second fixture reused one card scene
  twice plus a final scene and passed **11/11** checks: equal-local-time reused frames
  matched, red/green transition occurred at 2s, and changing only a scene-relative PNG
  invalidated frame/artifact caches. Evidence is in
  `docs/results/composition-templates.md`; external scene modules and SVG internal URL
  rewriting remain open.
- Nested composition mounts now carry per-instance variables and inherit parent time
  windows. A two-level release fixture passed **10/10** checks across root defaults,
  host overrides, repeated outer scenes, inherited nested values, CSS var(), text/src
  substitution, scoped getVariables(), nested GSAP progress and parent-end clipping.
  Evidence is in `docs/results/nested-composition-vars.md`. Recursion is bounded at
  eight with cycle rejection, but depths beyond two are unverified; dynamic variables
  and SVG fragment rewriting remain open.
- Scene classes and CSS keyframes now receive per-instance names, and local classic
  external scene scripts are inlined into isolated functions with selector, timeline
  and variable scope. A 4-second conflict fixture passed **11/11** checks: same-named
  keyframe/class boxes moved in opposite directions and two action.js instances drove
  red/blue boxes independently from x30 to x70. Evidence is in
  `docs/results/scene-scope-external.md`; external scene modules, remote scene
  scripts, async/defer ordering, source maps and dynamic class construction remain open.
- Blitz DOM webfonts now load local TTF/OTF, WOFF and WOFF2 and data URLs through the
  same local provider; bundled wuff handles WOFF decompression and CSS descriptors map
  into Parley. TTF, WOFF, WOFF2 and data-URL WOFF2 of one face produced identical Rust
  RGBA hash 47102e5ed4de8959, with WOFF2 65.89% smaller than TTF. Chrome rendered all
  formats but its heavier Windows mask yielded 24.093 dB. Evidence is in
  `docs/results/webfont.md`; JavaScript FontFace is covered by the later report.
- Canvas 2D now owns a per-WebDocument font registry populated from static inline,
  linked and imported CSS @font-face rules. TTF/OTF/WOFF/WOFF2/data sources register with
  weight/style descriptors and are checked before system fonts, preserving Worker
  isolation. Four formats produced identical Canvas RGBA hash 6aeeadc4b762572f distinct
  from the 970b8e6fe72ccfc9 fallback; Chrome comparison remained platform-mask limited
  at 21.977 dB. Evidence is in `docs/results/canvas-webfonts.md`.
- JavaScript FontFace/FontFaceSet now loads local/data/allowlisted url() fonts into the
  per-document Canvas registry and injects DOM @font-face rules. A release Canvas+DOM
  page using dynamic FontFace matched the static CSS page byte-for-byte with zero RGB
  difference and passed **6/6** checks including add/delete/load/check/ready and warm
  cache identity. Evidence is in `docs/results/fontface-api.md`; ArrayBuffer/TypedArray
  construction, local(), unicode-range selection and DOM unload remain open.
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
- Frame-ordered WebAudio probing now suppresses Canvas pixel work when the script and
  local JavaScript dependencies contain no visible readback. A dynamic readback guard
  discards the speculative document and replays the complete probe with painting when
  needed; an FFmpeg regression uses a runtime-constructed getter to drive gain from the
  Canvas pixel and confirms audible output. Ten AB/BA pairs per worker count measured
  receipt median 2,376 to 2,256 ms at one worker and 1,121 to 1,009 ms at two workers,
  with all 40 outputs SHA-256 identical. Evidence is in
  `docs/results/webaudio-probe-paint-suppression.md`; no model ran and no token result
  changes. The management planning estimate advances from about 91% to **about 92%**.
- Scripted Web video now exposes `--progress-file` snapshots and `--cancel-file`
  cooperative cancellation alongside verified `--cache-dir` + `--chunk-frames` segments.
  A hard-kill probe preserved three verified segments, reused 36 RGBA checkpoints on
  restart, created the remaining six segments and reproduced the uninterrupted MP4
  byte-for-byte. A live marker stopped a separate encode at a safe boundary, left no
  output and recorded terminal `cancelled` status. Evidence is in
  `docs/results/render-control-plane.md`; the management planning estimate advances from
  about 92% to **about 93%**. No model or token result changes.
- Native and RGBA-frame encoding now emit limited-range BT.709 across matrix, range,
  transfer and primaries. Replaced image/video Widgets clip to four computed elliptical
  CSS radii with proportional overlap correction; FFprobe and RGBA PNG regressions guard
  both contracts. The refreshed 640x360 complete render measured SSIM 0.964672 and PSNR
  24.8210 dB, up from 0.962336 and 24.7445 dB while mean absolute error rose and remains
  reported. A new 1280x720 corpus completed 3/3 per arm: median wall 1,587 ms versus
  HyperFrames 9,910 ms (**6.2445x**, 83.99% lower), 18.55% smaller output, SSIM
  0.970852 and PSNR 26.3789 dB. Evidence is in
  `docs/results/web-media-rich-720-benchmark.md`; no model ran, token percentages are
  unchanged and the management planning estimate advances from about 93% to **about
  94%**.
- The 1920x1080 media-rich corpus completed 3/3 per arm with median **2,289 ms** versus
  HyperFrames **12,864 ms** (**5.6199x**, 82.21% lower), 15.77% smaller output, SSIM
  **0.973217** and RGB PSNR **26.9335 dB**. The benchmark runner now accepts minimum
  SSIM, PSNR, speedup and output-size thresholds plus deterministic-output enforcement;
  incomplete or failed comparisons return a non-zero exit code. A negative smoke run
  returned exit 1. Evidence is in
  `docs/results/web-media-rich-1080-benchmark.md`; no model ran, token results are
  unchanged and the management planning estimate advances from about 94% to **about
  95%**.
- Binary packaging now emits versioned `rweave`/`rweave-mcp` ZIP or tar.gz artifacts,
  sidecar SHA-256 files and an internal per-file manifest. The Windows package verified
  all seven manifest entries, `rweave doctor`, a packaged example render and packaged
  MCP initialize; repeated ZIP and non-empty tar.gz builds reproduced their hashes. A
  tag-only workflow runs the full workspace suite before publishing Linux, Windows and
  macOS artifacts. GitHub runner publication remains to be exercised by the first
  controlled tag, so the management estimate stays at about 95%.
- Region-level 1080p analysis localized the dominant remaining error to high-contrast
  video rather than fonts. Replaced media now prepares pixels at CSS display size with
  Lanczos3 reductions and triangular enlargements, then uses filtered bilinear scene
  sampling. SSIM rose 0.973217 to **0.973271**, PSNR 26.9335 to **26.9603 dB**, and
  video-region PSNR 19.61 to **19.65 dB**; photo-region PSNR fell 33.95 to 33.76 dB and
  output grew 1.27%, both retained. Ten AB/BA pairs of the old and new release binaries
  reduced receipt median 2,073 to **1,889.5 ms** (8.85%) and wall median 2,163.95 to
  **1,977.7 ms** (8.61%); the candidate was faster in 10/10 receipts and 10/10 walls.
  Headless WebRuntime passed **62/62**. Raw reports and reusable region/binary audit
  scripts are checked in; no model ran, token results do not change and the management
  planning estimate advances to **about 96%**.
- Both encoder entry points now use one explicit RGB-to-BT.709 contract:
  `format=gbrp,scale=out_color_matrix=bt709:out_range=tv:flags=bilinear+accurate_rnd`.
  A screened seven-filter experiment rejected HyperFrames-style nearest chroma and
  selected bilinear with accurate rounding. The final 3/3 paired run measured SSIM
  **0.973586**, PSNR **27.0092 dB**, mean absolute difference **3.130190**, 15.73%
  smaller output than HyperFrames, median wall **2,029 ms** versus **9,801 ms**
  (**4.8305x**). Controlled binary pairs measured a +1.36% receipt and +1.69% wall
  cost, while PSNR rose 0.0489 dB, mean absolute error fell 3.90% and output fell
  1.20% from the prior build. Encoder tests passed 5/5 and CLI tests 15/15. No model
  ran, token results are unchanged and the management estimate advances to **about
  97%**.
- Replaced images and video now resolve the CSS content box after border-style-aware
  inset calculation. The old video widget applied object-fit to the 606x342 border box,
  enlarged 320x180 content to 608x342 and drifted up to six pixels across the color-bar
  boundaries. The corrected video region rose 19.71 to **22.51 dB**, the lower region
  17.99 to **24.14 dB**, and unrelated regions stayed unchanged. Whole-frame SSIM rose
  to **0.981848** and PSNR to **29.3880 dB**; median wall became **2,084 ms** versus
  HyperFrames **10,196 ms** (**4.8925x / 79.56% lower**) with 16.09% smaller output.
  Ten isolated binary pairs reduced receipt median 1,984 to **1,943 ms**, wall median
  2,073.8 to **2,030.2 ms**, and bytes 0.43%; the new binary won 7/10 pairs on both
  timers. The complete WebRuntime headless suite passed **63/63**. No model ran, token
  results are unchanged and the management estimate advances to **about 98%**.
- Prepared media textures now return and retain the floating-point fit calculated from
  the original source, so integer storage size no longer changes `object-fit: cover`
  geometry. SSIM reached **0.982101**, PSNR **29.4738 dB**, mean absolute error
  **2.746121**, video-region PSNR **22.64 dB** and lower-region PSNR **24.38 dB**.
  A controlled ten-pair run measured a +0.71% receipt cost and +1.14% wall cost with
  output +0.35%; this is retained as correct fractional CSS geometry rather than a
  performance claim. The product-level batch observed 2,038 ms versus HyperFrames
  12,792 ms, but HyperFrames varied from 9,614-14,009 ms and is not used for
  attribution. The complete WebRuntime suite passed **63/63** and strict Clippy
  passed. No model ran, token results are unchanged and the management estimate
  remains **about 98%**.
- The 1080p media-rich scene now has a modular fixture with separate HTML, linked CSS,
  external classic JavaScript and local assets whose URLs are relative to their
  stylesheet. Three paired runs completed 3/3 per arm with RenderWeave median 2,059 ms
  versus HyperFrames 9,434 ms and 15.80% smaller output. More importantly, each
  product's multi-file complete-file SHA-256 equals its inline control exactly; SSIM
  remains 0.982101 and PSNR 29.4738 dB. This verifies the existing directory-oriented
  pipeline rather than adding a new renderer capability. Nested component graphs,
  ES-module components and remote production assets remain open. No model ran, token
  evidence is unchanged and the planning estimate stays about 98%.
- A second modular fixture loads its animation entry as `type="module"` and imports an
  exported Canvas chart function from a relative sibling module. Three paired runs
  completed 3/3 per arm with RenderWeave median **2,017 ms** versus HyperFrames
  **9,403 ms**, 15.80% smaller output, SSIM **0.982101** and PSNR **29.4738 dB**.
  Complete-file SHA-256 again matches each product's inline and classic-script
  controls exactly, covering deferred initialization, module exports and global GSAP
  interoperability. Import maps, dynamic imports, cycles, arbitrary module workers,
  nested component schemas and remote production modules remain open. No model ran,
  token evidence is unchanged and the planning estimate stays about 98%.
- `v0.1.0-rc.7` is the first public GitHub prerelease. Release run 53142884865 completed
  Linux x86_64, macOS aarch64 and Windows x86_64 package jobs plus publish successfully.
  Every job passed the complete workspace suite before building and packaging both
  product binaries. All three downloaded archives matched the published `SHA256SUMS`;
  the downloaded Windows binary ran version and doctor checks and exposed a valid
  seven-file manifest. Release attempts exposed and fixed Linux fontconfig/font
  dependencies, robust Canvas missing-font fallback and a font-dependent Arabic
  shaping assertion. Earlier failed candidate tags were removed. The published URL,
  install flow and artifact hashes are in
  `docs/results/release-v0.1.0-rc.7.md`. No model ran, token evidence is unchanged and
  the planning estimate advances to **about 99%**.
- The downloaded public RC7 Windows binary was used unchanged for the 640x360,
  1280x720 and 1920x1080 complete media-rich corpora. All gates passed with medians
  **821 / 1,412 / 1,966 ms** versus HyperFrames 7,982 / 8,241 / 9,376 ms, and PSNR
  **25.0877 / 28.2339 / 29.4738 dB**. The 720p SSIM rose 0.970852 to 0.979192; the
  640p SSIM moved down 0.000177 to 0.964495 while PSNR rose 0.2667 dB and MAE fell
  2.83%. All three checked-in JSON files name executable
  `739426543b1e77fa7e5ff0203539b3f715fc7fd4801db62dcba3fa6f94f818c8` and pass their
  release gates. No model ran and token evidence is unchanged.
- Inline `<script type="importmap">` local imports and scopes are now normalized before
  module execution and resolved by exact/longest prefix with most-specific scope
  selection. A 1080p
  media-rich project imports `@app/chart.js` through `@app/ -> ./assets/`; three paired
  runs completed 3/3 per arm with RenderWeave **2,052 ms** versus HyperFrames
  **9,336 ms**, SSIM **0.982101**, PSNR **29.4738 dB**, and complete-file SHA-256 equal
  to each product's inline/classic/relative-module controls. External maps, integrity
  metadata, package maps and remote mapped modules remain explicit gaps. The
  full WebRuntime suite passes **65/65** and strict Clippy passes. This capability is
  on the branch after RC7 and is not claimed in the published prerelease. No model ran,
  token evidence is unchanged and the planning estimate remains about 99%.
- Runtime dynamic `import()` now reuses the exact/prefix/scoped import-map resolver
  and module cache. Top-level `await import()` settles before DOMContentLoaded, and
  virtual entry paths canonicalize their existing parent to preserve scope selection.
  Script boundary tests pass **9/9** in addition to WebRuntime **65/65**. External
  import-map files, integrity, package maps and remote modules remain open.
- `v0.1.0-rc.8` is now the current public prerelease. Release run 53147736759 completed
  Linux x86_64, macOS aarch64, Windows x86_64 and publish jobs successfully with the
  65-test WebRuntime and 9-test script suites. All downloaded artifacts matched
  `SHA256SUMS`. The published Windows executable rendered the 1080p import-map/dynamic
  project to complete-file SHA-256 `c2c7dd…d3cf`, identical to every inline and modular
  control. RC8 includes scoped/dynamic import maps and the portable Canvas font
  fallback. External maps, integrity, package maps, remote modules and broader external
  project acceptance remain open. No model ran and token evidence is unchanged.
- Local external `<script type="importmap" src="...">` files now load before modules,
  and their addresses resolve relative to the map file directory. The external-map
  regression passes with WebRuntime **66/66**, script boundary **9/9** and strict
  Clippy. This support is after RC8. Integrity metadata, package maps, remote mapped
  modules/maps and broader external-project acceptance remain open. No model ran and
  token evidence is unchanged.
- Import-map integrity metadata now verifies local module bytes in the Loader before
  source declaration. SHA-256/384/512 SRI tokens are supported and the strongest
  algorithm wins when multiple are listed; valid metadata loads and a changed digest
  rejects with an explicit integrity diagnostic. Entry modules are verified before
  declaration as well as imported modules. WebRuntime passes **67/67**, script
  boundary **10/10**, strict Clippy. Dependency integrity is in RC9; entry validation is
  after RC9. Package maps and remote mapped modules/maps remain open.
- `v0.1.0-rc.9` was the previous public prerelease. Release run 53151137158 completed all
  Linux x86_64, macOS aarch64, Windows x86_64 and publish jobs with WebRuntime **67/67**
  and script boundary **9/9**. All three downloaded archives matched `SHA256SUMS`; the
  published Windows binary verified the SHA-384 module-integrity fixture and emitted
  the expected preview. RC9 contains external import maps and SHA-2 integrity. Package
  maps, remote mapped modules/maps and broader external-project acceptance remain open.
  No model ran and token evidence is unchanged.
- `v0.1.0-rc.10` is now the current public prerelease and adds entry-module SRI
  validation. Attempt 1 completed Linux/Windows; GitHub cancelled macOS after 15 minutes
  waiting for runner allocation. Standard `rerun-failed-jobs` attempt 2 reran only macOS
  and publish, both succeeded. All downloaded archives matched `SHA256SUMS`; the
  published Windows binary passed the entry-integrity fixture and emitted the expected
  preview. WebRuntime is 67/67 and script boundary 10/10. No model ran and token
  evidence is unchanged.
- The published RC10 Windows binary was rerun through 640x360, 1280x720 and 1920x1080.
  Quality, bytes and encoded hashes are identical to RC7 while all gates pass. Observed
  medians were **1,099 / 1,578 / 2,252 ms** versus HyperFrames 9,083 / 9,338 /
  10,855 ms. Ratios remain batch-dependent. All three JSON files bind executable
  `31f33e163207dae98f4a244e9547917c03f4fe35e04b7f6841fd6c559109595a`.
  No model ran and token evidence is unchanged.
- `v0.1.0-rc.11` was the public prerelease that packaged the module quickstart.
  Attempt 1 completed Linux/Windows while macOS again cancelled before runner allocation;
  rerun-failed-jobs attempt 2 recovered macOS and publish. All downloaded archives
  matched `SHA256SUMS`. The extracted Windows package contained the import-map example
  and its binary rendered 24 frames at 640x360, 80,145 bytes, confirmed by FFprobe. No
  model ran and token evidence is unchanged.
- A zero-dependency `examples/web-importmap/` quickstart now ships in the packaging
  tree. The published RC10 Windows executable rendered its inline `@demo/draw` module
  to a 24-frame 640x360 H.264 MP4 (80,145 bytes, FFprobe verified). Packaging dry run
  contained 10 archive entries and nine manifest files. RC10 archives predate this
  addition; next RC includes it. No model ran and token evidence is unchanged.
- `rweave doctor` now emits versioned `renderweave.doctor.v1` JSON with product/target
  identity, compiled rendering/media/module capabilities, FFmpeg/`libx264`/AAC readiness,
  and explicit `package_maps` plus `remote_mapped_bare_modules` boundaries. Encoder rows
  are parsed by name, with positive and negative unit regressions, and the CLI suite passes
  2 binary unit plus 15 integration tests with package-scoped strict Clippy. Full
  workspace all-targets Clippy still stops on an unrelated existing 105-line test. This
  improves install preflight after RC11; no throughput or token claim changed and the
  planning index remains about 99%. See `docs/results/doctor-capability-contract.md`.
- `v0.1.0-rc.12` is now the current public prerelease. All four jobs succeeded in
  attempt 1, including macOS after roughly ten minutes waiting for a runner. All three
  downloaded archives matched `SHA256SUMS`; the extracted Windows binary reported
  `renderweave.doctor.v1`, found FFmpeg 9.1 with `libx264` and AAC, and retained its
  capability/unsupported report with FFmpeg absent. No model ran or token claim changed;
  the planning index remains about 99%. See `docs/results/release-v0.1.0-rc.12.md` and
  `docs/release-policy.md` for the tightened candidate-release cadence.

## Next engineering gates

1. Run the remaining five official HyperFrames registry projects individually, recording the
   first missing platform capability, migrated project hash, reference frame and quality
   delta before adding another aggregate pass-rate claim.
2. Turn the successful local GSAP/font migration recipe into documented, licensed project
   tooling and keep unrestricted network disabled by default.
3. Add those external acceptance cases to release gates, then revisit four-dimension
   completion and the rolling stable-release date from measured pass rates.

## Quality contract

Performance claims must name the command, fixture, resolution, frame count, hardware,
toolchain, adapter/backend and renderer/encoder versions. RGBA kernels, raw frame caches and complete MP4
pipelines are reported separately. Token counts based on a tokenizer are labelled as
payload counts; model reasoning and retry costs require model trials.
