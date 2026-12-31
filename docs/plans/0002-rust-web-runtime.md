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
screenshot at zero differing pixels. This admitted the twelfth real Three.js scenario;
the initial debug timing was a correctness observation rather than a speed claim. The
later hardware offscreen result recorded below supersedes that CPU-only boundary for the
pinned fixture; the remaining shadow variants are still open.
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

The directional PCF shadow scenario now closes the first hardware offscreen loop. With
explicit GPU fragment admission and reconciliation, the 64x64 RGBA-packed shadow map,
Lambert receiver and projected caster all compile and execute through the RTX 4060
Vulkan backend. GPU-only IR normalization fixes two real interoperability gaps without
changing CPU semantics: a 24-byte Three.js struct-array stride is aligned to 32 bytes
and later members are moved to their new offsets, and absent GLSL sampling metadata is
made explicit where generated vertex WGSL uses center interpolation. Reusing the same
offscreen renderer and depth-tested multi-triangle pipeline for the shadow map is the
first end-to-end proof beyond single-screen fragment samples.

Three 640x360, three-frame release pairs retained every sample. Median three-frame render
time fell from 37,145.253 ms on Rust CPU to 761.969 ms on GPU+reconcile (48.75x; median
paired ratio 49.03x); median warm frames fell from 12,308.124 ms to 18.100 ms (680.03x).
The first GPU frame takes about 720 ms to construct pipelines, so a single-frame job
would not show this return. Every final GPU channel is within one 8-bit level of CPU,
with 76,672 of 230,400 pixels changing at that tolerance; this is a one-level rounding
boundary rather than a pixel-identity claim. All 12 Three.js gates and all 31 WebRuntime
headless gates pass with GPU+reconcile enabled. Raw records are in
`docs/results/three-shadow-gpu-benchmark.json`. General mixed-state offscreen batches,
native comparison samplers, point/spot/VSM/cascade shadows and end-to-end HyperFrames
replacement remain open; this backend gain does not add a new token claim beyond the
separately established semantic-edit and MCP trials above.

The next renderer slice moves common transparency onto the GPU without weakening the
CPU contract. SourceOver and Additive pipelines are constructed lazily, preserving the
startup cost of opaque programs. Native composition uses a dedicated normalized RGBA8
target initialized from the current premultiplied canvas bytes, so hardware blend results
are quantized at WebGL's output width and do not need the opaque path's RGBA16F target.
Scissor is applied by the render pass. The DOM bridge now accepts the distinct
`blendFuncSeparate` tuples Three.js emits for normal and additive materials and continues
to reject factors that cannot be represented by the CPU reference.

The paired fixture contains twelve transparent `MeshStandardMaterial` cards and 24
triangles. At 640x360/three frames, the final three release pairs retained CPU samples
from 40.5 to 40.8 seconds under visible host load. GPU samples stayed at 1.287-1.310
seconds, giving a ratio-of-medians result of 40,708.601 ms CPU versus 1,306.414 ms GPU
(31.16x) and warm frames 14,870.444 versus 192.342 ms (77.31x). About 900 ms of the first
GPU frame is lazy pipeline construction; later frames are 191.2-195.9 ms for all twelve draws.
This workload wins because the software Standard BRDF is expensive. A separate 160x90
`MeshBasicMaterial` probe regressed on GPU because repeated full-frame transfer dominated
its cheap fragment shader, so performance is not generalized to all blending.

Hardware rasterization and CPU barycentric coverage originally produced five contour
channels above 16 levels (maximum 121). A CPU coordinator now replays only pixels within
0.05 pixels of triangle edges using exact integer premultiplication in submission order.
The final frames differ in 32,253 of 230,400 pixels, almost entirely by one level; maximum
channel difference is two, mean absolute RGB difference is 0.051769, and no channel
exceeds two levels. They remain non-byte-identical. `RW_GPU_RECONCILE=1` continues to
select the complete CPU compositor, while `RW_GPU_FRAGMENTS=1` alone admits native blend
for opaque default targets with depth/stencil disabled and a full color mask. Offscreen
blend, depth/stencil blends, partial masks, arbitrary factors and general WebGL2 remain
open. Raw evidence is in `docs/results/three-native-blend-benchmark.json`; the new GPU
test and 31st WebRuntime test cover ordered triangles, additive saturation, scissor and
the Three.js separate-factor state. No new token claim is derived from this backend
work.

