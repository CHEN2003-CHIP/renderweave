# Three.js textured page: Rust GLSL execution vs Chrome SwiftShader

Measured on the shared Windows x86-64 workstation. This probe deliberately compares a
small, same-workload Three.js page across successive Rust GLSL executors. It records a
negative result for the original tree-walking interpreter and the measured effect of two
hot-path changes. It is not a HyperFrames CLI or GPU-backed Chrome comparison.

## Shared workload

- `fixtures/web/three-bench.js`: one textured triangle, generated 64x64 RGBA checker
  `DataTexture`, `MeshBasicMaterial({ map })`, perspective camera and deterministic
  time-based rotation/translation.
- 160x90 output, 30 frames at 10 fps (3 seconds).
- Pinned Three.js 0.160.0 module with SHA-256
  `76dea8151bc9352aef3528b4262e249b2604f62543828328db978d060d61a495`.
- Rust: release `rw-web-three-bench`, Naga 31 typed IR, Rust fragment evaluation, RGBA8
  sampler and Vello/Blit canvas composition. The current executor compiles straight-line
  functions to a flat plan and retains the complete interpreter as its fallback.
- Chrome: installed Chrome 159, `--headless=new`, ANGLE SwiftShader software WebGL, fresh
  profile. Each frame executes the same JS function and forces WebGL completion with a
  synchronous `gl.readPixels` of one pixel. No PNG encoding or CDP screenshot is in the
  timing boundary.

The Chrome boundary is intentionally closer to Rust's in-memory RGBA path than the older
GSAP benchmark's PNG capture boundary. Shader compilation occurs in the first timed frame
in both implementations; page/renderer initialization is outside the frame loop.

## Baseline before optimization (`c2caaf0`)

| Implementation | Trial | Init | 30 frames | Init + frames | Peak working set |
|---|---:|---:|---:|---:|---:|
| Rust IR + per-pixel CPU raster | 1 | 49.37 ms | 1266.95 ms | 1316.33 ms | 24.36 MB |
| Rust IR + per-pixel CPU raster | 2 | 48.69 ms | 1277.72 ms | 1326.40 ms | 24.48 MB |
| Rust IR + per-pixel CPU raster | 3 | 50.60 ms | 1262.84 ms | 1313.43 ms | 24.53 MB |
| Chrome 159 + SwiftShader | 1 | 401.09 ms | 86.48 ms | 487.57 ms | 597.93 MB |
| Chrome 159 + SwiftShader | 2 | 421.36 ms | 86.68 ms | 508.05 ms | 626.60 MB |
| Chrome 159 + SwiftShader | 3 | 401.35 ms | 83.83 ms | 485.18 ms | 654.47 MB |

| Median comparison | Rust | Chrome | Result |
|---|---:|---:|---|
| Initialization | 49.37 ms | 401.35 ms | **8.13x faster** |
| 30 textured frames | 1266.95 ms | 86.48 ms | Rust **14.65x slower** |
| Init + 30 frames | 1316.33 ms | 487.57 ms | Rust **2.70x slower** |
| Peak working set | 24.48 MB | 626.60 MB | **25.60x lower** |

All three Rust trials produced 30 distinct frames and the same final FNV-1a hash
`15bc5f018ee50dee`. Rust working set is the single process `PeakWorkingSet64` while it
holds after rendering. Chrome is the sampled peak sum of its reachable process tree; the
accounting boundaries differ, so treat memory as an order-of-magnitude workflow result.

## After inline values and reusable fragment sessions (`eb24e12`)

Two hot-path changes were applied without changing shader semantics:

- GLSL vectors now use an inline four-element `SmallVec` and matrices an inline
  sixteen-element `SmallVec`; ordinary vector/matrix evaluation no longer allocates heap
  vectors per expression.
- `FragmentExecutor` reuses uniform globals, nested function call frames and expression
  cache storage across all pixels of a draw, rather than constructing an interpreter
  runtime for every fragment.

The identical release benchmark, input hash, frame count and pixel-hash check then gave:

| Rust trial | Init | 30 frames | Init + frames | Peak working set | Final pixel hash |
|---:|---:|---:|---:|---:|---|
| 1 | 58.08 ms | 944.68 ms | 1002.76 ms | 24.23 MB | `15bc5f018ee50dee` |
| 2 | 67.91 ms | 962.85 ms | 1030.76 ms | 24.35 MB | `15bc5f018ee50dee` |
| 3 | 49.59 ms | 933.12 ms | 982.71 ms | 24.59 MB | `15bc5f018ee50dee` |

| Median comparison after optimization | Rust | Chrome SwiftShader | Result |
|---|---:|---:|---|
| Initialization | 58.08 ms | 401.35 ms | Rust **6.91x faster** |
| 30 textured frames | 944.68 ms | 86.48 ms | Rust **10.92x slower** |
| Init + 30 frames | 1002.76 ms | 487.57 ms | Rust **2.06x slower** |
| Peak working set | 24.35 MB | 626.60 MB | **25.73x lower** |

The optimization reduced Rust's same-workload 30-frame median from 1266.95 ms to
944.68 ms, a **25.4% reduction (1.34x faster render loop)**, with identical final pixels
and essentially unchanged peak memory. Warm Rust frames are now about 30 ms instead of
41 ms; warm Chrome SwiftShader frames remain roughly 1-2 ms after its first
shader-compiling frame. Rust's shorter startup is now overtaken after roughly twelve
frames. The remaining gap is scalar IR dispatch, not allocation of vector storage or
per-draw interpreter state; increasing resolution still increases the gap with covered
pixels.

## After straight-line fragment plans and invariant caching (`ca1e33e`)

The fragment stage now has a second execution backend:

- Naga expressions in straight-line functions compile to a flat `Op` list with pooled
  value registers and direct local/global places. Static pointer access is resolved at
  compile time. Functions with control flow, dynamic pointers or an unsupported expression
  fail compilation as a unit and continue through the original interpreter.
- A dependency pass distinguishes values that depend on stage inputs, private globals,
  derivatives or texture samples from values that only depend on uniforms and constants.
  Invariant value-producing operations and pure helper calls are evaluated once in the
  pooled frame and reused for later fragments of the same draw. Results with side effects
  and dynamic operands are never cached.
- `Program::uses_compiled_fragment_path()` exposes the selected path for verification.
  Regression tests force the same shader through multiple varying and texture inputs,
  including a helper call, and also verify that a shader containing control flow reports
  the interpreter fallback.

Three sequential release trials of the final rebuilt binary produced:

