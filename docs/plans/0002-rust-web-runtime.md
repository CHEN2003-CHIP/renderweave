# Rust Web Runtime implementation plan

## Objective

Replace Chromium as RenderWeave's normal rendering engine without hiding the
compatibility cost. A renderer counts as a substitute only when unmodified target
projects render correctly; a native fast path is an optimization, never a requirement
for users to rewrite input.

## Non-negotiable acceptance gates

1. Render unmodified HyperFrames projects and report the exact supported version/commit.
2. Compare decoded frames against a pinned Chromium oracle on a public corpus. Report
   SSIM/PSNR by feature, not one aggregate score over easy pages.
3. Report separate metrics for static HTML/CSS, CSS animation, GSAP/DOM, Canvas, WebGL
   and Three.js.
4. Match output container/codec behavior before speed comparisons; a faster incomplete
   render is a failure.
5. Measure peak RSS, private GPU memory, cold/warm wall time, frames/second, cancellation
   latency and crash recovery under equal concurrency.
6. Count unsupported features explicitly and forbid silent rendering differences.

## Architecture

```text
source project + resources
        |
        v
stable document/resource snapshot
        |
        v
RenderWeave Web Runtime (Rust)
  DOM + CSS cascade/layout + text + JS/DOM APIs + Canvas/WebGL adapters
        |
        v
display list -> Rust CPU/GPU backend -> frames -> FFmpeg
        |
        +--> capability report, pixel oracle, memory/render telemetry
```

The runtime is a headless Web renderer. Browser UI, profiles, extensions, password
management, normal navigation and unrelated platform services are outside its scope.
Full standards coverage remains the long-term correctness contract.

## Component strategy

- Evaluate and reuse modular Rust engines before writing new parsers: Blitz/Stylo for
  DOM and CSS, Taffy for box layout, Parley for text, Vello CPU/GPU and wgpu for drawing.
- Keep a strict adapter boundary. A dependency must not leak windowing, event loops or
  platform UI into headless frame rendering.
- JavaScript requires a real standards-capable engine plus DOM/Web APIs. Benchmark V8,
  QuickJS and Boa against the supported GSAP/script corpus; do not select by language
  purity alone.
- Canvas, WebGL and WebGPU are separate compatibility protocols. A rasterizer alone is
  not a DOM Canvas implementation.
- Native modules are selected only after corpus and memory gates pass. Chromium remains
  the compatibility oracle until then.

## Deliverable phases

### Phase A: ordinary HTML/CSS renderer spike

Create an isolated `renderweave-web` crate that accepts regular HTML with classes, CSS
selectors, variables and Flex/Grid layout. It must produce an offscreen RGBA frame without
opening a window and without requiring `data-rw-id`.

Exit evidence: a headless test renders a regular semantic HTML/CSS document, verifies
pixel regions, and records process RSS/time against a pinned Chromium page.

### Phase B: native animation timeline

Drive CSS animations, transitions and Web Animations at explicit timestamps. Separate
layout invalidation, paint invalidation and compositor-only animation. Frames must be
deterministic without wall-clock sleeps.

### Phase C: scripted DOM runtime

Embed a JavaScript engine with a headless DOM/event/timer implementation. Start with a
GSAP compatibility corpus under virtual time. Add DOM inspection/mutation and structured
errors before arbitrary network-capable page execution.

### Phase D: Canvas and GPU Web APIs

Implement Canvas 2D, then WebGL/WebGL2 and WebGPU API semantics over Rust graphics
backends. Use feature-by-feature conformance scenes and shader output hashes. Keep GPU
readback and encoder paths pinned by adapter profile.

Current status: the first Canvas 2D vertical slice is live through `tiny-skia` and the
Blitz custom-widget path. It supports solid-color rectangles, paths, arcs, transforms,
save/restore, clipping, compositing, ImageData read/write, linear gradients,
zero-inner-radius radial gradients, dashed strokes, canvas/image `drawImage`, local and
base64 data-URL image decoding, and one-line solid system-font `fillText`/`measureText`,
with exact-pixel tests in `headless.rs`. It does not yet cover web fonts/complex
shaping/stroked or gradient text, video/ImageData drawImage sources,
source-rectangle drawImage, network/blob images, non-zero radial inner radii,
shadows, patterns or Path2D. `getContext('webgl')` now returns a real Rust-backed context;
WebGL2/WebGPU still return an explicit capability gap. These are real gates, not an
implied replacement for browser Canvas/Three.js compatibility.

