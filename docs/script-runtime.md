# Script runtime boundary

`renderweave-script` is the isolated JavaScript adapter for the Rust Web Runtime. The
first implementation uses RQuickJS 0.15 / QuickJS-NG as a low-footprint engine for
deterministic, DOM-independent experiments. V8 remains a candidate for complete Web
compatibility; engine choice is not final.

## Deterministic clock

`ScriptRuntime::set_clock_ms` sets one explicit virtual timestamp used by both
`performance.now()` and `Date.now()`. No host wall clock participates. Time may move
forward or backward between samples, a required property for frame seeking and edit
replay.

The boundary accepts JSON-compatible values through `eval_json`, executes statements via
`execute`, and owns an isolated QuickJS runtime/context. The implementation currently
supports synchronous ECMAScript values such as classes, template strings, regular
expressions, closures, objects and arrays.

After each script, `ScriptRuntime` drains the engine's Promise and `queueMicrotask` job
queue to empty. A timer callback gets the same checkpoint before the event loop selects
the next timer. Jobs that throw surface as typed JavaScript errors. Rejected Promises
are tracked: rejections still unhandled at the checkpoint return
`ScriptError::UnhandledRejection`, while rejections handled by `.catch` in the same turn
clear normally.

## Virtual timers

The context installs deterministic `setTimeout`, `setInterval`, `clearTimeout`,
`clearInterval`, `requestAnimationFrame` and `cancelAnimationFrame` functions.
`ScriptRuntime::advance_to_ms(target)` runs ready callbacks ordered by due timestamp and
registration ID, advances the shared virtual clock, and lets callbacks enqueue nested
tasks. Zero-delay intervals are clamped to one millisecond and one advance is capped at
100,000 callback steps to prevent runaway scripts.

The scheduler is deterministic and synchronous. Promise/microtask checkpoints are
implemented; rendering opportunities, network tasks, mutation observers and full DOM
event propagation are not yet a browser event loop.

## Browser-layer boundary

QuickJS is only a language engine. GSAP and web scripts also expect `window`, `document`,
DOM nodes, computed styles, events, timers, animation-frame scheduling and browser
measurement APIs. Raw `ScriptRuntime` therefore remains engine-only; the explicit
`ScriptedWebDocument` adapter connects it to one `WebDocument`. V8-grade optimization and
complete Web API/spec coverage are still separate engine-selection gates.

## Blitz DOM and CSSOM bridge

`ScriptedWebDocument` owns one `WebDocument`, one `QuickJS` context and a browser-shaped
JavaScript wrapper layer. `crates/renderweave-web/src/dom.rs` contains only host
functions; `dom_bootstrap.js` contains the wrappers. The separation is deliberate:
JavaScript cannot maintain a shadow DOM or shadow layout that drifts from rendering.

The implemented surface currently includes:

- selector and ID lookup, cached wrapper identity, `parentNode`, child traversal,
  `appendChild`, `insertBefore`, `removeChild`, `contains`, `createElement`,
  `createElementNS` and `createTextNode`;
- `textContent`, `innerHTML`, `outerHTML`, attributes, `id`, `className`, `classList`,
  `Event`/`CustomEvent`, listener objects, `once`, bubbling, `stopPropagation`,
  `preventDefault` and `on<type>` handlers;
- inline `CSSStyleDeclaration` reads and writes, dynamic `getComputedStyle`, custom
  properties and shorthand-aware canonical `cssText`;
- `getBoundingClientRect`, `getClientRects`, `offsetParent`, offset geometry,
  `clientWidth/Height` and `scrollWidth/Height`;
- `window`, `navigator`, `location`, `screen`, `matchMedia`, viewport size and console
  capture, alongside the deterministic timer/animation-frame queue.

Geometry and CSSOM values come from Blitz. `getBoundingClientRect` uses Blitz's unrounded
layout geometry, applies the same accumulated 2D CSS transform chain as Blitz Paint and
snaps to CSSOM's 1/64 px unit. Tests cover an initial cascade transform, an inline style
relayout, a computed transform matrix and nested ancestor/child transforms. `offset*`
uses Blitz's CSSOM offset calculation; it intentionally does not include CSS transforms,
matching the specified offset geometry model.

