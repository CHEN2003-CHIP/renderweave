# Single-worker encoder pipeline overlap

The prior [single-worker audit](webaudio-render-optimization.md) showed that only about
15% of the 72-frame complete WebAudio receipt belonged to audio DSP. Preset comparisons
on the same page without audio measured about 2.44–2.66 seconds for `ultrafast` through
`medium`, so lowering the requested preset was not a principled speed fix. Frame
sampling and encoder-pipe backpressure were the actionable single-worker costs.

## Change

`encode_rgba_frames` previously sampled one RGBA frame in the caller thread and then
performed a blocking `write_all` to FFmpeg's stdin before rendering the next frame. The
new implementation keeps frame sampling, order and FFmpeg lifetime in the existing API,
but decouples pipe writes with an independently owned writer thread and a bounded channel
of two frames.

- At most two 640×360 RGBA frames, about 1.8 MB, can wait behind the frame currently
  being written. Larger caller frames require proportionally more bounded memory.
- The caller still invokes the frame callback in strict increasing index order.
- The single document and single-worker contract remains intact; no extra page worker,
  encoder preset change, CRF change, resolution change or warm artifact cache is used.
- A source error closes the channel, joins the writer thread, drains/closes FFmpeg stdin,
  waits for FFmpeg and removes the temporary output. An injected third-frame failure test
  verifies typed propagation and no leaked destination.
- FFmpeg still receives the identical RGBA byte sequence and uses the same `medium`,
  CRF 18 H.264, AAC and container arguments.

## Controlled paired result

Because the first standalone run suggested only a small gain, baseline and candidate were
compiled as two distinct release executables and compared in the same time window. Ten
AB/BA pairs used fresh output directories and the fixed 640×360, 24 fps, 72-frame WebAudio
fixture. Only one worker was requested.

| Metric | Baseline binary | Pipelined binary | Paired candidate − baseline |
|---|---:|---:|---:|
| Receipt median | 2,888 ms | 2,864.5 ms | **−31.5 ms median** |
| Receipt range | 2,864–2,935 ms | 2,818–2,945 ms | −55…+42 ms |
| Process wall median | 3,002 ms | 2,979.5 ms | **−30 ms median** |
| Wall range | 2,981–3,203 ms | 2,933–3,221 ms | −62…+47 ms |

The pipelined binary improved the receipt in **8 of 10 pairs** and process wall in 8 of
10 pairs. Median receipt improvement is about **1.09%** (`31.5 / 2888`); wall improvement
is about 1.0%. The two slower pairs and positive tail are disclosed: this is a bounded
overlap improvement, not a claim of a large general speedup.

All 20 outputs were byte-identical across baseline and candidate, SHA-256
`5dd9f72b300482f47fde0d606106335d16b1da8d78bca7a492716b51f23296c2`.
Decoded video, stereo AAC and audio aggregate metrics therefore remain identical for the
fixed fixture. The prior two-worker controlled result remains the larger benefit:
about 1.965× wall-clock reduction with a complete deliverable.

Encoder integration tests now cover normal H.264, AAC muxing, missing FFmpeg and injected
frame-source failure during pipelined writing. The raw executable hashes, every paired
wall/receipt measurement and output hash are in
[encode-pipeline-optimization.json](encode-pipeline-optimization.json). Reproduce the
paired comparison after providing baseline/candidate binaries:

```sh
node scripts/encode_pipeline_ab.mjs --pairs 10 \
  --baseline target/bench/ab-binaries/rweave-baseline.exe \
  --candidate target/bench/ab-binaries/rweave-pipelined.exe
```

No language model was invoked and no token percentage is added. The measured benefit is
single-worker wall latency for this fixed complete composition.