The WebGL 1 vertical slice now covers `clearColor`, color masking, scissor clipping,
`clear`, `readPixels`, viewport mapping, BLEND/FUNC_ADD modes, typed `WebGLBuffer` uploads
and sub-updates, 16 vertex attribute slots, selected typed/normalized attribute formats,
RGBA texture uploads and typed uniforms. The legacy pass-through rasterizer remains a fast
path. A new `renderweave-glsl` crate lifts GLSL ES 1.00 syntax to the Naga GLSL frontend and
executes the resulting typed IR in Rust, including vectors, matrices, local variables,
helper calls, branch/loop control, `discard`, selected math built-ins and reflection.
Unmodified Three.js 0.160 now executes a real `BufferGeometry + MeshBasicMaterial` page:
renderer initialization, clear, camera projection, vertex/fragment programs and a green
triangle on the Vello surface are verified by `tests/three.rs`. The same gate now uploads a
real `DataTexture`, uses the generated `USE_MAP` shader, interpolates UV varyings with
perspective correction and samples RGBA8 texels through sampler unit bindings. DOM texture
uploads accept Canvas, ImageData and decoded Image sources with flip-Y and premultiply-alpha
unpack state, and RGBA8 typed-array/DOM-source `texSubImage2D` updates arbitrary sub-rectangles.

This is still a single-material gate. RGBA8 mip generation is stored by the texture object;
remaining work includes LOD/minification sampler selection and more sampler/pixel formats,
framebuffer attachments, general blend
equations/topology edge handling, broader GLSL built-ins, WebGL2/WebGPU, GPU acceleration
for arbitrary WebGL states and a larger Three.js corpus. The opt-in fragment prototype
below covers one restricted state and is not yet a general WebGL GPU backend.

The fragment executor now compiles straight-line Naga functions to a flat instruction plan
with pooled value registers and statically resolved places. A dependency pass caches pure
uniform/constant operations and helper calls once per draw while recomputing varying inputs,
texture samples and other dynamic results. Unsupported statements and expressions fall
back to the complete tree interpreter. On the 160x90 Three.js texture gate
the new path reduces the 30-frame median from 944.68 ms to 338.72 ms with the same final
pixel hash; the full Rust path is 392.11 ms versus 487.57 ms for the recorded Chrome
SwiftShader boundary, while steady-state frames remain slower. Borrowed varying slices,
inline argument containers and draw-scoped interpolation scratch removed repeated heap
allocation per pixel; reachable straight-line helpers are then expanded into the entry
register frame before invariant analysis. Structured `if`/`else` and `discard` now compile
to jumps; loops compile to bounded back-edges with `break`, `continue` and `break_if`.
Plans with control flow conservatively disable cross-fragment caching. The interpreter
fallback refreshes its expression cache on each loop iteration. Switches compile to
case-dispatch jumps with ordered fall-through and a late default. Runtime indexing of
vectors, matrices, structures and arrays compiles to dynamic-place loads and stores.
Typed dynamic registers remain the next CPU fallback improvement.

