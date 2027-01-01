# Document-scoped Canvas `@font-face` fonts

Canvas 2D now resolves fonts from its own WebDocument-scoped registry before consulting
system fonts. Each WebDocument owns a separate `CanvasFontRegistry`; Canvas and
OffscreenCanvas surfaces created by that document share it, while documents in parallel
workers do not share mutable font state.

At document initialization the registry scans inline `<style>` and local linked
stylesheets, follows CSS `@import`, and parses `@font-face` descriptors. Supported source
forms are local/data TTF, OTF, WOFF and WOFF2. WOFF data is decompressed with the bundled
`wuff`, validated by `ttf-parser`, and stored with family, weight and italic descriptors.
Remote font URLs remain rejected by the local asset provider.

`ctx.font` family lists check registered faces in declaration order, choose the closest
weight/style face, then fall back to the existing `fontdb` system-font resolver. Rustybuzz
shaping and TinySkia outline/bitmap painting remain unchanged, so registered faces inherit
Arabic shaping, text spacing, shadows, gradients, transforms and export behavior.

This covers static document CSS. JavaScript `new FontFace(...)`, `document.fonts.add`,
runtime-inserted `@font-face` rules, unicode-range selection, variable font axes and
browser font-display timing remain open.

## Release evidence

`python scripts/canvas_webfont_probe.py --cli target/release/rweave.exe` declares the
bundled DejaVu Sans through TTF, WOFF, WOFF2 and data-URL WOFF2 `@font-face` sources,
then draws `Weave 123` with `ctx.font='30px CanvasBrand'` on a 240x60 canvas.

All four formats produced identical Rust RGBA SHA-256
`6aeeadc4b762572f06fb611bcb014b7bc636cb9bba00168ca212dbed1d92318b`, 1,332 painted
pixels and a 6,748-byte PNG receipt. Removing the `@font-face` declaration while keeping
the same `CanvasBrand` font string changed the Rust hash to
`970b8e6fe72ccfc96234439b647254436e144e23ddf9d987249d7168caaac740`, proving the
registered font took precedence over fallback.

Chrome rendered the same Canvas page with 1,471 painted pixels. Rust versus Chrome is
21.977 dB PSNR, mean absolute channel difference 4.479398 and maximum difference 233.
The low score is retained as the same Windows platform glyph-mask difference seen in DOM
webfont and Canvas system-font tests; format identity and fallback separation establish
that font loading and selection succeeded.

Raw receipts, hashes and channel metrics are in
[canvas-webfonts.json](canvas-webfonts.json). This is functional/conformance evidence and
adds no performance or model-token claim.
