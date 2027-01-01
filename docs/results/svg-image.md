# SVG image rasterization

Local and data-URL `<img>` sources can now contain static SVG. `decode_image_source`
detects SVG markup and renders it through pure-Rust `resvg/usvg 0.50.0`, aligned with the
same usvg generation required by Blitz's SVG paint feature. Blitz's SVG feature brings
`tiny-skia 0.12.0`; Canvas continues to use its existing `tiny-skia 0.11.4`, so the two
SVG users share one parser instead of maintaining separate usvg 0.45 and 0.50 stacks. The decoded premultiplied pixmap is converted back to straight RGBA at the
existing image boundary, where the normal registry premultiplies and caches it for the
Blitz image Widget.

The SVG path supports intrinsic width/height, `viewBox`, gradients, opacity, rounded
rectangles, paths and strokes, group transforms, embedded raster images, CSS in the SVG,
and text using a lazily initialized `fontdb` system-font database. A relative SVG resource
uses the HTML document directory as `usvg::Options::resources_dir`. Data URLs use the
same decoder and produce byte-identical pixels to the equivalent local file.

This is static SVG rasterization. Scripts, events and SMIL animation are not executed;
they render as their static initial tree or are ignored according to `usvg`. SVGZ/gzip
decoding is not enabled. CSS-animated SVG elements, external network resources and
animations driven by page JavaScript remain separate features.

## Chrome comparison

`python scripts/svg_image_probe.py --cli target/release/rweave.exe` renders two 96x96
SVGs on a `#0f172a` page through Rust and installed Chrome headless:

| SVG | PSNR | Mean abs channel difference | Max | Channels >16 |
|---|---:|---:|---:|---:|
| Gradient, rounded rect, translucent circle, stroked curve, rotated group | **42.105 dB** | 0.4795 | 48 | 103 |
| Same shapes plus 18px bold Arial `RW` text | **33.361 dB** | 0.9642 | 153 | 401 |

The shape-only score isolates vector rasterization. Adding platform text lowers the score
because Chrome's Windows font antialiasing differs from `resvg`'s grayscale glyph mask,
consistent with the Canvas text boundary measured earlier. Both images still have
visually matching geometry, gradients, transparency and transforms.

The release receipts are 9,407 bytes for shapes and 9,847 bytes for vector+text. A third
page embeds the vector+text SVG as an `image/svg+xml;base64` data URL; its pixels equal
the local-file render exactly. Raw values are in [svg-image.json](svg-image.json). This is
visual conformance evidence and adds no performance or model-token claim.