An optional `gpu` feature adds `wgpu 31` over the cloned, validated Naga fragment module.
`renderweave-web` enables it; standalone `renderweave-glsl` keeps it off by default.
Hardware execution is explicit through `RW_GPU_FRAGMENTS=1` and currently admits only one
triangle with full viewport, no blend/stencil/scissor/color-mask writes and a depth buffer
known to pass. Other states retain CPU execution. On the RTX 4060 Vulkan discrete adapter,
1280x720 GPU median total time across seven release runs after direct color/depth frame
composition was 1,704.56 ms versus
20,064.13 ms for the CPU path and 2,413.82 ms in the recorded Chrome SwiftShader run;
warm GPU frames were 20.9x faster than CPU. GPU/CPU SSIM was 0.9999706 with 99.8456%
exact RGB samples, so edge coverage is not yet pixel-identical. Blending, stencil,
multiple draws and dedicated VRAM accounting remain open. A resource-reuse experiment
regressed the 30-frame runtime to 1,799–1,870 ms and was reverted. Blend/mask/scissor
admission was also reverted after an exact-pixel fixture exposed the CPU inclusive-edge
versus GPU coverage-policy difference. The next GPU stage must pair a defined edge rule
and tolerance corpus with any state expansion or new persistence strategy. An explicit
`RW_GPU_RECONCILE=1` CPU coverage coordinator now reproduces the exact-pixel fixture by
shading only mismatched edge pixels, at roughly 3–5 ms per warm 1280x720 frame; the fast
default remains GPU-native coverage until broader conformance expansion is ready.
Reconciled mode now also admits blend, additive blend, color masks and scissor through
the CPU compositor, and corrected GL-to-WebGPU depth conversion (`(z+w)/2`) lets later
CPU draws compare against GPU-written depth. All 29 WebRuntime headless tests pass with
`RW_GPU_FRAGMENTS=1 RW_GPU_RECONCILE=1`; the narrow fast default remains unchanged.
The coordinator also handles multiple triangles inside one draw (strip/fan-expanded) when
depth, blend and culling are off, using CPU coverage union and last-covering-triangle
replay only for edge mismatches. Independent multi-draw batching remains open.
Single-triangle stencil references, value/write masks and per-face func/operations run in
the reconciled CPU compositor after GPU fragment evaluation. A separate-face pixel test
covers front/back selection, REPLACE/INVERT, stencil-fail updates and different write masks;
the full 29-test headless suite passes under GPU+reconcile, while the fast default still
rejects stencil. Reconciled admission now also accepts a single triangle against a
non-clear CPU depth buffer; the CPU compositor applies the depth comparison and writes.
A dedicated pixel test establishes a near depth, makes a farther draw pass stencil while
failing `LESS`, and verifies that depth-fail REPLACE updates stencil without changing color
or depth. Within the WebRuntime, each independent draw still submits and reads back
separately.

