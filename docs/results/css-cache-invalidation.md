# CSS and webfont cache invalidation

Frame checkpoint and completed-MP4 cache keys now include the resources consumed by
Blitz's local CSS pipeline. Dependency discovery covers:

- inline `<style>` blocks, `style` attributes and URL-like CSS text in the page source;
- local `<link rel="stylesheet" href>` files;
- recursive `@import` stylesheets using quoted or `url(...)` syntax;
- `url(...)` references for background images, masks, `@font-face` TTF/OTF/WOFF/WOFF2
  files and other local CSS assets;
- query/fragment stripping and `%20` path decoding;
- cycle protection through the canonical visited-path set.

Remote/data/blob URLs are not read as filesystem dependencies. Existing dependencies
for modules, images, videos, posters, source children and literal script media remain
unchanged. If a CSS dependency cannot be read, its missing marker changes the digest.

## Release evidence

`python scripts/css_cache_invalidation_probe.py --cli target/release/rweave.exe` renders
one 32x32, two-frame page whose CSS tiles an 8x8 local PNG, using one explicit cache
directory. It then replaces only that PNG and rerenders the unchanged HTML:

| Run | Artifact hit | Frame hits / misses | Output bytes | Center RGB |
|---|---:|---:|---:|---|
| Cold red PNG | false | 0 / 2 | 1,591 | 237,67,65 |
| Warm unchanged | **true** | 0 / 0 | 1,591 | 237,67,65 |
| Changed blue PNG only | **false** | 0 / 2 | 1,582 | 35,97,234 |

The warm artifact hit proves unchanged CSS resources retain completed-video reuse.
Changing one background PNG invalidates both completed and frame caches and produces the
new blue video without editing the HTML. Unit coverage also mutates linked CSS, nested
`@import`, webfont bytes, background bytes and inline-style image bytes independently.

Raw receipts and decoded pixels are in
[css-cache-invalidation.json](css-cache-invalidation.json). This is correctness evidence
and adds no performance or token claim.
