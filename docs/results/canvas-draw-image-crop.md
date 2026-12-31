# Canvas2D source-rectangle `drawImage`

The Web Canvas bridge now accepts all three standard `drawImage` overloads. The
nine-argument form crops a source rectangle from a Canvas or decoded Image and maps it
to an independent destination rectangle; previously it raised `NotSupportedError`.

## Contract

- JavaScript accepts 3, 5 or 9 total arguments and requires all coordinates to be finite.
  It forwards `[dx,dy]`, `[dx,dy,dw,dh]`, or
  `[sx,sy,sw,sh,dx,dy,dw,dh]` unchanged to the Rust surface.
- Rust maps the full source pixmap into destination space with one affine transform:
  `scale = destination / source_rect` and
  `translation = destination_origin - source_origin * scale`. TinySkia clips the original
  pixmap to its backing-store bounds, so a partially or wholly out-of-bounds source
  rectangle naturally contributes only its available pixels.
- Destination scaling, negative-scale mirroring, current transform composition,
  antialiasing, image smoothing, global alpha, composite mode and clip remain on the
  existing draw-pixmap path. Non-positive source sizes and zero destination dimensions
  are deterministic no-ops.
- Canvas and decoded Image sources both pass through
  `draw_premultiplied_from`; no second compositing implementation was introduced.

## Verification

`canvas_draw_image_blits_scales_and_crops_another_canvas_backing_store` paints a 20x10
source canvas with orange, green and yellow regions, keeps the earlier 3- and
5-argument draws, then draws only the right 10x10 region into a 20x10 destination at
`(60,30)` with a 2x horizontal scale. Direct rendered-frame assertions check the original
orange blit, the scaled blit, the cropped green and yellow halves, and untouched background. The
complete WebRuntime headless suite passed **33/33** in the deterministic CPU arm.

`fixtures/web/canvas-draw-image-crop.js` is the shared benchmark/probe workload. A run of
the debug-profile benchmark executable at 64x64, two frames and 10 fps emitted two distinct frames with
final hash `7ea99f0dfc53aa91`; the rendered output contains the exact cropped colors
`22,163,74` and `234,179,8` produced by the source-right half. Its raw functional record
is [canvas-draw-image-crop.json](canvas-draw-image-crop.json). These timings are a
correctness probe in the debug profile and make no release-performance claim.

The GPU-enabled headless matrix also ran the new FBO depth continuation and native blend
tests successfully. One pre-existing simple-triangle antialias threshold test,
`webgl_context_clears_real_canvas_pixels_with_scissor_and_color_mask`, reported
`[128,128,0,255]` under `RW_GPU_FRAGMENTS=1` instead of its CPU-oriented threshold; the
unmodified CPU suite remains 33/33. This Canvas2D change does not touch that WebGL path.
