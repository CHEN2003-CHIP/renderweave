# Canvas 2D per-frame paint audit

The [WebFrame ownership stage](web-frame-copy-optimization.md) removed redundant RGBA
copying. This audit used the same 640×360, 24 fps, 72-frame composition with audio
initialization removed to attribute the remaining per-frame Canvas and paint cost. The
page redraws a 287-point waveform stroke, grid strokes, bars, rectangles and two text
items for every timestamp.

## Directional source ablation

Each source variant ran once in a fresh single-worker process. These numbers guide
attribution and are not a replacement for repeated paired benchmarks.

| Variant | Receipt | Change from full |
|---|---:|---:|
| Full visual page | 2,406 ms | — |
| Ignore `stroke()` | 2,269 ms | −137 ms |
| Ignore `moveTo/lineTo` | 2,232 ms | −174 ms |
| Ignore stroke and path vertices | 2,229 ms | −177 ms |
| Ignore `fillText()` | 2,276 ms | −130 ms |
| Ignore all Canvas draw operations | 2,051 ms | **−355 ms** |

`fillRect` had a slower single-run outlier at 2,538 ms, showing why one-shot ablation is
only directional. The stable conclusion is that real Canvas path construction/stroking
and text rendering account for most of the roughly 355 ms removable Canvas work.

## Rejected host-call batching hypothesis

The page issues about 287 `moveTo/lineTo` calls per frame. A candidate queued those two
commands in a JavaScript numeric array, flushed them once before any drawing or path
query, and appended them to the Rust current path in one native call. It preserved all
existing Canvas semantics and produced byte-identical outputs, but ten AB/BA pairs
between separately built release binaries rejected it:

| Metric | Direct path calls | Queued line path | Paired candidate − baseline |
|---|---:|---:|---:|
| Receipt median | 2,774.5 ms | 2,805.5 ms | **+27.5 ms slower** |
| Wall median | 2,882.5 ms | 2,908.5 ms | **+33 ms slower** |

The candidate was slower in 7/10 receipt pairs, with paired differences from −191 to
+92 ms. The first baseline warm-up was unusually slow and supplies the negative extreme;
the median regression remains. JavaScript array growth and QuickJS-to-`Vec<f32>`
conversion cost more than the avoided native calls. All 20 outputs had the same SHA-256
`5dd9f72b300482f47fde0d606106335d16b1da8d78bca7a492716b51f23296c2`.

All Canvas batching changes were reverted. The ablation saving came primarily from not
building and rasterizing the waveform, not from crossing the QuickJS/Rust boundary.
Future work should target actual vector construction/stroke rasterization or reuse
unchanged Canvas pixels across frames; merely collecting the same commands is not useful.

The branch changes no production renderer code and leaves the management estimate at
about 90%. No language model ran and no token percentage is added. Directional receipts
are in [canvas2d-paint-audit.json](canvas2d-paint-audit.json); full rejected paired data
is in [canvas-line-batch-rejected.json](canvas-line-batch-rejected.json).
