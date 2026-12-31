# Canvas PNG export: `toDataURL` and `toBlob`

The Web Canvas element now exports its current backing store as PNG through both
`HTMLCanvasElement.toDataURL` and `HTMLCanvasElement.toBlob`.

## Contract

- `CanvasSurface::encode_png` flushes any pending native blend batch through the normal
  snapshot path, then converts Rust's premultiplied RGBA8 backing pixels to straight RGBA8
  before invoking the existing `image` crate PNG encoder. Fully transparent pixels emit
  RGB zero; other pixels use rounded unpremultiplication and retain alpha.
- `toDataURL(type='image/png')` returns a deterministic
  `data:image/png;base64,...` string. Type matching is case-insensitive. Unsupported MIME
  types return the specified `data:,` fallback rather than a mislabeled image.
- `toBlob(callback,type='image/png')` snapshots the encoded bytes and invokes the callback
  asynchronously through `queueMicrotask` with a Blob. Unsupported MIME types call back
  with `null`; non-function callbacks throw `TypeError`.
- The bootstrap Blob supports byte arrays, strings, ArrayBuffers and typed-array views.
  It exposes `size`, lower-cased `type`, `arrayBuffer()`, `bytes()` and `slice()` for the
  binary export workflow. This is a compact binary Blob implementation, not a complete
  browser MIME multipart or text-encoding surface.
- PNG quality arguments are accepted and ignored, as expected for lossless PNG. JPEG and
  WebP encoders are not silently substituted.

## Verification

`canvas_png_data_url_and_blob_preserve_straight_alpha_pixels` paints a 4x4
`rgba(255,64,0,0.5)` region on an 8x8 Canvas and verifies:

- the data URL prefix and nontrivial base64 payload length;
- repeated export produces the same string;
- an unsupported `image/jpeg` data URL yields `data:,`;
- creating an Image from the exported URL decodes at 8x8 and drawing it onto a second
  Canvas followed by `getImageData` preserves RGB within two levels and alpha 128 within
  two levels;
- `toBlob` asynchronously produces a `Blob` with `type=image/png`, size above 100 bytes
  and the exact eight-byte PNG signature `89 50 4E 47 0D 0A 1A 0A`;
- unsupported `toBlob` MIME types yield `null`, and a non-function callback throws
  `TypeError`.

The complete deterministic WebRuntime headless suite currently passes **38/38**. Export is product
capability evidence rather than a release-performance or token claim; JPEG/WebP output and
complete MIME Blob semantics remain separate gaps.
