# Native GPU color write masks

Partial WebGL `colorMask` state is no longer an automatic CPU fallback for deferred native
transparent compositing.

## Contract

- GpuCompositeSession draw state carries four mask bits. Blend pipeline cache keys include
  that mask and use wgpu ColorWrites bits, so at most 16 masked variants share the same
  bounded process-local pipeline cache with blend/depth state.
- Deferred WebGL composition snapshots `colorMask` per queued draw. Disabled channels keep
  the resident destination bytes while enabled channels execute the normal hardware blend
  and depth rules. Default-canvas and raw RGBA8 FBO sessions use the same path.
- CPU full-suffix contour replay applies the same per-draw mask after factor evaluation,
  retaining prior destination values for masked channels. Hardware readback remains the
  final frame except for contour candidates.
- The non-deferred per-draw compositor remains full-mask only; partial masks require
  `RW_GPU_DEFER_BLEND=1`. Opaque fragment, scissor and clear color masks keep their
  separate existing paths.

## Verification

The release GPU ordered-uniform session test adds a two-pixel channel mask over
destination `[10,20,30,255]`: red and blue write, green/alpha are masked. Every output
becomes `[255,20,0,255]`, confirming both masked retention and enabled-channel writes.
All 15 release GPU tests pass. The deterministic CPU WebRuntime headless suite remains
46/46 (including its existing color-mask clear/simple-triangle coverage).

This stage extends WebGL state conformance and does not claim a newly measured
end-to-end performance speedup or token reduction.
