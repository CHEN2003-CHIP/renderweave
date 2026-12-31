# OffscreenCanvas and ImageBitmap interoperability

The Canvas bootstrap now exposes `OffscreenCanvas` and a lightweight `ImageBitmap`
transfer wrapper for render-to-texture, thumbnails, patterns and later compositing.

## Contract

- `new OffscreenCanvas(width,height)` owns a detached runtime Canvas element, proxies
  width/height and returns the ordinary 2D or WebGL context selected by getContext.
- `convertToBlob(options)` wraps the same PNG/JPEG/lossless-WebP asynchronous encoder as
  HTMLCanvasElement and resolves a Blob or rejects on conversion failure.
- `transferToImageBitmap()` ensures a 2D context, returns an ImageBitmap with dimensions
  and close(); drawImage, createPattern and WebGL texImage2D/texSubImage2D accept both
  OffscreenCanvas and ImageBitmap sources.
- The ImageBitmap wrapper shares the detached Canvas surface rather than allocating a
  second immutable pixel snapshot; close marks it closed but the current runtime does not
  yet reject later uses of a closed bitmap. Worker-thread transfer, structured cloning and
  ownership detaching are platform features outside this single-document runtime.

## Verification

`offscreen_canvas_draws_exports_and_transfers_bitmaps` fills a 20x20 OffscreenCanvas
orange, draws it onto a visible Canvas, transfers an ImageBitmap and draws that at x=20,
creates a CanvasPattern from the offscreen surface, uploads it through WebGL texImage2D
without error, and resolves convertToBlob to a PNG Blob over 40 bytes. Rendered pixels at
`(10,10)` and `(30,10)` are orange. The deterministic WebRuntime headless suite passes
**49/49**. This is API coverage without a release-performance or token claim.