`GpuCompositor` subsequently retains the RGBA8 color/depth target allocation across
sequential draws while keeping the same per-draw seed, readback and CPU contour replay.
The PBR final-frame hash is byte-identical to the non-reused run and warm time stays near
192 ms, so target reuse is not credited for the PBR gain. A paired 160x90/15-frame
`MeshBasicMaterial` fixture isolates steady-state overhead: warm GPU frames measure
17.822 ms versus 22.417 ms CPU (1.26x), while the first GPU frame takes 707.7-744.4 ms
and total time is 983.046 ms GPU versus 374.009 ms CPU (2.63x slower for the short job).
This is a measured improvement over the earlier approximately 20.4-20.9 ms simple GPU
warm frame, and a measured negative total result caused by pipeline construction. The
next meaningful optimization is therefore deferred multi-draw submission or a reusable
pipeline cache, not merely more allocation caching. Raw basic-material samples are in
`docs/results/three-native-blend-basic-benchmark.json`.

The pipeline-construction bottleneck is now attacked separately from framebuffer reuse.
wgpu's persistent cache can accept initial data only through an unsafe creation API, so
the workspace-forbid-unsafe policy rules out claiming disk-cache support. The implemented
cache is process-local: normalized Naga IR is hashed with SHA-256, compiled pipelines are
held as `Arc<GpuPipeline>`, and at most 64 entries are retained with FIFO eviction.
Per-program `OnceLock` avoids repeated global lookups, while uniform storage, bindings,
vertices and readbacks remain independent per draw. A low-level integration test proves
that a second independently linked Program produces a cache hit rather than a compile.

`rw-web-three-repeat-bench` constructs and drops five complete Three documents in one
process and repeats the process three times. For PBR at 640x360, the first document's
first frame has a 892.809 ms median; frames after cache hits have a 230.362 ms median,
a 3.88x improvement. Every process observes cache hits 0,1,2,3,4 and misses 1,1,1,1,1,
and all documents retain the same pixel hash. For 160x90 basic material, the first frame
falls from 674.075 to 33.930 ms (19.87x), and the cache-hit GPU frame is 1.12x faster
than the CPU repeat arm at 37.881 ms. This finally makes the simple-material GPU path
faster per frame after cold compile, but a fresh one-document process still pays that
cold compile. Durable cross-process cache, safe backend cache APIs, explicit byte/VRAM
accounting and deferred multi-draw submission remain open. Raw records are in
`docs/results/three-pipeline-cache-benchmark.json`; token accounting is unchanged.

The next opt-in slice removes per-draw synchronization itself. `GpuCompositeSession`
uploads the initial canvas once, encodes consecutive native SourceOver/Additive draws
against one resident RGBA8 target and performs one submit/readback in `finish`. WebRuntime
flushes before snapshots, readPixels, clear, framebuffer binding or non-native draws, and
captures Program modules/uniforms plus sampled texture bytes per queued draw. Because a
loaded target no longer exposes sparse GPU coverage, CPU replay handles the union of
0.05-pixel contour candidates: when a pixel first enters the union it replays every queued
draw from the original destination through the batch end. The earlier prefix-only replay
was rejected after pixel auditing found down to 137-level errors when later interior draws
were omitted; full-suffix replay restores the measured maximum of two levels.

Three paired 640x360 transparent-PBR runs measured 30,488.768 ms CPU versus 957.724 ms
deferred GPU (31.83x total) and warm frames 10,212.874 versus 94.241 ms (108.37x). GPU
absolute warm time is about 2.04x below the per-draw target-reuse capture at 192.342 ms.
The final frame differs in 32,153 pixels, mean RGB channel difference 0.051602, maximum
two levels and no channel above two. At 160x90/15 basic-material frames, warm GPU work is
7.487 versus 22.455 ms CPU (3.00x), but first-use pipeline construction keeps total time
at 819.459 versus 365.828 ms. Deferred blending therefore remains behind
`RW_GPU_DEFER_BLEND=1`; the per-draw path and `RW_GPU_RECONCILE=1` CPU fallback remain.
Offscreen/depth/stencil batching, asynchronous overlap and VRAM accounting remain open.
Raw records are in `docs/results/three-deferred-blend-benchmark.json` and
`docs/results/three-deferred-basic-benchmark.json`; no token result changes.