Inline property writes go through Blitz's CSSOM declaration parser and are written back
to the element's canonical `style` attribute. This avoids depending on Blitz's lower-level
`set_style_property`, which in 0.3.0-beta.6 mutates an internal declaration block without
updating the serialized attribute. Invalid values are ignored; empty values remove the
property. Mutations set one dirty bit, and the next geometry/style read performs one
incremental Blitz resolve. A render always resolves at the explicit sample time.

This is still an incremental Web IDL implementation. It does not yet implement the full
Node/DOM event model, MutationObserver, layout observers, forms, selection, Shadow DOM,
complete Canvas 2D/WebGL, media elements or complete CSS parsing. Event bubbling and
target/bubble handlers are implemented; capture-phase ordering, shadow/composed events,
default activation behavior beyond `click()` dispatch, and browser-generated pointer,
keyboard, media and network events remain open.

## Document scripts and microtask checkpoints

`ScriptedWebDocument::new` collects classic `<script>` elements from the parsed Blitz DOM
in tree order and executes their inline source after the DOM bridge is installed. Non-JS
data blocks such as `application/json` remain inert. `ScriptedWebDocument::from_file`
also reads relative local `<script src>` files from the HTML file's directory. Both APIs
set `document.currentScript` around each script and restore it to `null` afterward.

Inline and external classic scripts share one ordered queue. Each script completes its
microtask checkpoint before the next classic script runs. `fixtures/web/scripted-page.html`
exercises inline code, a Promise microtask, an external local script, a timer, a skipped
module script and JSON data in one document; tests verify DOM/Canvas-visible effects and
the exact `inline -> microtask -> external -> DOMContentLoaded -> load -> timer` order.

`document.readyState` begins as `loading` while classic scripts run. After the script
queue drains, the runtime changes it to `interactive` and dispatches a bubbling
`DOMContentLoaded` event on `document`; it then changes to `complete` and dispatches
`load` on `window`. `Event` and `CustomEvent` objects carry target/currentTarget/path,
support bubbling through element parents to document and window, and honor `once`,
preventDefault and stopPropagation. `<script>` execution is still synchronous host
execution rather than a full browser task/rendering pipeline.

Dynamic classic scripts are also queued. `appendChild` and `insertBefore` enqueue script
elements when the current host script finishes; queued scripts execute in insertion order,
resolve their local `src` from the document directory, fire element `load` for external
sources and can enqueue further scripts. `fixtures/web/dynamic-loader.html` verifies an
external script, inline script, nested inline script, element `onload`, then
`DOMContentLoaded` and window `load`. A bounded queue rejects more than 10,000 scripts in
one turn. Dynamic `type=module` scripts enter the same module evaluator. Scripts inserted
as inert markup through `innerHTML` remain non-executing and are reported.

Unsupported loading shapes are visible rather than silently ignored:

- unmapped bare package specifiers, remote module URLs/maps and JSON import attributes are
  rejected explicitly;
- remote `http(s)`/`data`/`blob` external scripts are not fetched and produce a diagnostic;
  missing local files return a typed `ReadFile` error;
- scripts introduced through `innerHTML` are inert and produce a diagnostic;
  dynamically appended/inserted classic scripts execute through the queue described
  above;

Local ES modules are implemented through QuickJS's native module loader. Static
`<script type="module">` elements are deferred until classic scripts finish and then run
in document order before `DOMContentLoaded`. Relative `import` paths resolve from the
importing module, shared dependencies load once, named/default exports and strict module
semantics come from the engine, and dynamic classic/module insertion shares the bounded
host queue. Inline modules use deterministic virtual entry filenames under the document
directory. `module-loader.html` verifies an external graph, a second inline importer of
the cached module, DOM mutation, final pixels and lifecycle order.