| Rust trial | Init | 30 frames | Init + frames | Final pixel hash |
|---:|---:|---:|---:|---|
| 1 | 54.27 ms | 376.28 ms | 430.55 ms | `15bc5f018ee50dee` |
| 2 | 51.11 ms | 375.31 ms | 426.42 ms | `15bc5f018ee50dee` |
| 3 | 60.01 ms | 362.95 ms | 422.97 ms | `15bc5f018ee50dee` |

| Median comparison | Before (`eb24e12`) | Intermediate (`ca1e33e`) | Result |
|---|---:|---:|---|
| Initialization | 58.08 ms | 54.27 ms | **1.07x faster** |
| 30 textured frames | 944.68 ms | 375.31 ms | **2.52x faster** |
| Init + 30 frames | 1002.76 ms | 426.42 ms | **2.35x faster** |

The render loop fell by **60.3%** and total Rust time fell by **57.5%**, with the same
final FNV-1a hash and 30 distinct frames in every trial. A held release trial measured
26,193,920 bytes (26.19 MB) `PeakWorkingSet64`, about 7.6% above the pre-plan 24.35 MB
sample, reflecting the compiled plans and dependency metadata.

| Median comparison on this small fixture | Rust | Chrome SwiftShader | Result |
|---|---:|---:|---|
| Initialization | 54.27 ms | 401.35 ms | Rust **7.40x faster** |
| 30 textured frames | 375.31 ms | 86.48 ms | Rust **4.34x slower** |
| Init + 30 frames | 426.42 ms | 487.57 ms | Rust **1.14x faster** |
| Peak working set | 26.19 MB | 626.60 MB | **23.93x lower** |

Rust now wins end-to-end on this deliberately small fixture because its startup is short,
while SwiftShader remains much faster in steady-state textured frames. The Chrome and
Rust memory boundaries still differ. This changes no claim about larger pages,
HyperFrames projects, GPU-backed Chrome or token savings.

## After removing per-fragment input and call allocations (`6c75d52`)

Profiling the dynamic fragment path found allocations that occurred before or between
compiled instructions:

- `fragment_arguments` cloned every varying vector and returned a heap `Vec`. It now reads
  borrowed input slices and stores up to four scalar/vector arguments inline in a
  `SmallVec`; the interpreter converts that small container only on its fallback path.
- Compiled function frames previously replaced their pooled argument vector with a fresh
  `Vec` on every call. The frame now clears and refills its retained storage, while call
  sites collect up to four operands inline. The common wrapper and transfer-function calls
  in this shader therefore avoid per-pixel argument allocation.
- The rasterizer previously created a varying `HashMap`, names and value vectors for every
  covered pixel. It now allocates the name buffers once per draw and overwrites the float
  components in place. A missing initialized varying returns a typed runtime error.

Five sequential release trials of the identical command produced:

| Rust trial | Init | 30 frames | Init + frames | Final pixel hash |
|---:|---:|---:|---:|---|
| 1 | 56.34 ms | 353.96 ms | 410.30 ms | `15bc5f018ee50dee` |
| 2 | 51.25 ms | 359.23 ms | 410.48 ms | `15bc5f018ee50dee` |
| 3 | 49.79 ms | 344.68 ms | 394.47 ms | `15bc5f018ee50dee` |
| 4 | 48.32 ms | 350.44 ms | 398.76 ms | `15bc5f018ee50dee` |
| 5 | 48.96 ms | 351.61 ms | 400.57 ms | `15bc5f018ee50dee` |

| Median comparison | `ca1e33e` | Intermediate (`6c75d52`) | Result |
|---|---:|---:|---|
| Initialization | 54.27 ms | 48.96 ms | **1.11x faster** |
| 30 textured frames | 375.31 ms | 351.61 ms | **1.07x faster** |
| Init + 30 frames | 426.42 ms | 400.57 ms | **1.06x faster** |

The render loop fell by another **6.3%** and total Rust time by **6.1%** relative to
`ca1e33e`, with 30 distinct frames and the same final hash in every trial. Against the
944.68 ms interpreter recorded before `ca1e33e`, 30 textured frames are now **2.69x faster**.
A held release trial measured 25,927,680 bytes (25.93 MB) `PeakWorkingSet64`, 1.0% below
the prior 26.19 MB sample.

| Median comparison on this small fixture | Rust | Chrome SwiftShader | Result |
|---|---:|---:|---|
| Initialization | 48.96 ms | 401.35 ms | Rust **8.20x faster** |
| 30 textured frames | 351.61 ms | 86.48 ms | Rust **4.07x slower** |
| Init + 30 frames | 400.57 ms | 487.57 ms | Rust **1.22x faster** |
| Peak working set | 25.93 MB | 626.60 MB | **24.17x lower** |

Startup remains the reason for the end-to-end win on this small fixture. Pure dynamic
frame throughput still favors SwiftShader, and none of these figures include video
encoding, HyperFrames orchestration or a larger page corpus.

## After straight-line helper inlining (`a568df5`)

The compiled entry now expands every reachable straight-line helper into its own register
frame before dependency analysis. Registers and local slots are remapped, formal
arguments become copies from the caller's operands, and callee returns become copies into
the call-result slot. Nested helpers expand in the same pass. A recursion cycle, an
unmappable operation, more than 4,096 expansions or more than 65,536 registers rejects
the plan and retains the original interpreter.

Running the invariant analysis after expansion lets expressions inside formerly separate
helpers participate in the same per-draw cache and removes nested frame entry, argument
copy and return transitions from each dynamic pixel. A new regression helper chain uses
two arguments, an inner local and two nested calls while varying its input across pixels.

Five sequential release trials produced:

| Rust trial | Init | 30 frames | Init + frames | Final pixel hash |
|---:|---:|---:|---:|---|
| 1 | 54.59 ms | 337.52 ms | 392.11 ms | `15bc5f018ee50dee` |
| 2 | 51.55 ms | 338.72 ms | 390.27 ms | `15bc5f018ee50dee` |
| 3 | 51.17 ms | 343.10 ms | 394.28 ms | `15bc5f018ee50dee` |
| 4 | 49.89 ms | 333.86 ms | 383.75 ms | `15bc5f018ee50dee` |
| 5 | 50.23 ms | 352.19 ms | 402.42 ms | `15bc5f018ee50dee` |

| Median comparison | `6c75d52` | Intermediate (`a568df5`) | Result |
|---|---:|---:|---|
| Initialization | 48.96 ms | 51.17 ms | 0.96x (link-time tradeoff) |
| 30 textured frames | 351.61 ms | 338.72 ms | **1.04x faster** |
| Init + 30 frames | 400.57 ms | 392.11 ms | **1.02x faster** |