The same session now admits opaque RGBA8 texture color attachments. WebGL stores FBO rows
bottom-first; the Web layer reverses them to the top-first session layout and reverses the
final attachment write. Binding a different framebuffer or calling `readPixels` flushes
the pending session before changing/reading state. The present pass uses one covering
textured triangle and therefore stays on the general GPU path.

`fixtures/web/three-blend-target.js` renders the twelve transparent Standard PBR cards
into a 640x360 RenderTarget with no depth/stencil and then samples it to the default canvas.
Three paired release runs measured 31,277.549 ms CPU versus 1,035.982 ms deferred GPU
(30.19x total) and warm frames 10,388.415 versus 108.580 ms (95.68x). GPU totals were
1,035.0-1,036.2 ms and first frames 816.5-820.8 ms. FBO row conversion, opaque attachment
writeback and texture presentation add about 14 ms to the default-canvas deferred warm
frame at 94.241 ms. Final frames differ in 27,985 pixels, mean absolute RGB difference
0.070880, maximum six levels; 336 channels exceed four and none exceeds six. This is a
separate boundary from the default canvas maximum of two because target contents pass
through RGBA8 texture sampling. Transparent FBOs, depth/stencil blending, renderbuffer
colors, mixed attachments and other filters remain open. Raw evidence is in
`docs/results/three-deferred-fbo-benchmark.json`; token accounting is unchanged.

Scripted rendering now has product entry points. `rweave render-web-preview` and MCP
`render_web_preview` share `ScriptedWebDocument`, accept an HTML input plus dimensions and
explicit time, write a PNG and return width, height, time, bytes, elapsed milliseconds and
an FNV-1a pixel hash. Under MCP `--root`, both paths pass input/output boundary checks.
Release tests invoke the actual CLI and stdio server and decode their PNGs; the MCP test
observes seven advertised tools in one session. A release GPU run rendered a scripted
Three.js transparent-PBR page to a 4,099-byte 160x90 PNG with hash `7c178168a6a0b37f`.
The new request+receipt payload measures 292 bytes / 98 `cl100k_base` tokens. This is a
compact protocol measurement, not a new model trial; it adds a usable preview surface
without claiming general authored-video or HyperFrames replacement. See
`docs/results/web-preview-tool.md`.

The video endpoint extends that product surface. `renderweave_encode::encode_rgba_frames`
accepts a source callback, validates tight RGBA length for each frame and owns FFmpeg
process creation, temporary-file cleanup and atomic MP4 publication. `rweave render-web`
and MCP `render_web` call `__rw_set_time(index / fps)` when a page defines it, then sample
Rust at the identical timestamp. A release GPU Three.js run produced a 4,776-byte,
four-frame, 160x90, 10 fps H.264 artifact; `ffprobe -count_frames` decoded four frames.
Release CLI tests pass 12/12 and MCP stdio tests discover eight tools and execute the video
call. `workers > 1` constructs independent documents in scoped threads, samples assigned
absolute timestamps and restores order through a bounded channel before FFmpeg. A 60-frame
light page measured 78 ms with one worker versus 65 ms with four (1.20x); both MP4s had
the same SHA-256 and decoded 60 frames. GPU one/two-worker four-frame artifacts were also
byte-identical. The two-worker video request+receipt measures 374 bytes / 119 `cl100k_base`
tokens (payload only). Resuming a killed FFmpeg encode, tile/frame reuse across edits and media-heavy
composition remain open; evidence is in `docs/results/web-video-tool.md` and
`docs/results/web-video-workers.json`.

Verified RGBA8 checkpoints now cover restart of the render stage. `renderweave-cache`
exposes a generic `RgbaCache` while preserving its LZ4 format, atomic writes and SHA-256
verification of decompressed pixels. Web video keys include source, dimensions, FPS, frame
index, cache version and GPU environment controls. Workers consult checkpoints before
document construction. Three cold/warm pairs on the 60-frame light page measured 89 ->
71 ms (1.25x, 60 hits/0 misses). The scripted GPU PBR job measured 914 -> 81 ms (11.28x,
4 hits/0 misses), with identical cold/warm MP4 SHA-256. Cache corruption tests verify a
miss and atomic repair. The mechanism resumes frame rendering, not a terminated FFmpeg
process; source changes invalidate the full video and imported module contents are not
recursively hashed. This dependency gap is now closed for local classic scripts, literal
static/dynamic module imports and local images; remote/data URLs retain runtime support
limits. Raw records are in `docs/results/web-video-checkpoints.json`.