Inline and local external import maps resolve exact and longest trailing-slash prefix
entries, scopes from most to least specific with global fallback, and literal dynamic
`import()` calls. Package-style `#name` and `#prefix/` keys use the same resolver. Targets
must be local files; SHA-256/384/512 integrity metadata is checked before module source is
declared for both imported and entry modules. Addresses in an external map resolve relative
to that map file. `fixtures/web/module-package-imports.html` covers exact, prefix, scoped
fallback, top-level await and dynamic package imports, with equal module results, execution
order and final pixels in Chrome and RenderWeave.

`SVGGeometryElement.getTotalLength()` is available on `path`, `rect`, `circle`, `ellipse`,
`line`, `polyline` and `polygon`. Path data and curve arc lengths come from the Rust kurbo
geometry implementation; basic shapes use the same user-unit geometry without applying
CSS transforms. HTML elements do not expose the SVG-only method.

Inline SVG serialization for usvg carries the Stylo-computed SVG presentation properties,
including fill, stroke, SVG font properties, opacity and display. This applies to static
elements and elements created or changed by scripts. The current Stylo lacks
`text-anchor`, so authored declarations in `<style>` blocks, external `.css` responses and
`style=` attributes are preserved through a custom property and restored to the standard
SVG property at the serialization boundary. Local `@font-face` TTF/WOFF assets can carry
pinned project fonts; the official NYT acceptance also records the SIL OFL license files.

CSS background gradients follow the ordinary background-size/repeat cascade. Regular
two-axis repeat grids above the legacy per-tile ceiling are recorded once as an anyrender
Pattern and cached by the CPU backend; irregular tiling uses a bounded fill fallback.

Generated composition time drivers call GSAP `seek(seconds, false)` for both the root and
each active scene. This runs `onUpdate` callbacks at every sampled timestamp so text or
attribute changes authored inside callbacks become part of the rendered frame. A real
GSAP regression covers root, scene and standalone root-document timelines independently.
Standalone named timelines use their host's data-start and duration as local time. Template
root data-width/data-height values become inline box dimensions during expansion, while
direct DOM properties such as GSAP `innerText` are no longer mistaken for CSS style keys.

This is not yet the HTML parser's exact script lifecycle. Blitz has already built the
complete DOM before scripts run, so parser-blocking `document.write` ordering, `defer`/
`async` network scheduling and network module fetching are not modeled. Unmapped bare
package specifiers, remote modules/maps, JSON/CSS module attributes, WASM/native modules
and web-worker module graphs are rejected explicitly. Those are next gates before
arbitrary-site compatibility.

## Canvas 2D adapter

`HTMLCanvasElement.getContext('2d')` now connects one QuickJS context wrapper to a Rust
`CanvasSurface` (`crates/renderweave-web/src/canvas.rs`). The backing pixmap and drawing
state are Rust-owned. Blitz sees the canvas through its custom-widget protocol; the widget
paints an immutable bitmap snapshot that Vello CPU samples into the document display list
at the element's CSS box. Canvas resizing resets the backing store and drawing state, and
CSS scaling samples the backing store to the laid-out box.

Implemented Canvas 2D behavior includes:

- solid CSS colors through `fillStyle`/`strokeStyle`, `lineWidth`, `globalAlpha`, line
  caps/joins/miter limit and the Canvas composite-operation names mapped to Skia blend
  modes;
- `save`/`restore`, translate/scale/rotate, six-value `transform`/`setTransform` and
  `resetTransform`;
- linear and zero-inner-radius radial `CanvasGradient`s with validated color stops,
  gradient identity across `save`/`restore`, and global-alpha modulation;
- `fillRect`, `strokeRect`, `clearRect`, begin/close path, move/line, quadratic and cubic
  curves, rectangles, elliptical arcs, fill/stroke and path clipping with nonzero/even-odd
  rules;
- dashed strokes through `setLineDash`, `getLineDash` and `lineDashOffset`, including odd
  array normalization and save/restore behavior;
- one-line solid-color `fillText` and `measureText` using local system fonts selected from
  CSS-style Canvas font shorthand (pixels, common weights/italic and named/generic
  families), with left/center/right alignment, baseline modes and current CTM/clip;
