# DOMMatrix interoperability with Canvas transforms

The bootstrap runtime now exposes `DOMMatrix` and `DOMMatrixReadOnly`, and Canvas
methods accept their six-value 2D affine representation instead of requiring separate
numeric arguments.

## Contract

- Constructors accept no initializer, a 6-element or 16-element array/typed array, or an
  object exposing `a..f` / `m11,m12,m21,m22,m41,m42`. `is2D` is true and `isIdentity`
  reflects the six affine entries. Both short (`a..f`) and long (`m11..m44`) accessors are
  present for 2D use.
- `DOMMatrixReadOnly` provides immutable `translate`, `scale`, `rotate`, `multiply`,
  `inverse`, `transformPoint`, float array serializers and JSON serialization. Constructors
  and static `fromMatrix`/`fromFloat32Array`/`fromFloat64Array` accept the same forms.
- `DOMPoint` and `DOMPointReadOnly` provide x/y/z/w defaults, `fromPoint`, `matrixTransform`,
  `toJSON` and mutable/immutable construction for 2D points. `DOMMatrix.transformPoint`
  and `DOMPoint.matrixTransform` return standard DOMPoint instances.
- Mutable `DOMMatrix` implements `translateSelf`, `scaleSelf`, `rotateSelf`,
  `multiplySelf` and `invertSelf`. Scale origins are honored. Singular inverse matrices
  become NaN entries rather than silently returning identity.
- `DOMMatrix.setMatrixValue()` parses comma/whitespace-separated `matrix(a,b,c,d,e,f)` and
  affine `matrix3d(...)` strings, returns `this`, and validates exact field counts and
  finite values. Non-affine 3D/projective matrix3d values raise `NotSupportedError`;
  malformed strings raise `SyntaxError`.
- Composition follows DOMMatrix semantics: `translate(10,20).scale(2,3)` maps point
  `(1,1)` to `(12,23)`. Basic 2D Z-axis rotation is supported; nonzero X/Y 3D rotation is
  explicit `NotSupportedError` because the current Canvas surface is strictly 2D.
- `CanvasRenderingContext2D.setTransform(matrix)` and `.transform(matrix)` accept either
  a matrix object or six numeric arguments. `getTransform()` and `currentTransform` read
  the Rust TinySkia transform back into a new DOMMatrix; setting `currentTransform`
  replaces it. `CanvasPattern.setTransform(patternMatrix)` already reads the same six
  properties and now composes naturally with `new DOMMatrix()`.

## Verification

`dommatrix_interoperates_with_canvas_transforms_and_patterns` validates identity,
translate/scale composition, inverse point restoration, 90-degree rotation, immutable
versus Self mutation, multiplication and singular behavior. It then applies a composite
matrix to a Canvas, checks `getTransform()` values, fills a transformed rectangle and
asserts rendered-frame pixels at `(12,22)` red and `(9,22)` background. It also attaches
the matrix to a CanvasPattern and resets via `currentTransform = new DOMMatrix()`. Point
checks require DOMPoint instances, `DOMPointReadOnly.fromPoint`, z/w defaults and
`DOMPoint.matrixTransform` results. The complete deterministic WebRuntime headless suite
currently passes **48/48**.

This stage is browser API interoperability and visual transform coverage; it adds no
release-performance or token claim. Full perspective/3D matrix methods and projective
`transformPoint` remain outside the current 2D surface.
