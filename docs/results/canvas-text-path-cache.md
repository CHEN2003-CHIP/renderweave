# Canvas text outline reuse

The [Canvas paint audit](canvas2d-paint-audit.md) measured about130ms of directional
receipt cost when a fixed Canvas fillText call was disabled. Inspecting the renderer
showed that the fixed 640×360 workload re-ran font resolution, Rustybuzz shaping, glyph
placement and TTF outline construction for the same text, font, position and spacing on
all 72 frames. Only the final tiny-skia fill and stem-darkening stroke changed pixels.

## Change

Each CanvasInner now owns a bounded text Path cache of at most 256 entries. Its key
contains the Canvas font string, text, final origin and spacing bit patterns. On a miss,
the existing glyph outline is built with the exact same positioning code and stored. On
a hit, the immutable tiny-skia Path is cloned, which shares its internal path storage.
The existing fill, darkening stroke, paint selection, transform and clip operations then
run unchanged.

Cache entries are scoped to one Canvas and do not cross documents. Reaching 256 entries
clears the cache before inserting the new path, bounding key growth; glyph paths for
text that is not repeated impose cache lookup overhead without a hit. The cache is not
part of canvas pixels, so snapshot/revision semantics do not change.

## Controlled paired result

Separate release binaries were compared in ten AB/BA pairs using the fixed 640×360,
24 fps, 72-frame complete WebAudio composition and one worker.

| Metric | Before cache | Text Path cache | Paired candidate − baseline |
|---|---:|---:|---:|
| Receipt median | 2,793 ms | **2,784.5 ms** | **−15 ms median** |
| Receipt range | 2,753–2,936 ms | 2,760–2,804 ms | −156…+26 ms |
| Wall median | 2,901.5 ms | **2,896 ms** | **−18 ms median** |
| Wall range | 2,862–3,196 ms | 2,870–3,059 ms | −137…+32 ms |

The candidate reduced receipt in 7/10 pairs and wall time in 7/10. Standalone receipt
median improved by 8.5ms; the paired median is larger because one baseline warm-up was
unusually slow. The positive-tail results (+26ms receipt and +32ms wall) are retained.
All 20 outputs had identical SHA-256
`5dd9f72b300482f47fde0d606106335d16b1da8d78bca7a492716b51f23296c2`,
which confirms that cached and rebuilt outline paths rasterize identically in this fixture.

The system-font fillText alignment/transform headless test passes with the cache. This is
a small, repeat-text-specific latency improvement, not a universal Canvas speedup. The
remaining waveform stroke changes every frame and cannot use the same path reuse.

Raw executable hashes and all paired measurements are in
[canvas-text-path-cache.json](canvas-text-path-cache.json). No language model was invoked;
no token percentage is added. The management estimate remains about90%.