- backing-store `getImageData`, `putImageData` with dirty rectangles, `createImageData`
  and the `ImageData` constructor.
- `new Image()` loading for local PNG/JPEG/GIF/WebP files and base64 `data:` URLs, with
  decoded Rust-owned pixels, natural dimensions and microtask-delivered `load`/`error`
  events;
- `drawImage(source, dx, dy)` and `(source, dx, dy, dw, dh)` for canvas-to-canvas blits and
  decoded `Image` sources, including scaling, transforms, clips, alpha and blend
  compositing.

Seven integration tests verify exact page pixels after 2D fills, circle paths, pixel
readback/writeback, gradients, dashes, system-font text, save/restore, transforms,
clipping, canvas/image blits, backing-store resize and sampling.
The adapter is intentionally fail-closed: `strokeText`, DOM `<img>`/video/ImageData
`drawImage` sources, nine-argument source-rectangle `drawImage`, network/blob image
fetching, non-base64 data URLs, patterns,
non-zero-radius radial gradients and `arcTo` currently throw or report that they
are unsupported instead of returning fabricated pixels. Canvas text remains a system-
font slice: JavaScript `FontFace`, bidi/complex shaping, color glyphs and fallback across
multiple fonts remain open gates. DOM text separately supports local `@font-face`
webfonts through Blitz/Parley, and Canvas reads static CSS registrations from its
document-scoped registry as described below.

## DOM image elements

`HTMLImageElement` is implemented for local PNG/JPEG/GIF/WebP/static-SVG files and
base64 `data:` URLs. SVG is rasterized through pure-Rust `resvg/usvg 0.50.0`, aligned
with Blitz's SVG paint stack; system-font text, gradients and transforms are
supported for static SVG trees. `ScriptedWebDocument` preloads markup `<img src>` resources before classic scripts
run, registers their premultiplied RGBA pixels in Rust and attaches a Blitz custom
widget. The widget reports natural intrinsic dimensions, so ordinary markup without
explicit dimensions participates in CSS replaced-element layout; CSS width/height then
scale the bitmap through Vello under the computed `object-fit` and `object-position`
transform, clipped to the content box. Changing an element's `src` replaces the widget,
triggers layout damage and delivers `load`/`error` through a microtask.

`dom-image.html` tests an unmodified markup image, natural dimensions, CSS layout,
final-page RGB pixels, a subsequent data-URL replacement and changed CSS geometry.
CSS `background-image` URL layers use the local deterministic NetProvider; relative
files plus base64/percent data URLs work and network URLs fail explicitly. Static
`img[srcset]` density/width selection and `<picture>` media/type fallback are supported at
DPR=1 and expose the selected `currentSrc`. Network/blob image fetching, complex media
queries, runtime srcset mutation, animated/scripted SVG, cross-origin policies and lazy
loading remain open.

DOM `@font-face` rules load local TTF/OTF, WOFF and WOFF2 through the same local
provider. Blitz decompresses WOFF resources with `wuff`, maps CSS family/weight/style/
width descriptors into Parley's font collection and uses them in layout and glyph paint.
TTF, WOFF, WOFF2 and data-URL WOFF2 for the same face produce pixel-identical Rust
output. Canvas lookup independently populates a document-scoped registry from static CSS
and checks registered families before system fonts.

## WebGL 1 context foundation