The render loop fell by another **3.7%** and total Rust time by **2.2%**, with the same
final hash and 30 distinct frames in every trial. Init includes the extra expansion work,
so its timing moved in the opposite direction by about 2 ms. A held release trial used
25,923,584 bytes (25.92 MB) `PeakWorkingSet64`, effectively unchanged from 25.93 MB.

| Median comparison on this small fixture | Rust | Chrome SwiftShader | Result |
|---|---:|---:|---|
| Initialization | 51.17 ms | 401.35 ms | Rust **7.84x faster** |
| 30 textured frames | 338.72 ms | 86.48 ms | Rust **3.92x slower** |
| Init + 30 frames | 392.11 ms | 487.57 ms | Rust **1.24x faster** |
| Peak working set | 25.92 MB | 626.60 MB | **24.17x lower** |

Against the original 944.68 ms interpreter, 30 textured frames are now **2.79x faster**.
The remaining steady-state gap comes from executing each dynamic mathematical operation
through typed `Value` dispatch; frame setup and helper-call management have largely left
the hot path.

## After compiling conditionals and discard

The compiled executor now lowers structured `if`/`else` statements to forward jumps and
`discard` to an explicit terminating instruction. A six-pixel regression alternates
between discarded, blue and green paths in one pooled executor to prove branch values do
not leak across fragments. A loop fixture still reports the interpreter fallback.

Plans containing control flow deliberately skip helper inlining and cross-fragment
invariant caching. Every executed expression is recomputed for the chosen path, while
loops and other unsupported statements still fall back to the complete interpreter. This
gate targets correctness and broader shader admission rather than a speed increase.

The ordinary no-branch Three.js benchmark remained stable across five sequential runs:

| Median | `a568df5` | With control flow support | Result |
|---|---:|---:|---|
| 30 textured frames | 338.72 ms | 340.75 ms | +0.6%, within run variance |
| Init + 30 frames | 392.11 ms | 390.20 ms | -0.5%, within run variance |

All five runs again produced 30 distinct frames and the final hash
`15bc5f018ee50dee`. No conditional-shader speed-up is claimed without a separate matched
interpreter benchmark.

## After compiling loops and repairing fallback loop state

Naga `Statement::Loop` now compiles to explicit back-edges. The compiler records `break`,
`continue` and `break_if` targets, places the continuing block before the loop condition,
and patches nested branches to the same loop exits. A per-invocation budget rejects more
than 1,000,000 backward jumps.

The tree interpreter keeps local-variable storage between iterations but previously kept
SSA expression results too. That made a loaded or incremented loop variable reuse its
first-iteration value and hit the iteration cap. Each interpreted loop iteration now
clears only the expression cache; locals persist, and any cleared expression still in
scope is recomputed from its operands.

New correctness gates execute a four-iteration loop, a loop with conditional `continue`
and `break`, and a bounded infinite loop. These are semantic and termination results,
not a new speed claim for loop-heavy shaders.

## After compiling switches

`Statement::Switch` now emits explicit case comparisons before the case bodies. Explicit
cases are lowered to comparison jumps; the default jump is checked only after every
explicit case misses. Bodies remain in source
order, allowing a normal fall-through into the next body while explicit `break` jumps to
the switch end. A control stack lets `break` target the nearest switch or loop and lets
`continue` find the nearest enclosing loop through nested switches.

Compiled tests cover a switch inside a loop with case breaks and a selected case that
falls through into a later case before exiting through `break`. A direct tree-interpreter
unit test also executes the same switch loop without the compiled backend, retaining
coverage for the per-iteration cache refresh. No switch-shader speed-up is claimed.

## After compiling dynamic places

Runtime indexing no longer rejects a compiled plan. A pointer rooted at a local or global
place now records a chain of static indices and register-backed indices. Loads resolve
that path into the pooled value frame; stores resolve the same path and use the existing
path-assignment semantics for composites, vectors and matrices. Register remapping during
helper inlining includes both the destination register and every dynamic index register.

Dependency analysis treats dynamic loads as external and marks any dynamically written
local or global as non-invariant. This is conservative: plans containing runtime indexing
do not reuse potentially aliased cached values, while unrelated pure uniform expressions
can still participate in ordinary straight-line analysis.

New compiled tests read different runtime-selected components of a uniform `vec4` and
write then read a local `float[4]` by loop-controlled indices. They verify values across
multiple channels and a non-constant selected element. No dynamic-indexing speed-up is
claimed.

## 1280x720 scaling gate and canvas resize repair

Running the same deterministic texture fixture at 1280x720 exposed a WebGL backing-store
bug that the 160x90 gate did not: resizing a canvas replaced its 2D pixmap but left the
depth and stencil arrays at the old 300x150 default size. A clear with stencil bits then
indexed past the old array. `CanvasSurface::resize` now reallocates depth and stencil
storage with the new dimensions and resets viewport/scissor bounds while retaining the
context, programs, textures and other GL state. A headless regression creates a default
300x150 WebGL canvas, resizes it to 320x180 and clears color, depth and stencil through
the far corner.

The release binary then completed two 1280x720, 30-frame runs. The second run held after
rendering so Windows could report process working set:

| Implementation | Trial | Init | 30 frames | Init + frames | Peak working set |
|---|---:|---:|---:|---:|---:|
| Rust compiled CPU path | 1 | 54.80 ms | 20,178.79 ms | 20,233.59 ms | not sampled |
| Rust compiled CPU path | 2 | 53.39 ms | 20,010.75 ms | 20,064.13 ms | 246.61 MiB |
| Chrome 159 + SwiftShader | 1 | 1,691.29 ms | 722.53 ms | 2,413.82 ms | 661.14 MiB |

| Two-Rust-trial median versus one Chrome observation | Rust | Chrome | Result |
|---|---:|---:|---:|
| Initialization | 54.09 ms | 1,691.29 ms | Rust **31.27x faster** |
| 30 textured frames | 20,094.77 ms | 722.53 ms | Rust **27.81x slower** |
| Init + 30 frames | 20,148.86 ms | 2,413.82 ms | Rust **8.35x slower** |
| Peak working set | 246.61 MiB | 661.14 MiB | Rust **2.68x lower** |

