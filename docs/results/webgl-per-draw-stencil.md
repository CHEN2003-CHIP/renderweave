# Stateless per-draw native stencil and depth composition

The resident deferred session already carried depth and stencil across a batch. This
stage closes the other execution mode: each synchronous native composite draw can now
seed and return caller-owned depth and stencil state without forcing
`RW_GPU_DEFER_BLEND=1`.

## Boundary and API

`GpuCompositor::render_with_state` accepts a `GpuCompositorState`: the existing color
composition, optional top-row-first depth and stencil seeds, a `GpuDepthState`, and a
`GpuStencilState`. The compositor still reuses its RGBA8/depth-stencil target allocation.
Each call seeds the authoritative browser state, executes one draw, submits, and returns a
complete frame whose depth and stencil arrays are the updated state for the next call.

The implementation reuses the same native rules as the deferred session:

- all WebGL depth comparisons and depth-mask writes;
- all eight stencil operations, dynamic reference, shared read mask, winding, and
  separate front/back comparisons and write masks;
- split front-only/back-only pipelines in triangle order when write masks differ;
- straight-to-premultiplied replacement when WebGL blending is disabled on the default
  canvas;
- stencil readback only when the draw enables stencil, avoiding extra transfer for
  depth-only and blend-only draws.

The Canvas bridge passes its current depth and stencil storage into every non-deferred
draw and writes the returned buffers back to the default canvas or attached framebuffer
renderbuffer. When depth or stencil testing is active, per-draw native output is not
replayed through the stateless CPU contour suffix. That preserves the hardware state
transition but does not claim pixel identity with the CPU rasterizer for those contours.
Color-only per-draw draws retain the existing contour coordinator.

## Verification

`hardware_compositor_round_trips_depth_and_stencil_between_per_draw_calls` performs
three synchronous calls on the same compositor target. The first writes depth 0.5 and
stencil 1. The second supplies those returned buffers as seeds, draws farther with
`LESS`, and proves neither color nor depth changes. The third supplies the same seeds
with `EQUAL` against the stored stencil and proves the color draw passes. The release GPU
suite passes **21/21**.

The Canvas test
`webgl_native_stencil_persists_with_and_without_blending` passes with:

```powershell
$env:RW_GPU_FRAGMENTS='1'
$env:RW_GPU_DEFER_BLEND='0'
cargo test -p renderweave-web --test headless webgl_native_stencil_persists_with_and_without_blending
```

With `RW_GPU_TRACE=1`, every stateful draw reports
`native_blend=true ... stencil=true` followed by
`gpu render_gpu_composited_success=true`; no deferred admission is used. The FBO
stencil/depth-stencil test also passes with the same flags. The deterministic headless
suite remains **56/56**.

This is correctness and compatibility evidence. No new paired throughput or token claim
is made; the earlier timing tables retain their recorded workloads and boundaries.
Unblended framebuffer-object stencil draws still use the CPU compositor.