`canvas.getContext('webgl')` now creates a real `WebGLRenderingContext` bound to the same
Rust/Vello backing surface as Canvas 2D. The implemented WebGL state layer includes
validated `clearColor`, four-channel `colorMask`, bottom-left-origin scissor rectangles,
`enable/disable(SCISSOR_TEST)`, color clears, context attributes and common metadata
constants. `clear(COLOR_BUFFER_BIT)` writes premultiplied Rust pixels and is composited by
the real page widget; a test verifies opaque blue clear, a half-alpha scissored clear and
green-only color masking at exact final-page pixels. `readPixels(RGBA, UNSIGNED_BYTE)`
reads those pixels back in bottom-left WebGL coordinates as straight RGBA into a typed
array, validates destination bounds, and maintains a clear-on-read `getError()` state.
WebGL errors are sticky: the first unread error wins, later errors are discarded, and
`getError()` clears it to `NO_ERROR`.
`clearColor` clamps finite components to `[0,1]` and maps non-finite components to zero.
`WebGLBuffer` objects and target bindings are live for `ARRAY_BUFFER` and
`ELEMENT_ARRAY_BUFFER`: `bufferData`, `bufferSubData`, `getBufferParameter(BUFFER_SIZE)`
and deletion store and update byte data in Rust with bounds checks; `BUFFER_USAGE`
reports the last storage hint. Unknown buffer target/parameter enums return null and set
`INVALID_ENUM`. `bufferData` rejects invalid targets or usage enums and
`bufferSubData` rejects invalid targets with `INVALID_ENUM` before touching stored data.
Deleted buffer handles cannot be rebound; `bindBuffer` validates live object identity and
reports `INVALID_OPERATION`.
Sixteen vertex attribute slots retain enabled state, bound buffer, component
size/type, normalization, stride/offset and four-component constant values. These
buffers and attributes feed the constrained program pipeline described below.