Both Rust runs produced 30 distinct frames with final hash `2cd5f7bfc8ce7b99`. Chrome
is a single observation and its working set is the sampled sum of the reachable process
tree; Rust is one process `PeakWorkingSet64`, so memory remains an order-of-magnitude
comparison. At this resolution, SwiftShader's steady-state frame rate dominates Rust's
startup advantage. This is direct evidence that further CPU-side dispatch changes alone
cannot deliver a general Three.js throughput win; typed numeric registers or a GPU
fragment backend are required.

## Opt-in wgpu hardware fragment backend

`renderweave-glsl` now has an optional `gpu` feature using `wgpu 31.0.1`, matching the
repository's Naga 31 typed IR. `renderweave-web` enables the feature, while standalone
`renderweave-glsl` keeps it off by default. The backend keeps deterministic Rust vertex
execution, uploads clip-space triangles and interpolated varyings, compiles a cloned Naga
fragment module into a Vulkan render pipeline, renders to an `RGBA16Float` target and
`Depth32Float`, then reads back `f32` color/depth values in one mapped buffer.
`RGBA16Float` avoids quantizing before the CPU compositor applies its rounding rules.
Admitted GPU frames are applied directly to the premultiplied canvas pixmap; they are no
longer expanded into nearly one million temporary `GlslFragment` records. Returned depth
values update the existing depth buffer so later CPU draws see the correct depth.

The linked stage previously assigned both fragment inputs location 0 because the vertex
and fragment modules were compiled independently. The GPU-only clone remaps fragment
input locations to unique sequential values, matching a generated WGSL transfer vertex
stage. It also replaces GLSL boolean uniform types with host-shareable `u32`/`uvecN` in
that clone; modules that actually depend on the old type fail validation and stay on CPU.
Uniform buffers, reflected sampler units and nearest/linear RGBA8 textures are bound from
the existing Program state. Uncovered pixels are distinguished from covered black pixels
by a NaN clear sentinel.

This first backend is deliberately opt-in and state-limited. Setting
`RW_GPU_FRAGMENTS=1` admits only a full-canvas viewport, no blend/stencil/scissor/color
mask, one triangle, a culling decision that keeps that triangle, and a cleared depth
buffer where the incoming fragment is guaranteed to pass. Other states, unsupported
bindings, missing adapters or pipeline validation failures return `None` and use the
unchanged CPU path. This is a throughput prototype, not yet a general WebGL backend.

The selected adapter was **NVIDIA GeForce RTX 4060 Laptop GPU**, Vulkan, discrete type.
Seven release observations after direct GPU-frame composition were:

| Implementation | Trials | Init median | 30-frame render median / range | Init + frames median |
|---|---:|---:|---:|---:|
| Rust compiled CPU | 3 | 53.39 ms | 20,010.75 ms | 20,064.13 ms |
| Rust wgpu fragment path | 7 | 52.02 ms | **1,651.68 ms** (1,619.81–1,685.22) | **1,704.56 ms** |
| Chrome 159 SwiftShader | 1 | 1,691.29 ms | 722.53 ms | 2,413.82 ms |

The GPU path's first timed frame contains one pipeline build (about 684–710 ms in these
runs). One saved run had warm frames **28.4–35.8 ms**, median **31.85 ms**; across all
observations warm frames stayed below about 40.4 ms. CPU warm frames were 653.5–683.9 ms,
median 666.55 ms. Warm 1280x720 GPU fragments are now **20.9x faster** than the Rust CPU
path. Including pipeline build and all 30 frames, end-to-end Rust time is **11.77x lower**
than the CPU path and **1.42x lower** than the recorded Chrome SwiftShader total. Against
Chrome's 722.53 ms pure frame loop, Rust is still slower because pipeline construction
and GPU-to-CPU readback remain inside the 30-frame boundary.

At 160x90, the same pipeline build is not amortized over 30 frames: GPU render took
726.61 ms total (first frame 683.75 ms, remaining frames 1.1–2.0 ms), compared with
403.17 ms for the CPU path. The steady-state speedup is real, but total 160x90 time is
slower. A 1280x720 held GPU run used 572.75 MiB peak working set and 747.51 MiB private
commit versus 246.61 MiB working set for CPU. Direct composition removed about 5.2 MiB
of host working set. Dedicated GPU memory was not measured.

## GPU visual agreement

GPU output is not byte-identical to CPU output. At 160x90 across 30 frames, SSIM All was
0.999923 and PSNR averaged 51.54 dB. At 1280x720 across all 829,440 video pixels:

- **99.8456%** of RGB samples were exactly equal.
- SSIM All was **0.9999706**; the lowest frame was 0.9999489.
- PSNR was **58.69 dB**.
- Differences were concentrated at triangle coverage/antialiasing edges; 609 of
  82,944,000 samples differed by more than 2 levels and the maximum was 241.

The hardware unit gates also verify an opaque uniform-color draw and Naga texture/sampler
binding readback. Edge coverage and alpha/compositing conformance remain open, hence the
explicit opt-in and CPU fallback. No claim is made yet for multisampled, independent
multi-draw or arbitrary WebGL content; blend, masks, scissor and single-triangle stencil
are available through the strict reconciliation compositor below.

## Optional CPU coverage reconciliation

`RW_GPU_RECONCILE=1` enables a strict CPU-edge mode on top of the hardware frame. CPU
geometry rules scan the triangle's pixel coverage without shading covered interior pixels.
Pixels required by the CPU inclusive-edge rule but missed by GPU top-left rasterization
are shaded individually on CPU; GPU-only edge pixels are cleared. This keeps GPU work for
the interior while making coverage follow the deterministic CPU policy.

With reconciliation enabled, the previously mismatching 16x12 WebGL matrix/scissor/mask
fixture passes its original exact-pixel assertions under `RW_GPU_FRAGMENTS=1`. The mode is
explicit because its coverage pass costs about 3–5 ms per warm 1280x720 frame and
90–140 ms on the first frame (including any first CPU fragment setup). Three reconciled
release runs had render times 1,900.60 / 2,054.62 / 1,875.70 ms and a 1,900.60 ms median,
about 15% above the default GPU path. The optimized default remains the unreconciled
direct frame; reconciliation is the correctness-first option and the basis for expanding
state coverage after broader tolerance tests.

