# WebAudio probe paint suppression

The frame-ordered WebAudio probe executes the page's explicit-time hook to discover
audio-node and AudioParam changes. A hook that also draws its visual frame previously
repeated all Canvas pixel work in this serial probe even when the probe only consumed
audio state. The later page workers performed the same painting again for delivery.

## Change

The probe now suppresses Canvas paint operations when the inline page and its local
JavaScript dependencies contain no known Canvas/WebGL readback call. Assignments,
transforms, path construction, AudioParam updates and other script-visible operations
still run. Paint-only operations return before touching pixels, so they cannot change
the audio state collected by the probe.

This is guarded at two levels. A statically visible readback or pixel-consuming API in
the source disables suppression for the entire probe. If a dynamically constructed or
aliased API observes a Canvas during suppressed execution, the surface records the
observation. The probe stops immediately, discards its partial result, opens a fresh
document with painting enabled and repeats all frames in order from frame zero. New
Canvas surfaces inherit the current suppression state.

Readback detection covers Canvas export, hit testing, bitmap/stream creation, pattern and
image consumption, WebGL readPixels, texture uploads, external-image copies and buffer
readback. The source check is deliberately conservative: comments or unused strings can
disable the optimization, while the runtime observation guard remains authoritative for
dynamic access.

## Correctness gates

A real FFmpeg regression concatenates the readback method name at runtime and uses the
returned red channel to decide whether the AudioContext gain is 0.25 or zero. The source
scan cannot see the contiguous API name, so this exercises the dynamic-observation
fallback rather than the static rejection. The rendered MP4 contains at least 16,000
decoded 48 kHz mono samples and measures RMS above 0.1, proving that the readback-dependent
audio was preserved. The Canvas unit gate verifies that suppressed fillRect leaves the
pixels transparent and that disabling suppression restores normal painting.

## Controlled paired result

Two independently linked release executables were compared on the complete 640x360,
24 fps, 72-frame WebAudio composition. Both arms used medium H.264, CRF 18, the same
FFmpeg 9.1 build and fresh output directories without cache. Ten alternating AB/BA pairs
ran at each worker count. The baseline is the audited WebAudio-preflight-overlap binary;
the candidate adds only this probe-paint change.

- Baseline SHA-256: `3b4126f2b32abad5c78ed344de8631b9147ac44c0d1959458a3d572c2b53da38`
- Candidate SHA-256: `90621846d4308ec3e47d38b37d93ef5438e0156eeafec24489458d2e9d9f4840`

### One worker

| Metric | Before | Probe suppressed | Paired candidate - baseline |
|---|---:|---:|---:|
| Receipt median | 2,376 ms | **2,256 ms** | **-121.5 ms median** |
| Receipt range | 2,354-2,497 ms | 2,237-2,304 ms | -193 to -76 ms |
| Wall median | 2,485.5 ms | **2,362 ms** | **-116.5 ms median** |
| Wall range | 2,464-2,640 ms | 2,351-2,588 ms | -167 to -52 ms |

The candidate won 10/10 receipt pairs and 10/10 wall pairs. Independent receipt medians
fell **5.05%** and wall medians fell **4.97%**. Receipt throughput rose from 30.30 to
31.91 frames/s.

### Two workers

| Metric | Before | Probe suppressed | Paired candidate - baseline |
|---|---:|---:|---:|
| Receipt median | 1,121 ms | **1,009 ms** | **-106 ms median** |
| Receipt range | 1,088-1,153 ms | 993-1,033 ms | -160 to -75 ms |
| Wall median | 1,231.5 ms | **1,120.5 ms** | **-109 ms median** |
| Wall range | 1,205-1,271 ms | 1,099-1,147 ms | -163 to -76 ms |

The candidate won 10/10 receipt pairs and 10/10 wall pairs. Independent receipt medians
fell **9.99%** and wall medians fell **9.01%**. Receipt throughput rose from 64.23 to
71.36 frames/s.

All 40 encoded outputs had the same SHA-256:

`5dd9f72b300482f47fde0d606106335d16b1da8d78bca7a492716b51f23296c2`

Identical encoded bytes confirm that video frames, audio samples and container ordering
are unchanged on this fixture. Raw executable digests, every pair and every output hash
are in [one-worker evidence](webaudio-probe-paint-suppression-w1.json) and
[two-worker evidence](webaudio-probe-paint-suppression-w2.json). Reproduce each row
after building the candidate release binary:

```sh
node scripts/encode_pipeline_ab.mjs --pairs 10 --workers 1 \
  --work-dir target/bench/audio-probe-paint-w1 \
  --result target/bench/audio-probe-paint-w1.json \
  --baseline target/bench/ab-binaries/rweave-audio-overlap.exe \
  --candidate target/bench/ab-binaries/rweave-audio-probe-suppression.exe

node scripts/encode_pipeline_ab.mjs --pairs 10 --workers 2 \
  --work-dir target/bench/audio-probe-paint-w2 \
  --result target/bench/audio-probe-paint-w2.json \
  --baseline target/bench/ab-binaries/rweave-audio-overlap.exe \
  --candidate target/bench/ab-binaries/rweave-audio-probe-suppression.exe
```

## Boundary and progress

The benefit grows with the amount of Canvas work repeated inside the time hook. The
second worker helps more because removing the serial probe shortens the critical path
before parallel frame production begins. The fixture-specific reduction is not a
general claim about every WebAudio page; pages that visibly read pixels stay on the
unchanged path, and dynamically detected reads pay for the discarded probe before the
full replay.

No language model ran, so this stage adds **no token percentage**. The separately
measured 51.25% to 90.0% structured-edit total-token reductions remain unchanged. The
verified latency and redundant-work removal advance the management planning estimate
from about **91% to about 92%**.