On the eight-layer Three.js depth fixture, five 640x360 release pairs measured a reconciled
total median of 1,184.75 ms versus 3,421.22 ms CPU (2.89x), with 7.90x lower warm-frame
median. Three 1280x720 pairs measured 2,283.85 ms versus 13,184.70 ms (5.77x total,
5.88x render-only, 8.54x warm-frame). Hardware interpolation is not byte-identical: at
640x360, 0.390% of pixels differed, almost all by one 8-bit level; rare large outliers hit
adjacent nearest-neighbor texture texels. A low-level `GpuBatch` API now shares one
submission and device wait across independent draws while preserving separate readbacks;
three 1280x720 uniform-shader pairs measured 8,123.62 ms individually versus 7,769.83 ms
batched (4.36%) with identical checksums. It is not connected to WebRuntime scheduling
because deferred coverage/state snapshots are not justified by that modest return.
The real Three.js 0.160 `MeshNormalMaterial` gate found two frontend gaps: Naga rejected
legal precision qualifiers on depth-packing helper parameters, and `gl_FrontFacing` was
incorrectly treated as a vertex-transfer varying. Use-site precision qualifiers are now
stripped while precision statements remain; fragment builtins are supplied by wgpu.
Four 1280x720/ten-frame release runs measured 3,231.76 ms Rust CPU versus 1,056.78 ms
GPU+reconcile (3.06x total, 3.17x render, 9.54x warm) with the same final hash. One
Chrome SwiftShader run totaled 646.79 ms but used only one-pixel `readPixels` completion,
so it is not an equal full-frame boundary and remains faster on this fixture.
Fixed-length scalar/vector uniform arrays are now reflected with WebGL `name[0]`, true
element count and base type. Flat float and integer vector-array uploads reach the CPU
VM as nested `Value::Array`; GPU packs valid 16-byte-stride arrays and falls back before
validation for unsupported layouts. The 29th WebRuntime test covers CPU and GPU pixels.
Composite uniforms are expanded to active leaves such as
`directionalLights[0].direction`; CPU rebuilds nested `Value::Struct/Array`, and GPU
packs member offsets and array stride into one buffer per global. Boolean uniforms are
lowered to uint plus `(value != 0u)` uses before Naga parsing, with unsigned scalar and
vector WebGL setters implemented. The real `MeshLambertMaterial` ambient + directional
gate now passes CPU and GPU+reconcile. Four 640x360/ten-frame release pairs measured
11,040.77 ms CPU versus 822.49 ms GPU total (13.42x), with warm frames 1,104.38 versus
10.13 ms (109.06x) and the same final hash. Chrome SwiftShader totaled 610.93 ms with
its one-pixel completion boundary and remains faster on this fixture.
Real `MeshPhongMaterial` with specular/shininess and two PointLight structs now also
pass CPU/GPU gates. The multi-light GPU scene uses two stride-48 records; debug agreement
was within one 8-bit level and a single 640x360 release pair measured 20.28x total and
21.51x render speedup over Rust CPU. Scalar/vector smoothstep support adds a passing real
SpotLight gate with one stride-64 record, and real StandardMaterial BRDF passes both
paths with at most one-level rounding. PhysicalMaterial exposed cross-fragment leakage
of mutable private globals in the reused CPU runtime. Runtime creation now snapshots
post-uniform global defaults, evaluates global initializers and restores the snapshot at
each interpreter/VM entry call. Physical clearcoat consequently matches GPU within one
level (202/200/196 differing pixels) and passes the real Three.js gate. Hardware
offscreen rendering, point/spot/VSM shadows, comparison samplers, WebGL2 and broader
public corpora remain open. A lit textured Standard PBR
gate combines DataTexture sampling, `vMapUv`, non-comparison sampler bindings and light
structs with at most one-level CPU/GPU differences. CPU rasterization now supplies
analytic varying derivatives through Private globals, locals and helper arguments;
derivative shaders bypass the compiled VM. The normal-map probe also exposed two
backend integration faults: framebuffer derivatives are Y-down while WebGL `dFdy` is
Y-up, and GPU coverage reconciliation evaluated recovered fragments without derivative
state. Translating `dFdy(expr)` to `-dFdy(expr)` in the shared GLSL path and reusing the
CPU perspective-derivative helpers in reconciliation make both backends agree within one
channel level on every tested frame. At 160x90 the final frame reaches 48.315 dB (CPU,
10 differing pixels) and 48.303 dB (GPU+reconcile, 48 differing pixels) against the
Chrome SwiftShader screenshot; the residual is confined to coverage boundaries. Normal
maps are admitted with that measured boundary tolerance.

Directional PCF shadows add a Rust CPU framebuffer with an RGBA8 texture attachment,
DEPTH_COMPONENT16 renderbuffer, bottom-up GL storage, depth-tested draws and readback.
Three.js sampler arrays lower to separate texture/sampler bindings; sampler helper
parameters become explicit pairs; matrix uniform arrays carry light-space transforms.
The probe also found the interpreter's reversed step(edge, x) operands, now covered by a
unit test. The 160x90 three-frame fixture matches the Chrome 159 SwiftShader final
screenshot at zero differing pixels. This admits the twelfth real Three.js scenario
through the CPU path only. Its debug timing is not a speed claim; hardware offscreen
execution and the remaining shadow variants are still open.
End-to-end batching, persistent
resources that beat reallocation and native GPU stencil/partial-depth pipelines also
remain open.
An `Rgba8Unorm` fast-target experiment was also reverted: despite half the readback bytes,
three 1280x720 runs regressed to 1,939.68–2,044.88 ms and 39–52 ms warm frames, so the
RGBA16Float path remains faster on the measured adapter.

Local/base64 DOM `<img>` elements now preload into the same decoded Rust image registry
and paint through a Blitz intrinsic-size widget with CSS scaling; changing `src` triggers
new layout damage. Canvas `drawImage` consumes both Canvas backing stores and standalone
decoded `Image` objects. Network/blob resources, `picture/srcset`, background images and
SVG image rasterization remain open.

### Phase E: compatibility controller

Admit projects only when their feature manifest is supported. Until native coverage is
sufficient, route complex projects to a pinned Chromium fallback and label the backend in
every response. Persist semantic diffs so supported scenes migrate to Rust without user
changes.