Reconciliation is also the gate for broader compositor states. Its admission additionally
accepts scissor, ordinary/additive blend and color masks; GPU still emits the raw
single-triangle fragment, while CPU applies the same premultiplied composition rules as
the general path. The custom transfer vertex stage now converts GL clip-space depth with
`(z + w) / 2` into WebGPU NDC depth, so a GPU draw updates the CPU depth buffer with the
correct window depth for following draws. Under `RW_GPU_FRAGMENTS=1 RW_GPU_RECONCILE=1`,
all 29 WebRuntime headless tests pass, including the original exact-pixel depth write /
mask, culling, stencil, blend, additive blend, color-mask and scissor assertions. In
reconciled mode the CPU compositor applies single-triangle stencil comparisons,
references, value/write masks, per-face operations, and stencil-fail updates after GPU
fragment evaluation. The added exact-pixel test switches front/back classification and
`FRONT`/`BACK` state, then checks REPLACE/INVERT, distinct write masks and a REPLACE fail
operation. A second added test establishes a near depth, issues a farther draw whose
stencil comparison passes but whose `LESS` depth comparison fails, then proves that the
depth-fail REPLACE updated stencil without changing color or overwriting depth. This is
possible because reconciled admission accepts a single triangle even when the CPU depth
buffer already contains earlier writes; the CPU compositor applies the comparison rather
than relying on the GPU target's private depth buffer.
The final reconciled release observation was 1,929.63 ms versus 1,764.53 ms for the fast
default, both with hash `077d331341bbc782`.
After the stencil extension, one default-mode release validation took 57.82 ms init and
1,688.51 ms for 30 frames (1,746.33 ms total), again with hash `077d331341bbc782`.

Coverage reconciliation also supports multiple triangles within one draw call (including
the CPU-expanded strips and fans) when depth, blend and culling are disabled. CPU geometry
computes the union of triangle coverage and records the last covering triangle per pixel;
GPU still shades the interior, while missing/extra edge pixels are replayed or cleared to
match that last-writer CPU rule. This covers one draw call; independent multi-draw command
buffering remains open.

Reconciled mode can also send each independent single-triangle draw to the GPU when the
CPU depth buffer is no longer clear. Each draw still has its own submission and readback;
this is state coverage rather than cross-draw batching. With `RW_GPU_TRACE=1`, two frames
of the eight-layer fixture below logged 16 admissions, 16 successful GPU renders and no
CPU fallback.

### Sequential depth-draw benchmark

`fixtures/web/three-depth-layers.js` renders eight transformed, overlapping textured
`THREE.Mesh` objects per frame with depth test and depth writes enabled. The release
benchmark ran 10 frames at 10 fps. The CPU row has neither GPU variable; the reconciled
row sets `RW_GPU_FRAGMENTS=1 RW_GPU_RECONCILE=1`.

| Resolution | Repetitions | CPU total median | Reconciled total median | Total speedup | Warm frame median | Warm speedup |
|---|---:|---:|---:|---:|---:|---:|
| 640x360 | 5 | 3,421.22 ms | **1,184.75 ms** | **2.89x** | 331.99 vs 42.01 ms | **7.90x** |
| 1280x720 | 3 | 13,184.70 ms | **2,283.85 ms** | **5.77x** | 1,310.64 vs 153.46 ms | **8.54x** |

At 1280x720 the reconciled render-only medians were 2,232.96 ms versus 13,135.21 ms
(**5.88x**). GPU first frames include pipeline construction (about 0.67-0.99 seconds in
these samples), so the total ratios are lower than warm-frame ratios. All CPU repetitions
at a resolution produced the same pixel hash, as did all reconciled repetitions. The two
backends did not produce the same hash.

At 640x360 across all ten compared frames, 8,978 of 2,304,000 pixels differed (0.390%).
Of those, only 102 pixels had a channel difference above one 8-bit level. Luma SSIM with
an 11x11 Gaussian window (sigma 1.5) averaged **0.999965741**, with a lowest frame of
0.999925051; all-pixel RGB PSNR was **56.57 dB**. Most differences are one-level rounding
from hardware varying interpolation. Rare larger differences occur where a
nearest-neighbor checker texture boundary makes GPU and CPU choose adjacent texels; the
maximum was 166. Reconciled mode therefore preserves the tested depth and stencil state,
coverage policy and CPU compositing rules, but it does not claim byte-identical arbitrary
shader interpolation. Raw samples, ratios and the accuracy protocol are in
`docs/results/three-depth-layers.json`.

## Hardware batch submission API

`renderweave_glsl::gpu::GpuBatch` is now available behind the optional `gpu` feature.
Each `push` records one independent draw with its current uniforms, bindings, vertex data
and dimensions. Same-size color/depth attachments are cleared and reused sequentially
inside one command encoder, with a texture-to-buffer copy after every draw. `finish`
performs one queue submission, maps every independent readback, waits once and returns
frames in push order. The single-draw `Program::render_gpu` path uses the same command
encoder implementation.

The release microbenchmark runs 30 timed frames of eight opaque 1280x720 full-viewport
draws (240 draws) after an untimed warm-up. Three paired observations used different
uniform colors while keeping every other parameter fixed:

| Submission | Median | Result |
|---|---:|---|
| One submit/wait per draw | 8,123.62 ms | reference |
| One batch per eight draws | **7,769.83 ms** | **4.36% lower latency** |

The final frame checksum was `4f19ac0b3b8275d5` in every run and both modes. This is a
modest low-level synchronization result, not a Three.js end-to-end claim. The WebRuntime
currently returns each GPU draw immediately; connecting this API would require deferred
coverage reconciliation and render-state snapshots across GL calls. That integration is
not justified by this measurement alone. The raw process samples are in
`docs/results/gpu-batch-bench.json`; reproduce with:

```powershell
cargo build --release -j 1 -p renderweave-glsl --features gpu --example gpu-batch-bench
target/release/examples/gpu-batch-bench.exe single
target/release/examples/gpu-batch-bench.exe batch
```

## MeshNormalMaterial, precision parameters and fragment builtins

The real Three.js 0.160 `MeshNormalMaterial` exposed two gaps that the smaller material
gate did not cover. Its generated depth-packing helpers contain legal GLSL ES parameters
such as `in highp float` and `const in highp vec2`; Naga's desktop GLSL frontend rejected
the precision token. The translator now removes precision qualifiers at use sites while
preserving `precision highp float;` declarations, matching the runtime's f32 CPU and GPU
execution model.

The generated fragment shader also reads `gl_FrontFacing`. Naga correctly represents it
as a fragment builtin, so the CPU vertex-transfer stage must leave it for wgpu rather
than expecting a vertex varying. The transfer now regenerates contiguous location
slots only for non-builtin fragment inputs. A hardware test checks red front-facing and
blue back-facing output; the real Three.js conformance test renders an encoded normal at
the triangle center under both CPU and GPU+reconcile.

