# WebGL framebuffer stencil attachments

This stage adds stencil storage and rendering to WebGL framebuffer objects. The previous
native stencil work covered the default canvas; framebuffer depth renderbuffers existed,
but stencil-only and depth-stencil attachments were rejected.

## State and storage

- A framebuffer now owns independent depth and stencil attachment references. Combined
  attachments may point both fields at the same renderbuffer.
- Renderbuffer storage accepts `DEPTH_COMPONENT16`, `STENCIL_INDEX8`, `DEPTH_STENCIL`
  and `DEPTH24_STENCIL8` names. Depth-only storage allocates float depth, stencil-only
  storage allocates eight-bit stencil values, and combined storage allocates both.
- `DEPTH_ATTACHMENT`, `STENCIL_ATTACHMENT` and `DEPTH_STENCIL_ATTACHMENT` validate
  format compatibility. Completeness checks include dimension and backing-store checks
  for stencil attachments, and deleting a renderbuffer detaches either reference.
- Framebuffer stencil clears honor scissor, `clearStencil` and the front write mask.

The CPU fragment fallback maps WebGL state through the same typed stencil comparison and
operation rules as the default canvas. It handles depth and stencil backed by one combined
renderbuffer or by two separate renderbuffers, applies the stencil-fail and depth-fail
operations, and updates only the selected face's write-masked bits.

## Native GPU path

With `RW_GPU_FRAGMENTS=1` and `RW_GPU_DEFER_BLEND=1`, a blended framebuffer draw
seeds top-down stencil into the resident `Depth32FloatStencil8` target. A stencil-only
renderbuffer contributes default depth; a combined renderbuffer contributes both seeds.
The final hardware stencil is row-flipped back into the attached renderbuffer and the CPU
contour coordinator replays the same face, reference, comparison and update operation
before exposing the frame.

The adapter still requests the depth-stencil feature only when available. Without it, the
framebuffer state and CPU fallback remain usable while native GPU stencil stays disabled.
Blended framebuffer GPU stencil draws run through either the deferred resident session or
the synchronous per-draw compositor. Unblended framebuffer stencil draws use the CPU
compositor.

## Verification

`webgl_framebuffer_stencil_and_depth_stencil_attachments_gate_draws` creates an 8x8
RGBA texture target, attaches a `STENCIL_INDEX8` renderbuffer, and verifies:

1. `REPLACE` writes stencil and draws color;
2. a zero write mask allows color while preserving the stored value;
3. a stencil clear uses the active write mask;
4. `EQUAL` against the persisted value gates the next color draw;
5. replacing the attachment with a combined `DEPTH_STENCIL` renderbuffer remains
   complete and retains stencil behind a depth-enabled draw.

The test passes through the deterministic CPU compositor and through the native GPU
deferred path. With `RW_GPU_TRACE=1`, its 8x8 framebuffer draws report
`native_blend=true ... stencil=true blend=true` followed by
`gpu deferred contour replay`. The deterministic headless suite now passes **58/58**.

This stage makes no new throughput or token claim. It adds a correctness and
compatibility boundary; the earlier paired GPU measurements retain their recorded fixture
and admission scope.