The first drawing vertical slice accepts a deliberately small GLSL ES 1.0 program shape:
one `attribute vec2` attribute, optional additive `uniform vec2` offset, optional `mat4`
clip transform and one unary `uniform vec4` fragment color. Shader/program creation,
source storage, compile/link status, attrib/uniform locations, `uniform4f` and
`uniformMatrix4fv` are live. The fragment color may alternatively be a literal
`gl_FragColor = vec4(r,g,b,a)`; a literal-magenta program is verified at final-page
pixels. A `uniform vec3` with `gl_FragColor = vec4(u_rgb, 1.0)` and `uniform3f` is also
supported and reflected as `FLOAT_VEC3`. `getProgramParameter` handles `LINK_STATUS`, active
attribute/uniform counts, while `getActiveAttrib`/`getActiveUniform` expose names, sizes
and types for the supported vec2, vec4 and mat4 declarations. `createShader` accepts only
vertex/fragment shader enums; other types return null and set `INVALID_ENUM`.
Unknown shader/program parameter enums likewise return null with `INVALID_ENUM`.
Supported metadata pnames include shader `SHADER_TYPE`, `DELETE_STATUS`, program
`DELETE_STATUS` and `ATTACHED_SHADERS`.
`getShaderSource` returns stored GLSL source and `getAttachedShaders` enumerates the
vertex/fragment shaders attached to a program. `detachShader` removes an attached stage
`shaderSource`, `compileShader` and `linkProgram` reject wrong object types with
`INVALID_OPERATION`.
Replacing shader source clears compiled state/descriptor/log until the next successful
compile, preventing stale program data from being reused.
Attaching a shader or changing an attribute binding invalidates an existing link;
`LINK_STATUS` remains false until `linkProgram` succeeds again.
and invalidates the program link. `useProgram` accepts only linked programs (or null);
using a detached/unlinked program enters `INVALID_OPERATION`. `attachShader` and
`detachShader` reject non-program or non-shader objects with `INVALID_OPERATION`.
Supported `drawArrays`
`TRIANGLES` calls read typed `vec2` attributes from Rust buffers, apply the offset and
rasterize an anti-aliased triangle into the Vello page surface. `uniform2f`/`uniform2fv`,
`uniform3f`/`uniform3fv` and `uniform4f`/`uniform4fv` feed scalars or typed arrays into the
vec2 offset and vec4/vec3 color uniforms. Passing `null` (or the `null` returned by
`getUniformLocation` for an inactive uniform) to any scalar, vector or matrix uniform
setter is a silent no-op, as required by WebGL; invalid non-null handle objects still
raise the documented error;
`validateProgram`/`VALIDATE_STATUS` and `isProgram`/`isShader`/`isBuffer` report object
validity, including deletion of buffers. Deleted shaders/programs are retained only as
inert references: `isShader`/`isProgram` return false, links clear, and deleting the
active program unbinds it. A test verifies red inside and unchanged background outside.
`drawElements` supports indexed `TRIANGLES`
through `ELEMENT_ARRAY_BUFFER` with unsigned byte/short indices and byte offsets; a second
test redraws the same geometry green through a `Uint16Array` index buffer. Arbitrary GLSL,
`drawArrays(TRIANGLE_STRIP, ...)` submits overlapping sliding triples and is verified by
a four-vertex rectangle; because triangles are currently submitted separately, shared
edges may double-blend when `BLEND` is enabled. Other primitive topologies remain open.
`drawArrays(TRIANGLE_FAN, ...)` expands to a temporary unsigned-short element buffer,
reuses indexed triangle rasterization, restores the previous element binding and deletes
the temporary buffer. A four-vertex fan rectangle is verified in final-page pixels.
This compact one-attribute/one-color path remains the fast path for simple programs. The
general Rust GLSL execution path below adds typed matrices, multiple uniforms and
Three.js-generated shaders without removing those tested fast-path guarantees.
`SCISSOR_TEST` and `colorMask` apply to both clears and triangle fragment writes; partial
masks preserve disabled RGBA channels and re-premultiply the resulting pixel.
`getParameter` reports the current `SCISSOR_BOX` and `VIEWPORT`, plus truthful configured
limits `MAX_VERTEX_ATTRIBS=16` and `MAX_VIEWPORT_DIMS=[16384,16384]`.
`IMPLEMENTATION_COLOR_READ_FORMAT` and `IMPLEMENTATION_COLOR_READ_TYPE` report the actual
`readPixels` pair `RGBA` / `UNSIGNED_BYTE`.
Unknown `getParameter` pnames return null and set `INVALID_ENUM`.
`getShaderPrecisionFormat` reports f32-compatible range/precision values for the six
lowp/mediump/highp float/int precision enums and rejects unknown enums.
Texture upload storage has a configured limit of `MAX_TEXTURE_SIZE=4096`, eight fragment
texture units and eight combined units. RGBA8 base-level sampling and unit bindings work
through the typed shader path. `generateMipmap` stores complete RGBA8 box-filtered chains
for power-of-two 2D and cube faces, while LOD/minification selection, compressed formats
and wider pixel types remain open. `MAX_VARYING_VECTORS` reports 8 and vertex/fragment uniform vector capacity reports
256. `texImage2D` supports the typed-array/`ArrayBuffer`/null overload and the WebGL 1
object overload for Canvas backing stores, `ImageData`, standalone `Image` and DOM `<img>`.
The Rust canvas/image backend converts those sources to RGBA8; `pixelStorei` tracks
`UNPACK_ALIGNMENT`, `UNPACK_FLIP_Y_WEBGL`, `UNPACK_PREMULTIPLY_ALPHA_WEBGL` and color-space
conversion state, and object uploads apply row flipping and alpha premultiplication.
`texSubImage2D` accepts both the 9-argument typed-array/`ArrayBuffer` overload and the
7-argument Canvas/ImageData/Image object overload. Both copy a validated RGBA8
sub-rectangle into an existing texture level without replacing other texels; object updates
share the flip-Y and premultiply-alpha unpack rules.
`viewport(x, y, width, height)` is stored in Rust and maps post-divide NDC vertices into
the selected bottom-origin sub-rectangle before rasterization; a test shifts the same
triangle into a right-side viewport and verifies its final yellow pixels.
Vertex position attributes accept `BYTE`, `UNSIGNED_BYTE`, `SHORT`, `UNSIGNED_SHORT`,
`INT`, `UNSIGNED_INT` and `FLOAT`; normalized integer components use their standard
ranges, and default stride is derived from component size × attribute size. A normalized
`Uint8Array` vertex test verifies the cyan triangle in final-page pixels.
Disabled vertex attribute arrays consume their four-component constant values;
`vertexAttrib1f/2f/3f/4f` and `vertexAttrib1fv/2fv/3fv/4fv` update those values with
WebGL's default `(0,0,0,1)` fill behavior. The general GLSL vec3 test binds position to a
buffer while supplying a second vec3 attribute entirely through `vertexAttrib3f`.
`BLEND` disabled makes fragments replace the destination with `Source`. Enabled fragments
use `SourceOver` for `blendFunc(SRC_ALPHA, ONE_MINUS_SRC_ALPHA)` and additive `Plus` for
`blendFunc(SRC_ALPHA, ONE)` / `(ONE, ONE)`. Half-alpha triangle tests verify replacement,
SourceOver and additive pixels; unsupported factor pairs enter `INVALID_ENUM`.
`blendFuncSeparate` additionally recognizes Three.js's full normal tuple
`(SRC_ALPHA, ONE_MINUS_SRC_ALPHA, ONE, ONE_MINUS_SRC_ALPHA)` and additive tuple
`(SRC_ALPHA, ONE, ONE, ONE)` without weakening rejection of other combinations.
With `RW_GPU_FRAGMENTS=1` and reconciliation disabled, opaque default canvases admit both
equations into lazy hardware pipelines backed by a premultiplied RGBA8 target. GPU shades
and blends the interior triangles, hardware applies scissor, and a 0.05-pixel CPU
coordinator replays contour pixels with integer compositing. The real transparent PBR
result and its two-level non-byte-identical boundary are recorded in
`docs/results/three-native-blend-benchmark.md`; offscreen and depth/stencil blends remain
on the CPU path.
`RW_GPU_DEFER_BLEND=1` keeps that target resident across consecutive admitted draws,
captures per-draw Program/texture snapshots and flushes on observation/dependency
boundaries. It replays ordered CPU compositing for a narrow contour-candidate union before
exposing the frame. The opt-in result and its cold-start boundary are recorded in
`docs/results/three-deferred-blend-benchmark.md`.
Opaque RGBA8 texture framebuffers use the same native blend/target path: bottom-first FBO
rows are converted to the top-first session seed and reversed on writeback, with a flush
before framebuffer changes or `readPixels`. The tested RenderTarget chain and its distinct
six-level texture-quantization boundary are recorded in
`docs/results/three-deferred-fbo-benchmark.md`; transparent FBOs and depth/stencil blends
remain on CPU.
`blendEquation(FUNC_ADD)` is accepted; subtract/reverse-subtract equations remain
unsupported and enter `INVALID_ENUM`.
`enable`/`disable` retain the standard WebGL 1 capability state needed by Three.js during
initialization. `SCISSOR_TEST`, `BLEND`, `DEPTH_TEST`, `CULL_FACE` and `STENCIL_TEST`
change typed GLSL rasterization; remaining fixed-function gates are listed below.

