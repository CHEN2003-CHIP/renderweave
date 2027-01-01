# Static srcset and picture selection

Markup `<img>` elements now resolve responsive candidates before preload. The runtime
reports device pixel ratio 1, so density descriptors choose the candidate closest to
`1x`. Width descriptors use the first `sizes` length when it is a px/vw value, otherwise
the viewport width, and choose the smallest candidate at least as wide as that target
(or the largest available). `<picture>` checks preceding `<source>` children, supporting
simple `min-width`/`max-width` media conditions and declared image MIME types before
falling back to the `<img>` candidates.

`HTMLImageElement.currentSrc` is populated from the actual selected source rather than
from the raw `src` attribute. `srcset` is exposed as an attribute property. Initial
selection is static; changing `srcset` after parsing does not requery candidates, and
complex CSS media queries, print/DPR>1 contexts and full HTML sizes-list grammar remain
outside this slice.

All selected and fallback candidate files are included in checkpoint dependency hashes,
so changing a non-default density/picture asset also invalidates cached frames.

## Chrome comparison

`python scripts/responsive_images_probe.py --cli target/release/rweave.exe` renders five
32x32 solid-color candidates on a 208x48, DPR=1 page:

| Element | Rule | Selected source / color |
|---|---|---|
| `#d` | `srcset="red.png 1x, green.png 2x"` | red, 239,68,68 |
| `#w` | `sizes=50px; 32w/64w` | purple 64w, 168,85,247 |
| `#p` | picture `min-width:100px` | cyan, 56,189,248 |
| `#f` | picture `max-width:80px` does not match at 208px | blue fallback, 37,99,235 |
| `#t` | first type `image/x-unknown`, second `image/png` | green, 34,197,94 |

Inline script asserts the exact `currentSrc` suffix for every selection; missing or
incorrect selection fails the render. Across 29,952 RGB channels, Rust and Chrome center
colors and complete screenshots were byte-identical: mean and maximum channel difference
0, PSNR infinite. Release output is a 501-byte PNG, pixel hash `2314db011c175b25`.

Raw values are in [responsive-images.json](responsive-images.json). This is functional
visual evidence and adds no performance or model-token claim.
