# Canvas2D concentric radial gradients and tangent arcs

Two previously explicit Canvas2D failures now have deterministic implementations:
concentric radial gradients with a non-zero inner radius and `arcTo` tangent arcs.

## Radial-gradient contract

- A zero inner radius retains the existing focal radial shader. When `r0 > 0`, equal
  start/end centers and `r1 > r0`, TinySkia's radial parameter is remapped from
  `s = distance / r1` to the Canvas parameter
  `t = (distance - r0) / (r1 - r0)`. Every color stop maps from `t` to
  `s = r0/r1 + t*(1-r0/r1)`.
- TinySkia's automatic endpoint padding gives the first color inside `r0` and the last
  color outside `r1`; alpha and the current global alpha are applied to every stop before
  the remap.
- Concentric `r0 >= r1` is a valid empty gradient and paints transparent. Off-center
  gradients with `r0 > 0` still need general two-circle conic math and continue to raise
  `NotSupportedError` instead of producing a wrong approximation.
- The headless gradient test now creates a concentric annulus, fills it white to black and
  checks white inside `r0`, an approximately one-third gray at distance 10 between
  `r0=5` and `r1=20`, and black outside `r1`.

## `arcTo` contract

- JavaScript requires five finite numbers, throws `IndexSizeError` for a negative radius
  and forwards the call to Rust. The DOM bridge exposes one additional typed float binding.
- Rust derives the incoming and outgoing unit vectors from the current point, the corner
  control point and the second control point. It computes the interior angle, tangent
  distance, tangent point, angle-bisector center and oriented sweep. The result is a line
  to the first tangent followed by one to four cubic Bézier segments for the circular arc.
- A radius of zero, coincident control points or nearly collinear controls emit a line to
  the corner. An empty path starts at the corner. Current-point tracking covers move,
  line, quadratic, cubic, rectangle and close commands.
- The headless `canvas_2d_arc_to_builds_tangent_rounded_rectangles` test constructs a
  60x60 rounded rectangle with radius 20 using four `arcTo` calls. Rendered-frame pixels
  verify the solid interior, an inside corner region, and two transparent outside corners;
  the same script first verifies the negative-radius exception.

## Verification

The complete deterministic WebRuntime headless suite passes **34/34**. The shared
functional fixture `fixtures/web/canvas-ring-rounded.js` draws an animated three-stop
annulus plus an orange rounded rectangle through the DOM bridge. A debug-profile run at
96x96, two frames and 10 fps emitted two distinct frames with final FNV-1a hash
`2ab950a62db517f2`; its output contained 415 distinct colors, including the exact orange
rounded-rectangle fill and the inner/outer gradient colors. Raw functional output is in
[canvas-ring-rounded.json](canvas-ring-rounded.json). Debug timings are not used as
release-performance evidence, and this compatibility slice makes no token claim.
