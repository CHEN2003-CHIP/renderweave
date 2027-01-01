# DOM webfonts through `@font-face`

Blitz DOM text now loads local `@font-face` resources through the existing deterministic
asset provider. The provider already supplies local files and data URLs; enabling
`blitz-dom`'s `woff` feature adds bundled `wuff` decompression for WOFF1 and WOFF2.
TrueType/OpenType files pass directly to Parley, and CSS descriptors override the
registered family name, weight, style and width.

Supported URL forms are relative/local TTF/OTF, WOFF, WOFF2 and base64/percent data
URLs. HTTP/HTTPS remains rejected by the local provider and the 64 MiB resource limit
applies. Because the runtime is offline, font loads complete during explicit document
resolution; browser `font-display` timing, network fallback and CSS `local(...)` source
selection are not emulated.

This applies to Blitz DOM text shaped by Parley. Canvas 2D still resolves system fonts
through its `font` property and Fontdue-independent outline path; JavaScript
`new FontFace(...)` registration for Canvas is a separate open feature.

## Release evidence

`python scripts/webfont_probe.py --cli target/release/rweave.exe` converts the bundled
DejaVu Sans TTF into WOFF and WOFF2, then renders `Weave 123` as 30px DOM text through
four independently declared `@font-face` sources:

| Source | Bytes | Relative to TTF | Rust painted pixels |
|---|---:|---:|---:|
| TTF | 757,076 | 100% | 1,232 |
| WOFF | 377,476 | 50.14% smaller | 1,232 |
| WOFF2 | 258,260 | 65.89% smaller | 1,232 |
| data-URL WOFF2 | 258,260 | 65.89% smaller | 1,232 |

All four Rust renders have the exact same RGBA SHA-256
`47102e5ed4de89592c0df17d99b4294612bab01b92c299c826699a50a23ca43e` and the same
5,362-byte PNG receipt. This proves all formats reach the same Parley font/raster path.

Chrome rendered all four formats, but its Windows platform glyph mask is visibly heavier:
1,536 painted pixels versus Rust's 1,232. The fixed comparison is 24.093 dB PSNR and
2.918 mean absolute channel error. The low score is retained as a font-rasterization
boundary rather than treated as a webfont loading failure; byte identity across TTF,
WOFF, WOFF2 and data URL isolates loading from platform raster differences.

Raw receipts, hashes and channel metrics are in [webfont.json](webfont.json). This is
functional/conformance evidence and adds no performance or model-token claim.