## Typed Rust GLSL execution and Three.js gate

`renderweave-glsl` is a separate Rust crate. It lifts the GLSL ES 1.00 surface syntax used by
Three.js (`attribute`, `varying`, `gl_FragColor`, legacy texture names, const parameters and
uniform bindings), lets Naga preprocess and type-check the source, then executes the typed
IR directly in this project. There is no browser, ANGLE or native shader compiler process.

The CPU interpreter covers floating/integer/boolean scalars, vectors, column-major matrices,
constructors, swizzles, access chains, pointers, local/global stores, function calls,
branches, loops, `discard`, selected math/relational operations, type conversion and
uniforms. The linked program reflects attribute and uniform names/types through
`getActiveAttrib`, `getActiveUniform`, `getAttribLocation` and `getUniformLocation`.
`uniform1f/1i`, `uniform2i/3i/4i` and integer-vector array setters, floating vector
setters, `uniformMatrix2fv/3fv/4fv`, typed buffer uploads and
`drawArrays(TRIANGLES/TRIANGLE_STRIP/TRIANGLE_FAN)` plus indexed triangles reach the Rust
program and Vello backing surface.

The external gate is an unmodified, SHA-256-pinned Three.js 0.160.0 `three.module.js`: its
`WebGLRenderer` initializes, clears the canvas, compiles the real generated
`MeshBasicMaterial` vertex/fragment template, sets camera matrices and `diffuse`/`opacity`,
uploads one `BufferGeometry` position attribute and renders a green triangle over a red
clear. `tests/three.rs` checks the final Vello pixel; `tests/headless.rs` keeps a
network-independent vec3/mat4/uniform/discard-compatible execution test. The full generated
shader modules also compile, link and execute in `renderweave-glsl/tests/three_shaders.rs`.