`fixtures/web/three-normal.js` is the checked-in same-workload release benchmark. Four
runs of 1280x720, ten animated frames on the RTX 4060 produced:

| Implementation | Total median | Render median | Warm-frame median | Final hash |
|---|---:|---:|---:|---|
| Rust CPU | 3,231.76 ms | 3,178.16 ms | 316.17 ms | `262045f0848b4d65` |
| Rust GPU + reconcile | **1,056.78 ms** | **1,003.52 ms** | **33.13 ms** | `262045f0848b4d65` |

GPU reduced total time **3.06x**, render time **3.17x**, and warm-frame time **9.54x**
against the Rust CPU path with the same final pixel hash. The first GPU frame contains
about 0.70 seconds of pipeline construction. At 160x90 the pipeline is not amortized:
ten frames took 699.7 ms on GPU (warm 1.2-1.6 ms) versus 63.1 ms on CPU (warm about 5.1
ms), with the same final hash.

One Chrome SwiftShader oracle run at the same resolution took 531.27 ms init and 115.51
ms for ten frames (646.79 ms total, 697 MB sampled working set). This is not an equal
output boundary: Rust returns every complete RGBA frame, while the Chrome script only
forces completion with `readPixels` of one pixel. Chrome remains faster here; the proven
benefit is against the deterministic Rust CPU fallback. Dedicated VRAM, larger lighting
materials and general Three.js scenes remain unmeasured.

Setting `RW_GLSL_TRACE=1` now reports vertex/fragment execution failures and rasterized
fragment or GPU-frame counts instead of leaving a failed draw opaque to callers. Process
samples and exact boundaries are in `docs/results/three-normal-benchmark.json`.

## Uniform arrays and Lambert lighting

Reflection now represents fixed-length floating, signed, unsigned and boolean scalar or
vector uniform arrays. WebGL reports the active name as `values[0]`, the real element
count as `size`, and the base element type. Locations accept both `values[0]` and the
base array name. `uniform1fv` through `uniform4fv` and integer vector array uploads pass
the complete typed array instead of truncating it to the first element.

The CPU typed VM converts flattened uniform data into nested `Value::Array` values. The
GPU packer follows WGSL uniform layout and only admits arrays whose Naga type already has
a 16-byte-aligned stride; adapters without that layout cleanly retain CPU execution. The
hardware gate reads element 1 of a `vec3[2]` after packing both 16-byte elements. A
WebGL ABI test checks `size=2`, `FLOAT_VEC3`, `tints[0]` lookup, six-float upload and the
resulting pixel under both CPU and GPU+reconcile. The headless suite is now 29 tests.

Naga represents Three.js directional lights as arrays of structures. Link-time expansion
now exposes each active leaf such as `directionalLights[0].direction` and `.color` with
its own WebGL location. The CPU VM rebuilds nested `Value::Struct/Array` values and uses
zero for leaves the application did not set. The GPU backend writes all leaves of one
global into a single uniform buffer at their Naga member offsets and array stride.

Three.js also declares root boolean uniforms. These are lowered before Naga parsing from
`uniform bool x` to `uniform uint x`, with uses rewritten to `(x != 0u)`. Unsigned
`uniform1ui/2ui/3ui/4ui` and vector array setters are implemented. This keeps uniform
loads type-correct in WGSL control flow without post-typing Naga IR expressions.

The real unchanged Three.js 0.160 `MeshLambertMaterial` gate now renders under CPU and
GPU+reconcile with an ambient light and a directional light. At 640x360, ten animated
frames, four release pairs produced:

| Implementation | Total median | Render median | Warm-frame median | Final hash |
|---|---:|---:|---:|---|
| Rust CPU | 11,040.77 ms | 10,989.28 ms | 1,104.38 ms | `3d00aae883fde645` |
| Rust GPU + reconcile | **822.49 ms** | **773.87 ms** | **10.13 ms** | `3d00aae883fde645` |

GPU reduced total time **13.42x**, render time **14.20x**, and warm-frame time
**109.06x** against the Rust CPU fallback. Debug CPU/GPU output across three frames had
zero differing pixels. At 160x90 the GPU pipeline build is not amortized: total was
727.1 ms versus 685.6 ms CPU, with warm frames about 1.6 versus 65 ms and the same final
hash.

One Chrome SwiftShader run at 640x360 took 514.32 ms init and 96.61 ms for ten frames
(610.93 ms total, about 603 MB sampled working set). Chrome remains faster than Rust GPU
on this fixture. As with the normal-material oracle, Chrome only waits for a one-pixel
`readPixels`, whereas Rust returns every complete RGBA frame; this is not an equal output
boundary. Shadows, spot/Standard/Physical materials and quality-normalized browser
comparisons remain open.
Raw samples are in `docs/results/three-lambert-benchmark.json`.

The composite path also generalizes beyond that first light. Real Three.js
`MeshPhongMaterial` (specular white, shininess 80, ambient + directional) renders on CPU
and GPU+reconcile. Across three 160x90 debug frames, 54 / 54 / 57 pixels differed by at
most one 8-bit level and none differed by more. A Lambert scene with two point lights
uploads `pointLights[2]` as two stride-48 struct records; three GPU draws succeeded and
349 / 347 / 344 pixels differed by one level with no larger differences. One release
pair at 640x360 took 17,008.50 ms CPU versus 838.79 ms GPU+reconcile (20.28x total,
21.51x render, warm frames 1,688.31 versus 10.35 ms). This is one pair, and its final
hash differs because of the measured one-level rounding; raw samples are in
`docs/results/three-light-materials.json`.

SpotLight exposed a CPU math gap rather than a uniform-layout gap. The interpreter now
implements scalar/vector `smoothstep` with matching compiled-VM tests. The real spot
scene uploads `spotLights[1]` as a stride-64 struct and succeeds on both paths; 389 / 384
/ 391 pixels differed by one level. `MeshStandardMaterial` with roughness 0.55 and
metalness 0.2 also passes both paths; its three debug frames differed at 206 / 201 / 203
pixels, all by one level.

`MeshPhysicalMaterial` initially exposed a CPU-only failure. With clearcoat enabled, CPU
and GPU differed on about 2,600 pixels by up to 73–75 channel levels; setting clearcoat
to zero made them agree. GPU leaf tracing confirmed clearcoat=0.3 and
clearcoatRoughness=0.2 were uploaded correctly. A Chrome SwiftShader screenshot oracle
was close to GPU (190 differing pixels, mean absolute channel difference 0.0139, PSNR
49.56 dB) and far from CPU (2,609 pixels, mean difference 6.77, PSNR 23.20 dB).

