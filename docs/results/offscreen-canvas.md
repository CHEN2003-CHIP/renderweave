# OffscreenCanvas and ImageBitmap interoperability

The Canvas bootstrap now exposes `OffscreenCanvas` and immutable `ImageBitmap`
snapshots for render-to-texture, thumbnails, patterns and later compositing.

## Contract

- `new OffscreenCanvas(width,height)` owns a detached runtime Canvas element, proxies
  width/height and returns the ordinary 2D or WebGL context selected by getContext.
- `convertToBlob(options)` wraps the same PNG/JPEG/lossless-WebP asynchronous encoder as
  HTMLCanvasElement and resolves a Blob or rejects on conversion failure.
- `transferToImageBitmap()` snapshots the complete backing store into an immutable
  ImageBitmap and clears the OffscreenCanvas pixels without resetting its context state.
  Modifying the source afterward cannot change the bitmap.
- `createImageBitmap(source, options)` asynchronously snapshots Canvas, OffscreenCanvas,
  ImageBitmap, ImageData or decoded HTMLImage/Image sources. Integer crop rectangles (`sx/sy/sw/sh`), positive
  `resizeWidth/resizeHeight` and bilinear or `pixelated` resizing are supported; invalid
  rectangles and closed bitmap sources reject with named errors.
- ImageBitmap width/height are read-only. `close()` marks ownership released and later
  drawImage/createPattern calls reject it with `InvalidStateError`; WebGL texture upload
  records `INVALID_OPERATION`. drawImage,
  createPattern and WebGL texImage2D/texSubImage2D continue to accept valid OffscreenCanvas
  and ImageBitmap sources.
- Worker-thread transfer, structured cloning and cross-realm ownership detaching remain
  platform features outside this single-document runtime.

## Verification

`offscreen_canvas_draws_exports_and_transfers_bitmaps` fills a 20x20 OffscreenCanvas
orange, draws it onto a visible Canvas, transfers an ImageBitmap and verifies the source
was cleared. The source is then painted blue: the transferred bitmap still renders orange
at x=20 while the live OffscreenCanvas renders blue at x=40. A cropped/resized
`createImageBitmap` resolves as 6x5, closed-bitmap drawing rejects, CanvasPattern and
WebGL upload succeed, and convertToBlob resolves to a PNG Blob over 40 bytes. Rendered
pixels at `(10,10)` and `(30,10)` are orange and `(45,10)` is blue. The deterministic
WebRuntime headless suite passes **56/56**. This is API correctness evidence without a
release-performance or token claim.