## Initial implementation split

- `renderweave-web`: HTML/CSS document headless renderer spike and capability manifest.
- `renderweave-ir`: stable semantic edits and revisions; not the browser DOM itself.
- `renderweave-render`: native primitives and later shared display-list backends.
- `renderweave-encode`: format-neutral direct frame consumer.
- `renderweave-agent` / MCP: backend-neutral inspection, planning and rendering.

The existing explicit-subset importer remains a deterministic reference path. It is not
the compatibility target and must not be marketed as a HyperFrames replacement.

## Implementation status

Phase A spike is implemented in `crates/renderweave-web`: ordinary HTML with class
selectors, CSS variables, Flex, Grid, border radius, box shadow and installed fonts is
laid out by Blitz/Stylo/Taffy/Parley and painted offscreen by Vello CPU. `rw-web-probe`
emits its RGBA result as a probe PPM and reports the selected backend.

Phase B begins with `render_html_at_time`: the document is initialized at time zero and
CSS animations are sampled at an explicit seconds value without real-time playback.
Tests assert different pixels at 0, 0.5 and 1 second and byte-identical re-rendering at
the same timestamp. Memory figures remain provisional until process-tree and GPU
accounting are compared against a pinned Chromium oracle.

The first single-frame oracle is recorded in `docs/results/web-runtime-oracle.md`.
On the 1280x720 ordinary Flex/Grid page the Rust probe peaked at 17.2 MB working set
versus 518–565 MB for Chromium's sampled process tree; SSIM was 0.9807. These CPU
single-frame results do not yet establish video throughput or JavaScript compatibility.

Phase C starts with the isolated `renderweave-script` crate. RQuickJS/QuickJS-NG executes
ECMAScript and exposes both `performance.now()` and `Date.now()` through one explicit
virtual millisecond clock. Virtual timers and animation-frame queues use deterministic
due-time ordering, cancellation and a bounded callback count. Promise and
`queueMicrotask` jobs drain after every script and timer callback; unhandled rejections
surface with their stack. Document initialization now executes classic inline and local
`<script src>` elements in order, dynamically inserted classic scripts run from a bounded
host queue with element load events, and deferred local ES modules load relative import
graphs once in dependency order. Bare/remote modules, import maps and the exact
parser-blocking/network lifecycle remain open.

The Blitz DOM bridge now covers tree mutation, attributes/classes, text and HTML
serialization, inline declarations, dynamic computed styles and CSSOM geometry. The
implementation is split between host functions in `src/dom.rs` and browser-shaped
wrappers in `src/dom_bootstrap.js`. Inline writes update the canonical `style` attribute
through Blitz's CSSOM parser, so computed style, serialization and paint remain one
source of truth. The headless suite covers real layout, transformed ancestor/descendant
geometry, DOM mutation, event bubbling, document lifecycle/script order, Canvas pixels
and microtasks.

The first real GSAP gate now passes: unmodified `gsap.min.js` 3.15.0 loads, reads the
cascading computed `translateX(10px)`, and a paused timeline targeting `x:90` moves the
laid-out CSSOM box `30 -> 70 -> 110` while producing three distinct Vello frames.
`tests/gsap.rs` runs this gate against a SHA-256-verified external download in CI.
General GSAP plugins, callbacks, ticker, SVG and text effects remain active work.

`WebDocument` now retains parsing, styled/layout DOM, font state and the Vello CPU
renderer across explicit timestamp samples. A 1280x720, 30-frame CSS animation probe
measured 5.9 ms initialization and about 16.4 ms warm render time per frame (excluding
disk writes and video encoding). Those figures predate the full DOM bridge and are not
an MP4 or HyperFrames speed-up claim. Canvas 2D now has a verified pixel path including
gradients and dashes; the next work items are Canvas text/images/shadows, script parser
lifecycle/module graphs, a broader same-protocol Chrome/HyperFrames corpus, then
WebGL/WebGL2.