The cause was executor lifetime: Physical mutates private shader globals such as
`clearcoatSpecularDirect` per fragment, but a reused CPU runtime retained those changes
across invocations. The runtime now snapshots initialized globals after uniforms are
bound and restores them at every interpreter or compiled-VM entry call. Nonzero global
initializers are evaluated rather than assumed zero. A regression executes one reused
fragment executor three times and verifies its private accumulator restarts each time.
After the fix, Physical CPU/GPU differences are 202 / 200 / 196 pixels with maximum one
channel level, and the real Three.js Physical gate passes on both paths. Directional
shadow admission and its later hardware offscreen result are reported below; point/spot/
VSM/cascade shadows and native comparison samplers remain open.

The final combined material gate feeds a 2x2 nearest RGBA `DataTexture` through a
`MeshStandardMaterial` with roughness/metalness and directional lighting. This exercises
`vMapUv`, the non-comparison sampler binding, texture upload and the PBR light structs in
one draw. With lights enabled, CPU and GPU+reconcile differ at 273 / 273 / 287 pixels by
at most one level across three 160x90 frames. The earlier all-black probe was rejected
because it lacked lights; only the corrected fixture is reported here. The passing
real-Three.js corpus is now 10 scenarios.

The lit normal-map admission took three measured corrections. First, rasterization began
computing analytic screen derivatives for perspective-correct varyings, and the
interpreter propagated them through private globals, locals and helper arguments.
`dFdx`, `dFdy` and `fwidth` then returned real values for those expressions, while
derivative shaders bypassed the compiled VM. CPU/GPU disagreement fell from
1,310 / 1,297 / 1,302 pixels (up to 39 channel levels) to 68 / 70 / 72 pixels, with at
most one-level rounding on the first two frames. Both backends still disagreed sharply
with Chrome on the final frame (16.97 / 16.98 dB, 2,581 different pixels), so these
numbers diagnosed a remaining semantic error rather than a passing result.

The tangent frame exposed WebGL window-space direction. GLSL defines `dFdy` with window
Y increasing upward, while both physical fragment targets store rows Y-down. Negating
`dFdy` calls in the shared legacy-GLSL translation gives the CPU interpreter and WebGPU
shader the same WebGL semantics without backend-specific raster math. This moved CPU
against Chrome from 2,581 differing pixels to 10 and from 16.973 to 48.315 dB. It also
exposed a coverage-reconciliation bug: a GPU-missed edge fragment was evaluated by the
CPU without derivative state, producing one large false color. GPU reconciliation now
calls the same perspective-weight and varying-derivative helpers as full CPU raster.

The final 160x90, three-frame comparison uses the last animated frame and Chrome
SwiftShader's 160x90 screenshot. CPU/GPU+reconcile differ at 133 / 6 / 38 pixels by at
most one channel level. Against Chrome, CPU differs at 10 pixels (mean absolute channel
difference 0.016250, maximum 96, PSNR 48.315 dB); GPU+reconcile differs at 48 pixels
(0.018889, maximum 96, PSNR 48.303 dB). Raw GPU without reconciliation reaches 47 pixels
and 50.375 dB, while reconciliation preserves CPU/GPU internal agreement. The remaining
outliers are coverage boundaries, so this admits lit normal maps with measured boundary
tolerance rather than a pixel-identical claim.

Directional PCF shadow admission adds the twelfth real Three.js scenario. Three.js
renders MeshDepthMaterial into an RGBA-packed 64x64 shadow texture attached to an
offscreen framebuffer with a DEPTH_COMPONENT16 renderbuffer. The Rust WebGL state now
supports those attachments, bottom-up GL storage, depth-tested fragment writes, clear,
readPixels and direct reuse of the rendered texture. Naga-facing translation expands
constant sampler arrays, separates sampler helper parameters into texture/sampler pairs,
and reflects matrix uniform arrays. The probe also exposed reversed step(edge, x)
operands in the interpreter, which is corrected and covered by a runtime test.

On fixtures/web/three-shadow.js at 160x90 and three frames, the last Rust CPU frame has
zero differing pixels, zero maximum channel difference and zero MSE against Chrome 159's
SwiftShader screenshot. This is exact agreement for this fixture, not a general identity
claim. The debug Rust run took 19,712.70 ms for three frames including about 6.5 seconds
per warm frame; Chrome's three-frame render loop took 111.43 ms with its one-pixel
completion boundary. That debug observation established correctness and is superseded for
performance by the paired release result below.

Hardware offscreen execution now covers the depth-map pass, Lambert shadow receiver and
projected caster in this fixture. The GPU module clone normalizes uniform struct-array
layout (the real Three screen requires a 24-to-32-byte stride change), and explicit
center sampling removes the final vertex/fragment interface mismatch. At 640x360, three
frames, three fresh-process release pairs measured **37,145.253 ms CPU versus 761.969 ms
GPU+reconcile (48.75x total; paired-ratio median 49.03x)**. Warm frames measured
**12,308.124 versus 18.100 ms (680.03x)**. Every GPU final-frame channel is within one
8-bit level of CPU (76,672 of 230,400 pixels differ at that tolerance); the full hash
therefore differs, and this is not a pixel-identity claim. All 12 Three.js gates and all
31 WebRuntime tests pass with GPU+reconcile enabled. Point/spot/VSM/cascade shadows,
native comparison samplers and general mixed-state offscreen batches remain open. Raw
measurements and boundaries are in
[three-shadow-gpu-benchmark.json](three-shadow-gpu-benchmark.json) and
[three-shadows.json](three-shadows.json).

