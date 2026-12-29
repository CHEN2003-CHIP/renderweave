# Native HTML subset

The native importer is deliberately explicit. It parses a complete HTML5 document with
`html5ever` through `scraper`, then accepts only absolute boxes with inline declarations.
Anything outside this boundary is a typed error and should be routed to the compatibility
backend rather than approximated.

## Accepted document structure

- `html`, `head`, `body`, `title`, `meta` and `link` provide document structure.
- Paintable elements require a unique `data-rw-id` attribute and an inline `style`.
- `<style>` blocks may contain `@keyframes`; scripts, visible text and body elements
  without `data-rw-id` are rejected. Comments and whitespace are ignored.
- Paint order follows document order.

## Accepted inline declarations

| Property | Accepted value |
|---|---|
| `display` | `none` skips the node |
| `position` | `absolute` |
| `left`, `top`, `width`, `height` | pixel values such as `12.5px`; unitless zero is accepted |
| `background`, `background-color` | named `black`, `white`, `red`, `green`, `blue`, `transparent`; 3/4/6/8-digit hex; comma-form `rgb()`/`rgba()`; optional for text-only nodes |
| `opacity` | finite number from 0 through 1 |
| `animation` | comma-separated `name duration timing delay both`; one translate animation and one opacity animation per node |
| `font-size` | explicit px size from 1 through 4096 when the node owns text |
| `color` | explicit solid text colour using the supported colour forms |
| `text-align` | `left`, `center` or `right`; defaults to `left` |
| `line-height` | unitless multiple from 0.25 through 16; defaults to 1.2 |

## CSS keyframe subset

`@keyframes name { from { ... } to { ... } }` supports `transform: translateX()`, `translateY()`,
two-axis `translate(x, y)` and
`opacity`. Both endpoints must be present for each animated property. Durations use `s`
or `ms`; delays must keep the complete animation inside the program duration. Timing
supports `linear`, `ease`, `ease-in`, `ease-out`, `ease-in-out` and explicit
`cubic-bezier(x1,y1,x2,y2)` with CSS x-domain validation. The only fill behaviour is `both`,
matching the native tracks' hold-before and hold-after semantics. CSS comments are
accepted. Other keyframe positions, transforms, properties, iteration
counts and directions fail with a typed error.

`width` and `height` must be non-negative. Negative `left` and `top` allow clipped entry
animations. `background` is always a solid colour; gradients and images are rejected.
`!important`, CSS variables, percentages, cascade selectors and keyframe rules inside
external stylesheets are not yet part of the native path.

## Text subset

Visible text is accepted only inside an element carrying `data-rw-id`. It is trimmed,
wrapped to the node width at word boundaries (long words split by character), and aligned
within the node using the embedded
DejaVu Sans 2.37 font. Text nodes require explicit `font-size` and `color`; a fill is
optional and defaults to transparent. Missing glyphs use fontdue's fallback glyph.
Mixed inline styles, kerning, font selection, bidirectional shaping and rich text are
later work. Whitespace is normalized to one space between words and explicit newlines
start new paragraphs. Rasterized glyph coverage is cached in-process by character and font
size, bounded to 4,096 entries.

The command below compiles HTML to a native Scene, which can then be inspected, planned,
rendered or cached by the existing commands:

```sh
cargo run --release -p renderweave-cli -- import-html \
  --input fixtures/html/poster.html --output poster.scene.json \
  --width 1920 --height 1080 --fps 30 --duration-us 5000000 --background '#080c18'
cargo run --release -p renderweave-cli -- render-cached \
  --scene poster.scene.json --cache-dir .renderweave-cache
```

`--background` accepts the same named, hex and rgb/rgba solid colour forms as node
declarations. It controls the Scene canvas rather than the HTML `body` declaration,
because the native subset does not implement the CSS cascade. MCP `render_html` accepts
the same option as `background`.
