# Reusable Canvas Path2D objects

The Canvas bootstrap now exposes `Path2D` and accepts it in fill, stroke, clip and fill
hit-testing operations without altering the context's active path.

## Contract

- `new Path2D()` and `new Path2D(otherPath)` create independent command lists. JavaScript
  records compact numeric tags/arguments for move, line, quadratic, cubic, close, rect,
  ellipse, arc and roundRect. Rust decodes them into the existing PathCommand stream and
  uses the same cubic arc/roundRect helpers.
- Path2D.arcTo records the two control points and radius as tag 9; Rust invokes the same
  tangent-distance/center/sweep helper as active-context arcTo. Negative radii throw
  RangeError and non-finite coordinates throw TypeError.
- `fill(path[, rule])`, `stroke(path)`, `clip(path[, rule])` and
  `isPointInPath(path,x,y[,rule])` temporarily build a TinySkia path and leave the
  context's current path untouched. Paint, gradients, patterns, line state, transforms,
  clipping, fill rules and visible pixels use the ordinary Canvas pipeline.
- A string constructor parses SVG path data into the same command blocks. Absolute and
  relative M/L/H/V/C/S/Q/T/A/Z, repeated coordinate tuples and compact separators are
  supported. Elliptical arcs are converted from endpoint to center parameterization,
  split into at most 90-degree spans and emitted as cubic Béziers. Malformed, truncated,
  non-finite or unknown commands raise `SyntaxError`.
- `addPath(other, matrix)` records a nested command block headed by the affine matrix.
  Rust recursively decodes the source, applies the matrix to Move/Line/Quad/Cubic/Rect
  points and expands rectangles to transformed polygons, so rotated/scaled source paths
  remain ordinary cubic/line commands. `isPointInStroke(path,x,y)` rasterizes temporary
  coverage with real width/cap/join/dash/transform. Active-path functions continue
  unchanged.

## Verification

`canvas_path2d_reuses_paths_for_fill_stroke_clip_and_hit_testing` creates one rounded
Path2D and reuses it for cyan fill, red stroke and fill hit tests. A separate active
rectangle is orange-filled afterward, proving the reusable fill did not overwrite the
active path. Copy construction plus addPath creates two green rectangles. A third Path2D
clips a whole-canvas blue fill to one rectangle; rendered pixels are blue inside and
unchanged background immediately outside.

`canvas_path2d_transformed_add_path_and_stroke_hit_testing` applies
`DOMMatrix([2,0,0,2,20,10])` to a copied 10x10 rectangle: the rendered orange rectangle
moves to x=20..40/y=10..30, x=19 stays background, and original coordinates no longer
hit. A 4px green Path2D stroke hits its centerline at `(60,15)` and rejects `(60,25)`.

`canvas_path2d_parses_svg_commands_and_arcs` fills `M10 10 h30 v20 h-30 z` as an orange
rectangle and a relative elliptical-arc shape ending in `L70 40 L50 40 Z` as cyan. The
arc interior hits at `(60,25)` and an unrelated point misses; malformed `M 10 nope`
raises `SyntaxError`.

`canvas_path2d_arc_to_reuses_tangent_geometry` builds a rounded rectangle entirely from
four Path2D.arcTo calls, fills it purple, asserts the interior is filled and the extreme
corner remains transparent, then verifies negative radius rejection. The deterministic
suite now passes **48/48**.

This is reusable geometry/API coverage without a release-performance or token claim.