Completed encoding artifacts add a second cache layer. The key extends the frame-cache
base with preset, CRF, audio content and FFmpeg path/length/mtime. A candidate is accepted
only when its SHA-256 sidecar matches the entire MP4 and the file has a valid `ftyp`; it
is then atomically copied to the destination. Missing or corrupt entries fall back to
normal rendering/encoding. Three light-page cold/artifact-warm medians were 91/2 ms
(45.5x); GPU PBR measured 935/2 ms (467.5x), both preserving exact artifact bytes.
Artifact hits mean verification and copy only, not render or FFmpeg execution. Raw data is
in `docs/results/web-video-artifact-cache.json`.
Artifact digesting and publication now stream through fixed 64 KiB buffers instead of
loading the whole MP4. Generic frame checkpoints use a shared LRU index with default
100,000-entry / 8 GiB limits; custom limits are supported and tested. Completed encoded
artifacts use a separate default 256-file / 32 GiB age-ordered policy that deletes paired
SHA-256 sidecars and protects the active key from the pruning pass.

Depth-aware transparent compositing closes the next native WebGL gap. A composite
session now owns persistent color and `Depth32Float` attachments. Cleared or depth-free
sessions receive a depth-only clear pass. Existing non-default CPU depth cannot be copied
into a depth format because wgpu rejects that operation; it is seeded safely with a
cached, color-free pipeline that rasterizes one screen-aligned instance per pixel and
writes the supplied depth. Each queued draw snapshots either disabled `Always` state or
one of WebGL's eight comparison functions plus `depthMask`; lazily compiled pipelines are
bounded by blend mode and depth state. Later render passes load rather than clear depth.
The captured CPU replay starts every contour-candidate pixel from the original depth and
applies the full ordered test/write sequence. Hardware depth is decoded with the color
frame and copied back into the active target buffer.

`fixtures/web/three-blend-depth.js` keeps real transparent Standard PBR materials with
`depthTest: true` and `depthWrite: false`. Three fresh-process 640x360/three-frame pairs on
the release RTX 4060 Vulkan path measured 30,082.090 ms CPU versus 1,030.330 ms deferred
GPU (29.20x total) and 10,035.090 versus 97.408 ms warm frames (103.02x). Every pair had
32,153 differing pixels, mean absolute RGB channel difference 0.051602, maximum two
levels and only 35 channels above one. Both pixel hashes match the earlier depth-free
deferred capture. Enabling read-only depth for this cleared depth buffer therefore kept
the output stable; observed median overhead against that separate capture was about 7.6%
total and 3.4% warm under differing host load.

The write path is covered independently. All 12 GPU integration tests pass, including
clear seed, custom seed, read-only compare, persistent write/readback and rejection of a
middle-depth fragment. A 160x90 two-frame paired smoke with `depthWrite: true` measured
1,467.766 ms CPU versus 919.382 ms GPU (1.60x total), 736.515 versus 31.399 ms warm
(23.46x), and maximum final channel difference one. This small smoke supports correctness,
not general throughput. Stencil blending, depth-texture attachments, partial color
masks, asynchronous submission and VRAM accounting remain open at that boundary. Evidence is in
`docs/results/three-depth-native-blend-benchmark.md` and its two raw JSON records. Backend
work adds no token claim beyond the separately measured semantic MCP/edit workflows.

Depth-enabled RGBA8 framebuffers now join that session. Their bottom-first color and
`DEPTH_COMPONENT16` renderbuffer rows are converted to top-down seeds before submission;
color and `Depth32Float` readbacks are reversed independently on writeback. Missing depth
attachments produce WebGL's effective disabled-depth behavior. A 640x360 Standard-PBR
scene rendered into a depth-writing RenderTarget then sampled to the default canvas
measured 31,757.107 ms CPU versus 1,059.729 ms deferred GPU (29.97x total) and 10,574.704
versus 101.625 ms warm frames (104.06x) over three release pairs. Final frames differ in
24,234 pixels, mean absolute RGB channel difference 0.069327, maximum six levels and no
channel above sixteen; this is the established RenderTarget quantization boundary.