The first multi-frame scripted page gate is recorded in
`docs/results/web-gsap-benchmark.md`: 1280x720, 30 frames, real GSAP 3.15. Across three
warm trials Rust median init + render was 714 ms versus 1554 ms for Chrome warm CDP
capture (2.18x), with 130.8 MB versus 555.4 MB sampled peak working set and SSIM
0.992999 / average PSNR 34.26 dB. This is a Chrome capture comparison on one page. It
does not include video encoding for Rust, excludes HyperFrames/Node overhead on the
Chrome side, and is not evidence of whole-tool superiority or complete compatibility.

Token accounting is also deliberately separated. The existing native Scene agent path
has a verified 84.0% payload reduction for one semantic edit. Its first five-trial,
single-model follow-up measured 14,564 total and 85 output tokens for a semantic patch,
versus 15,203 total and 424 output for rewriting the equivalent HyperFrames HTML source.
Fixed Codex context dominates total input, so the measured total reduction is 4.2% while
output falls 80.0%. These values cover one tiny no-tool edit. The arbitrary-HTML Rust
runtime itself still has no token advantage evidence; multi-file tool workflows, retries,
multiple models and rendering success remain required before a general token claim. The
first real workspace-tool follow-up succeeded 6/6 but used 94,092 total tokens for native
patch versus 74,002 for direct HyperFrames editing: output was 7.1% smaller and wall time
12% faster, while total tokens were 27.1% larger. Exposing the patch schema in CLI help
removed a costly binary-discovery loop. A direct structured MCP arm then succeeded 5/5
with one tool call per trial at a 29,907 total-token median, 68.2% below shell CLI patch
and 59.6% below tool-based HyperFrames source editing. This is the first verified
end-to-end tool token benefit, bounded to one tiny edit and one model; multi-node,
retries, cross-model and render-success trials remain open. A two-node/two-property
`patch_nodes` follow-up also succeeded 3/3 with a 30,614 total-token median versus
307,355 for direct HyperFrames CSS editing: 90.0% fewer total tokens, 89.1% fewer output
tokens and 6.20x lower wall time, with one median MCP tool call versus 14.
Five failed-call recovery trials then forced a missing-node MCP error followed by a
corrected call: all 5/5 recovered with no partial output, a 45,255 total-token median and
two calls. Retry cost was about 15.3k tokens over immediate success and is counted rather
than hidden.
MCP also exposes `render_preview`, backed by the deterministic Rust rasterizer and PNG
encoding without FFmpeg. Five edit-then-render tasks all succeeded with two MCP calls,
a 45,513 total-token median and decodable 160x100 PNG output; raster elapsed was below
the receipt's 1 ms resolution. This validates the native edit-to-rendered-artifact loop.
A later three-pair matched task supplied portable FFmpeg 9.1 and required both systems to
deliver a decoded 160x100, 10-frame H.264 MP4. MCP `patch_scene` plus `render_scene` used
a 44,748 total-token, 393-output, two-call and 15.0-second median; HyperFrames 0.10.81
editing plus its actual CLI render used 91,787, 1,055, eight and 30.6 seconds. Both arms
succeeded 3/3 with stable per-arm hashes. A `deepseek-flash` repetition also succeeded
6/6 and reduced total tokens 34.92% and wall time 2.61x. Expanding to a 27-node/7.1 KB
HyperFrames source with two edits and 24 preserved tiles completed 12/12 across both
models: pro used 44,873 versus 105,527 median total tokens (2.64x wall time), flash used
60,293 versus 161,699 (62.71% and 2.98x). Multi-file, long and media-heavy compositions
remain open; formal runs used full process permissions because Chrome cannot launch
inside the nested Windows workspace sandbox.
A `deepseek-flash` cross-model run then completed 12/12 tool trials. MCP reduced total
tokens 55.2% for single edits and 52.5% for the atomic two-node batch versus tool-based
HyperFrames source editing, with output reductions of 85.1% and 77.6%. Absolute totals
differ by model cache behavior, but the direction reproduces beyond `deepseek-v4-pro`.
The 27-node/6.8 KB large-scene follow-up completed 6/6 and kept MCP at a 30,725
total-token median with one median call, versus 233,763 and 10 calls for editing the
5.8 KB HyperFrames source: 86.9% fewer total tokens and 9.41x lower wall time. All 24
additional tiles were preserved.
