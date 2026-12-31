# Canvas context reset and path hit testing

The Canvas2D context now implements `reset()`, `isContextLost()`,
`isPointInPath()` and `isPointInStroke()` for the active path.

## Contract

- `reset()` clears the backing bitmap, save stack and current path; restores default
  draw state, styles, composite mode, font, text alignment/baseline and image smoothing;
  and marks a new visual revision. Width, height and allocated Canvas gradients/patterns
  remain usable objects.
- `isContextLost()` reports false because this software context is never lost.
- `isPointInPath(x,y,fillRule)` rasterizes a temporary TinySkia Mask from the current path
  and active transform, then tests the requested Winding or EvenOdd rule. It does not
  mutate pixels, path state, clip or styling.
- `isPointInStroke(x,y)` rasterizes the active path into a temporary one-channel Pixmap
  with the real line width, cap, join, miter, dash and transform, then checks stroke
  coverage without changing the Canvas bitmap.
- Coordinates outside the Canvas or non-finite values return false. Unknown fill rules
  throw `TypeError`. Passing a Path2D object remains explicit `NotSupportedError` because
  reusable Path2D objects are not yet implemented.

## Verification

`canvas_reset_and_point_hit_testing_share_the_active_path_and_transform` validates:

- a rounded rectangle contains its center and excludes a point outside its rounded
  corner;
- after translation, the same hit test uses the transformed path location;
- a 4 px horizontal stroke contains its centerline and excludes y+8;
- two overlapping rectangles are inside under nonzero winding but the overlap is outside
  under evenodd, while a single-rule-only point remains inside;
- `reset()` restores identity transform, black fill and width 1;
- a red painted frame becomes black-background transparency after reset.

The complete deterministic WebRuntime headless suite passes **42/42**. This is browser
interaction/API coverage rather than a performance or token claim.