`fixtures/web/webgl-fbo-depth-continuation.js` isolates the state handoff rather than
shader throughput. Two transparent native draws write different top/bottom depths; a
following opaque CPU-admitted draw must be rejected in the near region and accepted in
the far region. In-page `readPixels` assertions enforce both outcomes. At 64x64 the GPU
cold path is slower (702.466 versus 24.636 ms), warm time is 11.202 versus 12.100 ms, and
final CPU/GPU hashes are identical with zero differing pixels. The probe is shared with
the headless regression `webgl_fbo_deferred_depth_writeback_continues_on_cpu_path`.
Evidence is in `docs/results/three-depth-fbo-benchmark.md` and
`docs/results/webgl-fbo-depth-continuation.json`. Stencil, depth textures, other
renderbuffer formats and asynchronous queues remain open; token accounting is unchanged.

RGBA8 texture framebuffers now need not be opaque. Raw attachment alpha is preserved in
the top-down seed and reverse writeback, while the default premultiplied canvas keeps its
opaque-destination requirement. CPU FBO blending evaluates the same raw RGBA bytes as
hardware. Three paired non-opaque Standard-PBR RenderTarget runs measured 32,847.461 ms
CPU versus 1,039.838 ms deferred GPU (31.59x total) and 10,940.075 versus 98.109 ms warm
frames (111.51x). At clear alpha 0.25, final frames differ in 31,833 pixels, mean absolute
RGB difference 0.103222 and maximum nine levels with none above sixteen. A diagnostic
clear-alpha-zero run reached 27 levels because final unpremultiplication amplifies
intermediate rounding; it is retained as a boundary, not promoted as byte-close output.
Evidence is in `docs/results/three-transparent-fbo-benchmark.md`; no new token claim.

Fixed-function WebGL blending is now factor based rather than represented by one
`blend_additive` boolean. The bridge forwards source/destination RGB and alpha factors;
admitted `FUNC_ADD` tuples cover straight and premultiplied SourceOver/Additive, Multiply,
premultiplied Multiply, Screen and Subtractive. `GpuBlendMode::factors` feeds wgpu color
and alpha components and the CPU integer evaluator. Direct fragment rendering, FBO
writeback, per-draw contour correction and deferred full-suffix replay call the same
evaluator, including channel saturation and the distinct alpha equation.

`fixtures/web/three-blend-screen.js` uses Three.js `CustomBlending` with
`ONE, ONE_MINUS_SRC_COLOR` RGB and `ONE, ONE_MINUS_SRC_ALPHA` alpha. Three release pairs at
640x360/three frames measured 40,720.461 ms CPU versus 1,076.406 ms deferred GPU (37.83x
total) and 14,693.675 versus 99.590 ms warm frames (147.54x). CPU samples ranged from
34,894.762 to 40,901.375 ms and GPU totals from 1,045.962 to 1,081.106 ms. All pairs had
6,813 differing pixels, mean absolute RGB difference 0.010064, maximum one level and no
channel above one. All 13 release GPU tests pass; the new low-level case checks exact
Multiply and premultiplied-Additive bytes. The earlier SourceOver/Additive 160x90 smoke
retained its two-level maximum. Constant blend color, subtract/reverse-subtract equations,
min/max equations and arbitrary factor pairs remain explicit gaps. The legacy TinySkia
simple-triangle helpers still support only source-over/additive; shader-linked programs
use the general path. Evidence is in `docs/results/three-screen-blend-benchmark.md`; this
renderer work adds no token claim.

Blend admission now uses a complete constant-free `GpuBlendState`: four RGB/Alpha factors
and independent Add, Subtract, ReverseSubtract, Min or Max operations. `GpuBlendMode::Custom`
shares the hashed lazy pipeline cache with named presets. The DOM parses every standard
non-constant WebGL factor code and forwards separate equations. wgpu maps operations
directly; the CPU integer evaluator rounds scaled terms, performs the same saturated
operation per channel and feeds all direct, FBO and replay paths. Constant factors remain
explicit errors. The release GPU suite passes 14/14 with exact operation-byte tests.

`fixtures/web/three-blend-subtract.js` uses Three.js `CustomBlending` with Subtract RGB,
Add Alpha and `ONE,ONE` RGB factors. Three 640x360/three-frame release pairs measured
30,825.643 ms CPU versus 980.229 ms deferred GPU (31.45x total; paired median 31.54x) and
10,261.172 versus 93.976 ms warm frames (109.19x). Each pair differs in 6,196 pixels,
mean absolute RGB difference 0.009175, maximum one level and no channel above one.
Evidence is in `docs/results/three-subtract-blend-benchmark.md`; this is a renderer
performance result without deriving a new token claim.

