# WebAudio preflight and frame-production overlap

The complete [WebAudio pipeline benchmark](webaudio-pipeline-benchmark.md) previously
prepared and rendered the offline audio graph before starting any video page worker.
Those two independent CPU workloads therefore ran serially even though FFmpeg could not
start until the ordered video frames and mixed audio were both ready.

## Change

For an uncached render whose document may configure audio, page workers now start while
the existing `PreparedAudio` path evaluates the Web Audio graph, renders its samples and
prepares the temporary audio track. Workers publish frames through the existing bounded
channel. The encoder starts only after audio preparation succeeds, then consumes frames
in global order through the existing `BTreeMap` reorder buffer.

The channel retains at most 32 MiB of additional frame read-ahead, clipped to 1–64
frames, with the previous two-frame-per-worker allowance as its lower bound. This lets
the audio preflight fill the pipeline without making memory grow with render length.
Producer errors travel through the existing error event; dropping the receiver unblocks
workers if either audio preparation or encoding fails. Audio samples, frame order,
pixels, CRF, preset, GOP settings and final muxing are unchanged.

Cached and checkpointed renders keep the previous order so a complete artifact hit does
not start unnecessary page and audio work. The time-hook probe that discovers runtime
audio state also remains serial because its result determines the audio graph.

## Controlled paired result

Two independently linked release executables were compared in fresh processes on the
fixed 640×360, 24 fps, 72-frame WebAudio fixture. Baseline is commit `c19d90c` with the
bounded Canvas text-outline cache; the candidate adds only this overlap change. Each row
used ten alternating AB/BA pairs with the same fixture, codec settings, dimensions,
frame count and worker count in both arms, and neither arm used a cache directory.

- Baseline SHA-256: `486a4bdb4b1d5e16a83973439a2249b869f3b05ce1140373ea9d2edd882d6cac`
- Candidate SHA-256: `3b4126f2b32abad5c78ed344de8631b9147ac44c0d1959458a3d572c2b53da38`

### One Worker

| Metric | Baseline | Overlapped | Paired candidate − baseline |
|---|---:|---:|---:|
| Receipt median | 2,790.5 ms | **2,364 ms** | **−421.5 ms median** |
| Receipt range | 2,757–3,249 ms | 2,333–2,594 ms | −655…−351 ms |
| Wall median | 2,908 ms | **2,477.5 ms** | **−411 ms median** |
| Wall range | 2,865–3,409 ms | 2,431–2,894 ms | −530…−352 ms |

The candidate won **10/10** receipt pairs and **10/10** wall pairs. Independent receipt
medians fell **15.28%**, and wall medians fell **14.80%**. Receipt throughput on this
fixture rose from **25.80 to 30.46 frames/s**.

### Two Workers

| Metric | Baseline | Overlapped | Paired candidate − baseline |
|---|---:|---:|---:|
| Receipt median | 1,343 ms | **1,097.5 ms** | **−260.5 ms median** |
| Receipt range | 1,325–1,363 ms | 1,071–1,127 ms | −268…−215 ms |
| Wall median | 1,455 ms | **1,209.5 ms** | **−243 ms median** |
| Wall range | 1,437–1,481 ms | 1,185–1,238 ms | −273…−213 ms |

The candidate won **10/10** receipt pairs and **10/10** wall pairs. Independent receipt
medians fell **18.28%**, and wall medians fell **16.87%**. Receipt throughput rose from
**53.61 to 65.60 frames/s**. Within the candidate, adding the second worker improved
receipt median by **2.154×** and wall median by **2.048×**.

All 40 outputs from the two experiments had the same SHA-256:

`5dd9f72b300482f47fde0d606106335d16b1da8d78bca7a492716b51f23296c2`

This includes every baseline and candidate run. Identical encoded bytes confirm that
the new overlap preserves this fixture's video frames, audio samples and container
composition. Raw executable digests, every paired measurement and all output hashes are
in [one-worker evidence](webaudio-preflight-overlap-w1.json) and
[two-worker evidence](webaudio-preflight-overlap-w2.json). The versioned raw schema keeps
its legacy `pipelined` field name for the candidate arm so earlier evidence remains
comparable; in this report that arm is the preflight-overlap candidate. Reproduce each
row with:

```sh
node scripts/encode_pipeline_ab.mjs --pairs 10 --workers 1 \
  --work-dir target/bench/audio-overlap-w1 \
  --result target/bench/audio-overlap-w1.json \
  --baseline target/bench/ab-binaries/rweave-text-path-cache.exe \
  --candidate target/bench/ab-binaries/rweave-audio-overlap.exe

node scripts/encode_pipeline_ab.mjs --pairs 10 --workers 2 \
  --work-dir target/bench/audio-overlap-w2 \
  --result target/bench/audio-overlap-w2.json \
  --baseline target/bench/ab-binaries/rweave-text-path-cache.exe \
  --candidate target/bench/ab-binaries/rweave-audio-overlap.exe
```

## Boundary and progress

The result is a repeatable scheduling improvement on one complete WebAudio fixture.
It is not a claim about arbitrary graphs, high-resolution memory behavior, every worker
count or live media. The runtime-audio probe remains serial, and cached renders
intentionally do not enter this path. No language model ran, so this stage adds **no
token percentage**; the separately measured structured-edit token reductions remain
unchanged.

The bounded concurrent audio/video preparation is a material pipeline-maturity and
latency improvement rather than a small raster micro-optimization. The management
estimate therefore advances from about **90% to about 91%**. It remains an estimate, not
a Chrome compatibility percentage.