The typed path now evaluates fragments per covered pixel. Vertex outputs are passed as
named varyings with perspective-correct barycentric weights, and fragment entry arguments
receive those interpolated values. Combined WebGL `sampler2D` declarations are split into
texture and sampler handles for Naga; the Rust interpreter resolves the WebGL texture unit,
applies repeat/clamp/mirrored wrapping and samples the stored RGBA8 base level (nearest or
basic bilinear). The real Three.js gate uploads a `DataTexture`, executes the generated
`USE_MAP` shader and verifies that both red and blue texture regions reach the Vello frame.

The typed rasterizer also owns a real depth buffer. `clear(DEPTH_BUFFER_BIT)` and
`clearDepth` honor scissor and `depthMask`; all WebGL 1 comparison functions (`NEVER`
through `ALWAYS`) are evaluated per fragment before color blending. `depthMask(false)`
lets a nearer fragment write color without replacing stored depth. `CULL_FACE`, all three
cull modes and `CW`/`CCW` `frontFace` are evaluated from post-projection triangle winding.
An end-to-end test verifies red/green/blue/yellow depth ordering, masked depth writes,
depth test disable, front-face retention and front-face culling through `readPixels`.

The stencil attachment supports scissored `clear(STENCIL_BUFFER_BIT)`, `clearStencil`,
front/back comparison functions and value masks, independent front/back write masks, and
`KEEP`, `ZERO`, `REPLACE`, saturating/wrapping increment/decrement and invert operations.
Stencil failure suppresses color output; depth failure applies the z-fail operation before
suppressing color. Tests cover `REPLACE`, `EQUAL`, `NOTEQUAL` and `stencilMask(0)` behavior.

This slice remains deliberately narrow. Framebuffers,
mipmaps and broader texture formats, broad GLSL built-ins, multiple materials/lights/
shadows, WebGL2/WebGPU and a larger Three.js corpus remain open. Passing one unlit material
with one texture is evidence of a working Rust shader/raster slice, not general Three.js or
HyperFrames compatibility.

## Real GSAP probe

`rw-web-gsap-probe` loads an unmodified `gsap.min.js` distribution into QuickJS and runs:

```js
globalThis.timeline = gsap.timeline({ paused: true });
timeline.to('.box', { x: 90, duration: 1, ease: 'none' }, 0);
timeline.seek(0);
```

The fixture starts with a cascading `transform: translateX(10px)` and an absolute box at
`(20, 25)`. GSAP reads the real computed matrix from Blitz; after a timeline targeting
`x: 90`, the CSSOM box moves `30 -> 70 -> 110` at `t=0`, `0.5`, `1`. The probe renders each
sample and requires three distinct Vello frames. The automated external test is
`tests/gsap.rs`, ignored by default because the GSAP distribution is downloaded rather
than redistributed.

GSAP 3.15.0 is fetched from the pinned npm tarball in a separate CI job. Both the tarball
and extracted `gsap.min.js` are SHA-256 verified. The tarball hash is
`d2e33ad202d4811e9084883f7ff9a27967ac4095caef51ca4c9d20697a253b1c` and the script hash is
`92bb9a96476f983d212a2bc4f54c889039c1696dd4461d40a736860938570fbb`.

This required concrete browser shims rather than mock pixels: `document.createElement`
feature probes, `querySelectorAll`, `getComputedStyle`, `parentNode`/`offsetParent`,
element geometry probes, and a style Proxy that translates cascading property names to
Blitz inline CSS. A paused GSAP timeline advancing by `seek()` now changes real rendered
pixels.

The compatibility surface is still intentionally small. Auto-playing ticker behaviour,
other plugins, SVG transforms, timeline callbacks, text effects and arbitrary GSAP
effects have not been admitted. Passing this probe is evidence of a real vertical slice,
not general web-script compatibility.