Constant WebGL blend factors and `blendColor` now share the same generic recipe. Blend
color is clamped to normalized RGBA8, pipeline identity ignores only its dynamic value,
and each GPU render pass receives the actual wgpu blend constant. CPU factors use real
components or scalar alpha; wgpu represents constant-alpha-only RGB recipes by deriving
a gray constant vector. Mixing color-kind and alpha-kind constants in RGB is explicitly
rejected because one wgpu constant cannot encode both. Release GPU tests reach 15/15.

Three paired 640x360 constant-color Standard-PBR runs measured 30,794.661 ms CPU versus
974.676 ms deferred GPU (31.59x total) and 10,313.764 versus 93.858 ms warm frames
(109.89x). Each pair differs in 39,726 pixels, mean absolute RGB difference 0.061639,
maximum four levels, 275 channels above one and none above four. This bounded increase
is retained and explained as accumulated hardware constant-multiply rounding across
twelve draws. Evidence is in `docs/results/three-constant-blend-benchmark.md`; no new
token claim is derived.

Canvas2D now accepts the nine-argument source-rectangle form of `drawImage` in addition
to destination-only and destination-size forms. The bridge forwards eight numeric
coordinates; Rust maps the full premultiplied source through one affine transform derived
from source and destination rectangles. TinySkia backing-store bounds provide source
clipping, while the existing transform, clip, smoothing, global alpha and composite state
remain shared. Canvas and decoded Image sources use the same `draw_premultiplied_from`
implementation. The former rejection test now paints orange, green and yellow source
regions and asserts exact final-frame pixels after a cropped horizontal scale. All 33 CPU
WebRuntime headless tests pass. `fixtures/web/canvas-draw-image-crop.js` supplies a
two-frame functional probe; its debug timings are not treated as performance evidence.
A GPU-flag run passed the new FBO continuation and native blend tests but exposed one
pre-existing simple-triangle antialias threshold failure; that WebGL path is unchanged
by this Canvas2D slice. See `docs/results/canvas-draw-image-crop.md`.

Radial Canvas gradients now accept concentric non-zero inner radii. Color stops map from
the Canvas annulus parameter `(distance-r0)/(r1-r0)` into TinySkia's `distance/r1`
parameter; automatic endpoint colors pad both sides. Off-center two-circle conics with
`r0>0` remain explicit errors because TinySkia exposes only a focal start with zero
radius. `arcTo` derives the tangents of the circle inscribed by the current point and two
control points, tracks direction through the vector cross product, and appends cubic
Bézier segments. Negative radii are rejected in the bridge; zero/degenerate corners use a
line. The CPU WebRuntime suite passes 34/34 with direct pixel checks for radial inner,
middle and outer colors and four rounded-rectangle corners. The animated
`fixtures/web/canvas-ring-rounded.js` product fixture emits two distinct frames and 415
colors in its final frame. Evidence is in `docs/results/canvas-radial-arcto.md`; this is
visual coverage, not a new release-performance or token result.

`strokeText` now uses vector outlines rather than the Fontdue coverage bitmap. The cached
system-face record retains raw font bytes and the fontdb face index; TinySkia remains the
only rasterizer. `ttf-parser::OutlineBuilder` maps quadratic/cubic contours from font units
through `px/units_per_em`, the Fontdue pen position and a Y-axis flip. TinySkia strokes the
combined path with the normal paint, width, cap/join, dash, transform and clip state.
Gradient stroke paint already works through `PaintStyle::Gradient`; the following slice
then closed gradient fill. Tests assert solid red outline extent, a red-to-blue gradient outline, and
invalid-coordinate `IndexSizeError`; the CPU WebRuntime suite passes 35/35. The animated
`fixtures/web/canvas-stroke-text.js` title emits two distinct frames, 458 colors and both
warm/cool stroke coverage. Evidence is in `docs/results/canvas-stroke-text.md`; no release
performance or token claim is added.

Gradient-filled `fillText` now uses the shared vector glyph outline builder and TinySkia
`fill_path` with the existing gradient paint, winding fill rule, transform and clip.
Solid fill text keeps its cached Fontdue coverage-bitmap path so existing antialiasing and
performance do not change. A red-to-blue gradient `RW` headline is checked directly in
the rendered frame: 55 columns contain red-dominant pixels and 18 contain blue-dominant
pixels. The deterministic WebRuntime suite remains 35/35. The animated
`fixtures/web/canvas-gradient-text.js` headline emits two distinct frames and 300 colors
in the final frame. Evidence is in `docs/results/canvas-gradient-fill-text.md`; this is
visual coverage without a new release performance or token claim.