Default-canvas SourceOver and Additive are the next admitted hardware states. Lazy
bindings build the two blend pipelines only on demand; a dedicated RGBA8 target is seeded
from the premultiplied canvas and hardware applies scissor. `blendFuncSeparate` now
recognizes Three.js's exact normal/additive factor tuples. On twelve transparent PBR
cards at 640x360/three frames, the final target-reusing build measured median **40,708.601
ms CPU versus 1,306.414 ms GPU (31.16x)** and warm frames **14,870.444 versus 192.342 ms
(77.31x)**. CPU samples reflected higher external host load and are all retained; GPU
samples were 1,286.599-1,310.398 ms, close to the earlier capture. A 0.05-pixel CPU
contour coordinator limits final-frame error to
two levels (35 channels differ by two levels, none above two), with mean absolute RGB
difference 0.051769. Byte identity is not claimed, and a tiny simple-shader probe was
slower on GPU because per-draw full-frame transfer dominated. Details and raw differences
are in [three-native-blend-benchmark.md](three-native-blend-benchmark.md) and
[three-native-blend-benchmark.json](three-native-blend-benchmark.json).
The retained RGBA8 target helps the cheap-shader steady state (160x90 basic-material warm
frames 17.822 ms GPU versus 22.417 ms CPU, 1.26x) but first-frame pipeline construction
keeps the 15-frame total slower on GPU (983.046 versus 374.009 ms). Raw basic evidence is
in [three-native-blend-basic-benchmark.json](three-native-blend-basic-benchmark.json).
Independent documents in one process can share normalized compiled pipelines through a
bounded SHA-256 cache. Across three processes of five fresh documents, PBR first-frame
median dropped from 892.809 to 230.362 ms after cache hits (3.88x), and basic material
from 674.075 to 33.930 ms (19.87x), becoming 1.12x faster than CPU's 37.881 ms repeat
frame. See [three-pipeline-cache-benchmark.md](three-pipeline-cache-benchmark.md).
Opt-in `RW_GPU_DEFER_BLEND=1` additionally batches consecutive transparent draws into one
resident target with one upload, submit and readback. Full-suffix contour replay preserves
CPU ordering at edge candidates. The 640x360 PBR pairs measured 30,488.768 ms CPU versus
957.724 ms GPU (31.83x total) and warm frames 10,212.874 versus 94.241 ms (108.37x); GPU
warm work is about 2.04x below the per-draw target-reuse result. Maximum final-frame
difference is two levels with no channel above two. Basic warm frames reach 3.00x GPU
advantage at 7.487 versus 22.455 ms, but cold total still loses. Details are in
[three-deferred-blend-benchmark.md](three-deferred-blend-benchmark.md).
Opaque RGBA8 texture FBOs are admitted as well. A real transparent-PBR RenderTarget is
flushed on framebuffer switch, row-converted back into WebGL storage and sampled through
a GPU covering triangle. Three 640x360 pairs measured 31,277.549 ms CPU versus 1,035.982
ms GPU (30.19x total) and warm frames 10,388.415 versus 108.580 ms (95.68x). FBO
quantization/sampling raises the separately reported boundary to maximum six levels and
mean 0.070880; see [three-deferred-fbo-benchmark.md](three-deferred-fbo-benchmark.md).

## Rejected GPU changes and the admission boundary

Three follow-up experiments were measured and deliberately not kept.

1. Reusing per-program vertex/uniform buffers, texture views, samplers, bind group,
   color/depth targets and readback buffer raised 1280x720 GPU time to 1,799–1,870 ms
   across three runs (first frame 758–817 ms, warm frames roughly 33–44 ms). The direct
   allocation version in `1446163` remained faster at 1,620–1,685 ms with warm frames
   roughly 28–40 ms. The reuse experiment was reverted; reuse alone introduced more
   synchronization/cache-management cost than it removed.
2. Extending direct composition to blend, color-mask and scissor states reached those
   code paths, but a 16x12 transformed-triangle test exposed the existing coverage-rule
   difference. GPU coverage was 12 pixels in bounds x=2..5, y=4..8; the deterministic CPU
   rasterizer intentionally includes a boundary column required by the exact-pixel test.
   This is a top-left/inclusive-edge policy difference, not a Y-axis flip. The CPU
   coverage coordinator now reproduces the exact-pixel CPU policy, and reconciled mode
   admits blend/color-mask/scissor states that pass the full 29-test headless suite. The
   unreconciled fast default retains the narrower admission; broader multi-draw corpora
   remain required before widening it.
3. Using `Rgba8Unorm` instead of `Rgba16Float` for the fast target was slower despite
   halving readback bytes. Three 1280x720 release runs took 1,939.68–2,044.88 ms with
   warm frames roughly 39–52 ms, versus the retained RGBA16 path at roughly 28–40 ms and
   1,620–1,797 ms total. The final hash did not improve. The change was reverted; GPU
   conversion/write behavior outweighed host readback bandwidth on this adapter.

These negative results tighten the next GPU work: persistent pipelines/resources need a
different submission strategy, and additional render states require an explicit
rasterization conformance contract rather than simply loosening admission.

## Interpretation

The deterministic CPU IR path remains the reference for every supported WebGL state and
retains low memory and compatibility value. The straight-line plan and invariant cache
now cover the common
uniform/texture shader path in this fixture; structured branches, loops and switches now
use the compiled plan without cross-fragment caching, and local/global runtime indexing
uses dynamic places. Dynamic arithmetic still executes through typed `Value` operations.
The opt-in hardware path validates a major performance direction on 1280x720 while the
next engineering work is explicit:

1. extend the compiled form to typed numeric registers so
   unsupported GPU states still have a faster deterministic CPU fallback;
2. broaden the reusable GPU backend to blending, depth/stencil, scissor/masks and multiple
   draws after defining edge-coverage conformance; redesign pipeline persistence and
   resource reuse using the rejected-experiment evidence rather than retaining the
   slower per-frame cache;
3. broaden the now-recorded 160x90 and 1280x720 single-material gates to 1920x1080,
   multiple materials and a public visual-conformance corpus before general claims.

The existing verified speed claims remain the native scene cache/edit path and the GSAP
page report, each with its own workload boundary. Token accounting is unchanged: the
native Scene edit protocol measured an 84.0% serialized-payload reduction; this
arbitrary-HTML/Three.js runtime has no end-to-end token advantage proven yet.

## Reproduce

```powershell
cargo build -j 1 --release -p renderweave-web --bin rw-web-three-bench
target/release/rw-web-three-bench.exe `
  target/e2e/three/package/build/three.module.js fixtures/web/three-bench.js `
  160 90 30 10 -

node scripts/chrome-three-bench.mjs `
  --chrome "C:\Program Files\Google\Chrome\Application\chrome.exe" `
  --three target/e2e/three/package/build/three.module.js `
  --fixture fixtures/web/three-bench.js `
  --width 160 --height 90 --frames 30 --fps 10 `
  --out-dir target/bench/chrome-three
```

Hardware fragment execution must be requested explicitly:

```powershell
$env:RW_GPU_FRAGMENTS = '1'
target/release/rw-web-three-bench.exe `
  target/e2e/three/package/build/three.module.js fixtures/web/three-bench.js `
  1280 720 30 10 -
Remove-Item Env:RW_GPU_FRAGMENTS
```
