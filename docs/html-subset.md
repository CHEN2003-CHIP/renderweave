# Native HTML subset

The native importer is deliberately explicit. It parses a complete HTML5 document with
`html5ever` through `scraper`, then accepts only absolute boxes with inline declarations.
Anything outside this boundary is a typed error and should be routed to the compatibility
backend rather than approximated.

## Accepted document structure

- `html`, `head`, `body`, `title`, `meta` and `link` provide document structure.
- Paintable elements require a unique `data-rw-id` attribute and an inline `style`.
- Empty stylesheets, scripts, visible text and body elements without `data-rw-id` are
  rejected. Comments and whitespace are ignored.
- Paint order follows document order.

## Accepted inline declarations

| Property | Accepted value |
|---|---|
| `display` | `none` skips the node |
| `position` | `absolute` |
| `left`, `top`, `width`, `height` | pixel values such as `12.5px`; unitless zero is accepted |
| `background`, `background-color` | named `black`, `white`, `red`, `green`, `blue`, `transparent`; 3/4/6/8-digit hex; comma-form `rgb()`/`rgba()` |
| `opacity` | finite number from 0 through 1 |

`width` and `height` must be non-negative. Negative `left` and `top` allow clipped entry
animations. `background` is always a solid colour; gradients and images are rejected.
`!important`, CSS variables, percentages and cascade selectors are not yet part of the
native path.

The command below compiles HTML to a native Scene, which can then be inspected, planned,
rendered or cached by the existing commands:

```sh
cargo run --release -p renderweave-cli -- import-html \
  --input fixtures/html/poster.html --output poster.scene.json \
  --width 1920 --height 1080 --fps 30 --duration-us 5000000
cargo run --release -p renderweave-cli -- render-cached \
  --scene poster.scene.json --cache-dir .renderweave-cache
```