The later Rustybuzz stage in [canvas-text-shaping.md](../results/canvas-text-shaping.md)
replaced this Fontdue positioning for both solid and gradient text with one shaped
TinySkia vector path.

`createPattern` adds an owned `PaintStyle::Pattern` backed by a premultiplied TinySkia
Pixmap snapshot. Canvas and decoded Image sources are accepted for `repeat`; mutation of
the source after creation cannot change an existing pattern. The paint factory borrows
pattern pixels only for a draw and applies current image smoothing and global alpha;
fill/stroke identity and save/restore are preserved, and paths, strokes and vector text
all use the same shader. Tests tile a four-color Canvas at integer coordinates, verify
the second tile and object identity, mutate the source, and confirm existing/current
pattern regions remain identical. The deterministic headless suite now passes 38/38. The
animated patterned-text fixture emits two distinct frames and both source colors.
`CanvasPattern.setTransform` now accepts a finite `DOMMatrix2DInit`-shaped object and
stores its affine matrix with the owned pattern; TinySkia receives it as the pattern
shader transform. The same headless test verifies a two-pixel translation, 2x tile scale
on both axes and non-finite rejection. `repeat-x`, `repeat-y` and `no-repeat` synthesize
transparent repeat periods sized from the Canvas rectangle inverse-mapped through both
affine transforms; results are cached until transforms or dimensions change. A second
test verifies independent-axis tiling and translated no-repeat origin clipping. The CPU
suite passes 38/38. Safety caps are 65,536 per dimension and 64 Mi-pixels; larger mapped
periods paint transparent. Evidence is in
`docs/results/canvas-repeating-pattern.md`; no performance/token claim is added.

The Canvas bootstrap now provides DOMMatrix and DOMMatrixReadOnly for 2D affine matrices:
constructors from objects/6-or-16 arrays, short/long accessors, immutable and Self
translate/scale/rotate/multiply/inverse methods, transformPoint and float serializers.
Rust exposes the active TinySkia transform back to JS, so getTransform,
currentTransform, matrix-object setTransform/transform and CanvasPattern.setTransform use
the same six coefficients. A rendered-frame test maps a translated/scaled rectangle into
device space and verifies pixels; composition, inverse, rotation and immutability are
also asserted. setMatrixValue now parses CSS matrix()/affine matrix3d() strings and
rejects non-affine 3D/projective values. Full projective/3D methods and non-Z rotations
remain explicit gaps. Evidence is in
`docs/results/dommatrix-canvas-transforms.md`; no performance or token claim is added.
DOMPoint and DOMPointReadOnly now accompany the matrix types with 2D matrixTransform,
fromPoint, JSON fields and DOMPoint instances returned by matrix point transforms.

Canvas roundRect now normalizes scalar/1-4 radii, swaps corners for negative dimensions,
scales overlapping radii to fit and appends four optional tangent cubic-Bézier arcs into
the ordinary PathCommand stream. The first headless checks reject negative/empty radii;
rendered frames assert cyan rounded interior/exterior pixels and mixed [0,12] corner
behavior. The deterministic suite passes 41/41. The animated gradient/stroke card fixture
emits two distinct frames with 569 colors. Evidence is in
`docs/results/canvas-round-rect.md`; no performance or token claim is added.

An external Canvas oracle compared the 96x96 radial-gradient/rounded fixture at explicit
0.1 seconds against real installed Chrome 159 running headless with GPU disabled. Rust
and Chrome RGB frames produced PSNR 55.162 dB, MSE 0.198098, mean absolute channel
difference 0.048358, maximum 34, 19 channels over four levels and four over sixteen.
This supports visual proximity on a small independent rasterizer fixture; it does not
establish arbitrary-site compatibility or byte identity. Evidence is in
`docs/results/chrome-canvas-oracle.md`; no performance or token claim is added.

Canvas reset() now clears pixels/path/save state and restores default styles, font,
transform and smoothing. isPointInPath builds temporary TinySkia Mask coverage under the
active transform for Winding/EvenOdd rules; isPointInStroke rasterizes a temporary Pixmap
using actual stroke styling. Neither changes visible pixels. Rendered and API tests cover
rounded/transformed fills, stroke width, fill rules and red-to-transparent reset. The
deterministic suite passes 42/42. Path2D-based overloads remain explicit NotSupported;
evidence is in `docs/results/canvas-reset-hit-testing.md`; no performance/token claim.

