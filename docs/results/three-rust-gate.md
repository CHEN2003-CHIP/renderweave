# Three.js Rust shader and raster gate

This report records a correctness milestone for the Rust Web Runtime. It is not a
performance or full-compatibility claim.

## Pinned input

- Three.js 0.160.0 `build/three.module.js`
- SHA-256 `76dea8151bc9352aef3528b4262e249b2604f62543828328db978d060d61a495`
- The distribution is downloaded outside the repository and never modified.

## Verified path

`crates/renderweave-web/tests/three.rs` imports that module inside QuickJS and creates:

1. a marked-up 64x64 WebGL canvas;
2. `new THREE.WebGLRenderer({ canvas, antialias: false })`;
3. a red clear;
4. `Scene`, `PerspectiveCamera`, `BufferGeometry`, one position attribute, `MeshBasicMaterial`
   and `Mesh`;
5. `renderer.render(scene, camera)` followed by a Vello frame readback.

The real generated vertex and fragment programs are compiled by `renderweave-glsl`, linked
by name/type, reflected into WebGL, populated with matrices and color uniforms, executed by
the Rust IR interpreter for three vertices and one fragment, transformed with perspective
divide, and rasterized into the Rust/Vello canvas. The test passes when the final page center
is green rather than the initial red clear.

Observed command:

```powershell
$env:RW_THREE_PATH = (Resolve-Path 'target/e2e/three/package/build/three.module.js').Path
cargo test -j 1 -p renderweave-web --test three -- --ignored --nocapture
```

Result: `1 passed; 0 failed`.

`crates/renderweave-web/tests/headless.rs` also contains a network-independent general GLSL
test using a vec3 attribute, `mat4`, `vec2`, `vec3`, `float` uniforms, a non-simple fragment
expression and final-page pixel assertions. It runs in the ordinary test suite.

`crates/renderweave-glsl/tests/three_shaders.rs` separately compiles, links, executes and
checks the captured real Three.js vertex/fragment modules without browser files; it is
ignored unless `RW_THREE_SHADER_DIR` points at those generated sources.

A second external gate, `three_renderer_samples_a_data_texture`, creates a real
`THREE.DataTexture` (2x2 red/blue checker), uploads it with `texImage2D`, sets the sampler
uniform, and renders a UV-mapped `MeshBasicMaterial({ map: texture })`. The generated
`USE_MAP` fragment program calls the Rust texture sampler with perspective-interpolated
UV coordinates. The final frame must contain substantial red and blue regions; a solid
miss or a single sampled color fails the test. `renderweave-glsl/tests/runtime.rs` covers
the same varying/sampler path without Three.js.

The 6-argument WebGL 1 `texImage2D` overload accepts `Canvas`, `ImageData`, standalone
`Image` and DOM `<img>` sources. Pixel data comes from the existing Rust Canvas surface or
decoded-image registry, with straight-RGBA conversion plus `UNPACK_FLIP_Y_WEBGL` and
`UNPACK_PREMULTIPLY_ALPHA_WEBGL`. A byte-exact test verifies canvas row order, vertically
flipped ImageData and premultiplied translucent texels. `generateMipmap` builds stored
RGBA8 box-filtered chains for power-of-two 2D textures and each cube-map face; a test checks
levels 4x4 -> 2x2 -> 1x1 byte values and rejects non-power-of-two generation.
Typed-array and ImageData `texSubImage2D` update an arbitrary RGBA8 rectangle inside an
existing level; the same byte-exact test verifies destination offsets and out-of-bounds
rejection.

## What this proves

- QuickJS can load the unminified Three.js ES module graph and initialize the WebGL renderer.
- The renderer no longer fails at shader compilation for a standard unlit material.
- GLSL preprocessing, dead-branch removal, type resolution, reflection, uniform upload,
  matrix multiplication, helper calls, vector swizzles, power/mix/select and sRGB output run
  without Chromium, ANGLE, a GPU driver shader compiler or a separate shader process.
- Rust owns the compiled stages, linked programs, uniform values, texture upload storage,
  vertex buffers, vertex evaluation and final triangle pixels.
- Perspective-correct varyings, per-pixel fragment evaluation and typed texture-unit
  sampling run for an unmodified Three.js `DataTexture` material.
- The typed raster path has a real per-pixel depth buffer: `DEPTH_TEST`, all standard
  comparison functions, `depthMask`, `clearDepth`/`clear(DEPTH_BUFFER_BIT)`, and front/back
  face culling all alter `readPixels` and final Vello pixels in an end-to-end WebGL test.
- The same typed path owns a stencil buffer with scissored clear/write masks, separate
  front/back comparison functions, and `KEEP/ZERO/REPLACE/INCR/DECR/INVERT` update operations.

## What remains before a general Three.js claim

- Mip-LOD/minification selection (generated levels are stored), compressed/wider texture
  formats and the broader sampler API.
- Depth, culling and stencil are implemented on the typed GLSL path but are not yet
  mirrored by the compact legacy fast path.
- Framebuffer/render-target passes, lights, shadows, materials beyond the unlit slice,
  instancing, skinning, morphtargets, GLSL extensions and WebGL2/WebGPU.
- A multi-scene Three.js corpus and an end-to-end Three.js performance/resource benchmark.

No speed-up or memory ratio is claimed for Three.js from this gate. The existing measured
performance result remains the separate GSAP page report in `web-gsap-benchmark.md`.
