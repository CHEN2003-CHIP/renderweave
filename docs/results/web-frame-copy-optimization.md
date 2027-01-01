# Single-worker WebFrame ownership optimization

The [encoder overlap stage](encode-pipeline-optimization.md) removed blocking pipe
writes from the frame-rendering thread. The next audited path was the in-memory RGBA
frame handoff inside the single worker.

## Change

`WebDocument::render_at_time` already returns a `WebFrame` that owns its RGBA `Vec<u8>`.
The video worker previously borrowed that frame, called `pixels().to_vec()`, and copied
all pixels again before sending the owned buffer to the encoder. For 640×360 this copied
921,600 bytes per frame, or about 66.4 MB across a 72-frame composition.

`WebFrame::into_pixels(self)` now consumes the frame and transfers the existing buffer.
The video renderer passes that method directly to the encoder channel. Dimensions,
straight-alpha format, row order, frames and all pixels remain unchanged; no frame is
cloned or reconstructed.

## Controlled paired result

Baseline and candidate were separate release executables using the same previous
pipelined encoder. Ten AB/BA pairs ran the fixed 640×360, 24 fps, 72-frame complete
WebAudio fixture on one worker.

| Metric | Before ownership transfer | After | Paired candidate − baseline |
|---|---:|---:|---:|
| Receipt median | 2,867.5 ms | **2,832.5 ms** | **−28.5 ms median** |
| Receipt range | 2,834–3,132 ms | 2,798–2,868 ms | −323…+21 ms |
| Wall median | 2,971 ms | **2,948 ms** | **−26.5 ms median** |
| Wall range | 2,946–3,420 ms | 2,900–3,106 ms | −314…+17 ms |

The candidate reduced receipt in **9/10** pairs and wall time in **8/10**. Median receipt
improvement is about **1.0%** for this fixture. The first baseline process had an unusually
slow warm-up and supplies the −323 ms extreme; the median and win count do not depend on
that single outlier. All 20 outputs had the identical SHA-256
`5dd9f72b300482f47fde0d606106335d16b1da8d78bca7a492716b51f23296c2`.

## Rejected direct time-hook experiment

A second candidate removed the per-frame `format!` plus QuickJS compilation of
`if (typeof __rw_set_time...) call(...)` by caching and directly invoking the function.
After an initial ten-pair trial, twenty more fresh AB/BA pairs were run. The candidate's
standalone receipt median was 2,779.5 ms versus 2,777 ms for baseline, despite a −5 ms
paired-difference median and 12/20 favorable pairs. A +108 ms outlier widened the tail.
That candidate was reverted; no ScriptRuntime or DOM hook API remains in production from
the experiment.

The accepted optimization applies to the normal video path and needs no page-specific
flag. Remaining single-worker cost is dominated by actual JavaScript Canvas drawing,
Blitz style/layout/paint and FFmpeg encoding; eliminating one ownership copy cannot
remove that work.

Raw executable hashes, every paired sample, output hashes and the rejected hook summary
are in [web-frame-copy-optimization.json](web-frame-copy-optimization.json). No language
model ran and no token percentage is added. The management completion estimate remains
about 90%: this is a verified incremental latency optimization, not a new browser feature.