Canvas PNG export is now available through `toDataURL` and asynchronous `toBlob`.
`CanvasSurface::encode_png` takes the ordinary snapshot (therefore flushing pending GPU
native blends), converts premultiplied storage to straight RGBA8 and uses the existing
image crate PNG encoder. Data URLs are deterministic base64 strings. Blob callbacks are
queued as microtasks and receive a compact binary Blob with PNG MIME type; unsupported
formats return `data:,` or null. Tests roundtrip a half-transparent RGBA fill through
data URL -> Image -> second Canvas -> getImageData, check the PNG signature and callback
error behavior. That PNG slice brought the deterministic headless suite to 38/38;
JPEG/WebP were then added below. Blob strings/text() now implement UTF-8 with replacement
decoding; a complete multipart/stream implementation remains
open. Evidence is in
`docs/results/canvas-png-export.md`; this is product capability rather than a new
performance or token result.

Canvas export now covers JPEG and lossless WebP as well as PNG through a shared
`encode_export(mime, quality)` boundary. JPEG writes premultiplied RGB as the browser's
transparent-on-black result, loses alpha and maps clamped `[0,1]` quality to the encoder's
1-100 range. WebP uses deterministic VP8L lossless RGBA and preserves alpha. The headless
suite decoded both data URLs through Image and verified JPEG black-composited RGB and
WebP straight RGBA, plus JPEG SOI and RIFF/WEBP Blob signatures. It now passes 39/39.
Lossy WebP remains unavailable in the current image encoder. Evidence is in
`docs/results/canvas-png-export.md`; no release-performance or token claim is added.

Canvas letterSpacing and wordSpacing are stored in DrawState and applied to every glyph
pen advance after SPACE/character respectively. DOM setters accept normal, unitless,
px, em, rem or percent finite lengths and ignore invalid replacements; relative units
resolve at assignment time using the current font or 16px root; getters serialize px. The same
positioned glyph sequence drives measureText, coverage fill, gradient vector fill and
stroke outlines, while save/restore/reset restore state. The headless metric/rendered
width test passes and the suite reaches 43/43. Full shaping remains
open. Evidence is in `docs/results/canvas-text-spacing.md`; no performance/token claim is
added.

Path2D now lives as a compact tagged command list in JS. Canvas bindings decode it into
the existing Rust PathCommand stream and build temporary TinySkia paths for fill, stroke,
clip and hit testing, so the context's active path is unchanged. Copy construction and
affine addPath work by recursively transforming nested commands. Rendered frames assert
reused rounded fill/stroke, unaffected active rectangle, scaled/translated copy shapes,
clipped blue pixels and stroke coverage. SVG path-string construction is parsed in JS for
absolute/relative line/curve/arc/close commands; endpoint arcs convert to center
parameterization and cubic Béziers. Malformed input raises SyntaxError and rendered
rectangle/arc pixels are asserted. Path2D.arcTo tag decoding reuses active-context
tangent geometry. The deterministic suite passes 48/48. Evidence is in
`docs/results/canvas-path2d.md`; no performance or token claim is added.

Native WebGL compositing now accepts partial color masks in deferred and per-draw paths. Each queued draw
snapshots four bits; GpuCompositeSession keys its lazy pipeline by mask and uses wgpu
ColorWrites, while CPU full-suffix contour replay preserves masked destination channels.
GpuComposition/GpuCompositor carry the bits into the same pipeline key and contour rule.
A release GPU test blends
red/blue channels into [10,20,30,255] with green/alpha masked and verifies
[255,20,0,255]. All 15 GPU tests and 49 CPU headless tests pass. Evidence is in
`docs/results/webgl-native-color-mask.md`; no new performance or token result is claimed.

OffscreenCanvas now wraps a detached runtime Canvas with 2D/WebGL contexts, dimensions,
convertToBlob and transferToImageBitmap. Its wrapper and lightweight ImageBitmap are
accepted by drawImage, CanvasPattern and WebGL texImage2D; rendered pixels and PNG Blob
conversion pass. The headless suite reaches 49/49. The bitmap currently shares the
surface rather than owning an immutable snapshot; worker transfer/structured clone
remain external gaps. No performance or token claim is added.
