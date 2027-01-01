# JavaScript FontFace loading and activation

RenderWeave now exposes JavaScript FontFace and FontFaceSet. A FontFace accepts a
family, url(...) format(...) source and weight/style descriptors, enters loading
status, resolves loaded after Rust registers valid font bytes, or enters error status
when the source cannot be decoded. document.fonts supports add/delete/has/clear/size,
load/check/ready and iteration helpers.

Successful registration updates both rendering paths:

- The bytes are decoded from TTF, OTF, WOFF or WOFF2 and inserted into the document's
  CanvasFontRegistry, affecting later Canvas text immediately.
- An equivalent @font-face style element is appended to the DOM head, allowing
  Blitz/Parley to resolve the newly loaded family on subsequent layout/render.

The registry remains per ScriptedWebDocument, so independent workers do not share
mutable font state.

## Release parity experiment

Two 160x180, one-frame pages render the same Rust Font text with DejaVu Sans:

- static page declares CSS @font-face before scripts;
- dynamic page creates and loads FontFace from JavaScript, then draws after
  FontFaceSet.load resolves.

The upper 160x90 region is Canvas 2D text; the lower region is DOM text using the same
family. The dynamic page also verifies add/delete/has/size, face.status, face.loaded,
document.fonts.load, check and ready. Missing assertions throw inside the promise
chain, so rendering fails as an unhandled rejection if the API state is wrong.

All **6/6** checks passed:

- dynamic and static MP4 files are byte-for-byte identical;
- decoded RGB differs by zero at every channel and maximum difference is **0**;
- both Canvas and DOM regions contain rendered glyph pixels;
- the dynamic page's warm artifact cache is a verified hit with identical bytes.

Shared SHA-256 is
8ab0fb015d67c2547c7b1fa596dab65fd625216608b063a55bca854bd03dabd0.
The release CLI receipts were 84 ms dynamic, 74 ms static and 4 ms warm-cache hit;
external wall including process startup was 170.2, 160.1 and 93.3 ms. The small
timing delta is not a general performance claim; the material result is exact rendering
equivalence between dynamic and static declarations.

Dynamic font URL literals with TTF/OTF/WOFF/WOFF2 extensions participate in script
dependency hashing, in addition to the page source hash. Existing network pinning is
shared by local/data/allowlisted HTTP(S) font references.

## Supported slice and boundary

This stage verifies direct TTF url() loading through JavaScript, per-document Canvas
registration and injected DOM @font-face. The Rust registration path also decodes
WOFF1/WOFF2, but separate JavaScript WOFF parity is not re-probed here. Remote
FontFace follows the explicit allowlist/pin policy but is not separately executed by
this probe.

ArrayBuffer/TypedArray FontFace construction, local() source selection, unicode-range
face selection, descriptor breadth (stretch, feature/variation settings), true pending
network state/events, DOM/CSS unload after FontFaceSet.delete, CSS Font Loading event
types and worker-owned FontFaceSet remain open.

Preceding CSS/Chrome, remote-script and scene-scope probes pass unchanged. No model call
or token claim is added. Raw hashes, receipts, pixel checks and commands are in
[fontface-api.json](fontface-api.json). Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/fontface_api_probe.py
~~~
