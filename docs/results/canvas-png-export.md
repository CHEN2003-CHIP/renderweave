# Canvas image export: PNG, JPEG and WebP

> Historical stage: lossless-only WebP was later replaced by quality-controlled lossy
> VP8 with lossless alpha. See [canvas-lossy-webp.md](canvas-lossy-webp.md) for the
> current contract, benchmark and tolerance.

The Web Canvas element exports its current backing store as PNG, JPEG or WebP through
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
  String parts encode as UTF-8, including surrogate pairs; it exposes `size`, lower-cased
  `type`, `arrayBuffer()`, `bytes()`, async `text()` and `slice()`. Invalid UTF-8 byte
  sequences decode to U+FFFD. This is not a complete browser multipart Blob/stream surface.
- PNG quality arguments are accepted and ignored, as expected for lossless PNG. JPEG
  quality is finite-clamped to `[0,1]`, defaults to 0.92, and maps to encoder quality
  1-100. Transparent pixels composite onto black by using the stored premultiplied RGB
  bytes as JPEG RGB without alpha, so half-transparent red becomes approximately
  `[128,0,0]` at full JPEG alpha.
- WebP uses the pinned image crate's deterministic lossless VP8L encoder with straight
  RGBA8 input. It preserves transparency and ignores quality. JPEG/WebP never share a
  mislabeled container or MIME type.

## Verification

`canvas_png_data_url_and_blob_preserve_straight_alpha_pixels` paints a 4x4
`rgba(255,64,0,0.5)` region on an 8x8 Canvas and verifies:

- the data URL prefix and nontrivial base64 payload length;
- repeated export produces the same string;
- an unsupported `image/avif` data URL yields `data:,`;
- creating an Image from the exported URL decodes at 8x8 and drawing it onto a second
  Canvas followed by `getImageData` preserves RGB within two levels and alpha 128 within
  two levels;
- `toBlob` asynchronously produces a `Blob` with `type=image/png`, size above 100 bytes
  and the exact eight-byte PNG signature `89 50 4E 47 0D 0A 1A 0A`;
- unsupported `toBlob` MIME types yield `null`, and a non-function callback throws
  `TypeError`.

`canvas_jpeg_and_webp_exports_respect_alpha_and_container_signatures` fills an 8x8 Canvas
with `rgba(255,64,0,0.5)` and checks:

- deterministic data URLs with `image/jpeg` and `image/webp` prefixes;
- JPEG decode through the runtime Image loader, drawImage and getImageData produces an
  opaque pixel near premultiplied-on-black `[128,32,0,255]`;
- lossless WebP roundtrip restores straight `[255,64,0,128]` within two levels;
- asynchronous JPEG/WebP Blobs have matching MIME types, substantial sizes and valid
  `FF D8 FF` / `RIFF....WEBP` signatures.

The complete deterministic WebRuntime headless suite currently passes **47/47**. Export is
product capability evidence rather than a release-performance or token claim. Lossy WebP
is not available through the current encoder; complete MIME multipart/text Blob semantics
remain separate gaps.
