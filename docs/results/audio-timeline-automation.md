# Frame-sampled runtime audio automation

Scripts can now change HTML audio during the same __rw_set_time timeline that drives
visual animation. Before encoding, RenderWeave initializes a probe document and samples
that hook at every output frame. Rust serializes connected audio/video nodes with stable
handles after each hook, compiles equal consecutive states into continuous audio runs,
and gives the resulting segments to the existing offline mixer.

The probe does not paint frames or decode video RGBA during preflight. It advances only
the script-visible media clock, so video.currentTime/duration/ended stay available
without a second video decode. Pages with no audio nodes and no ordinary Audio /
HTMLAudioElement / quoted-audio indicators in their inline, module or classic scripts
skip this work.

## Measured timeline

The release fixture starts with zero audio elements. Its hook performs all of the
following during a 160x90, 10 fps, 23-frame render:

- creates a 0.5-gain voice at 0.0 s, raises gain to 1.0 at 0.3 s, mutes it at 0.6 s,
  unmutes at 0.8 s and removes it at 0.9 s;
- creates a second source at 0.9 s with gain 0.4, seeks it to source time 0.4 s at
  1.1 s and removes it at 1.5 s;
- creates a looping 0.25-gain source at 1.5 s, replaces its src at 1.8 s without
  resetting volume/loop or continuing the old playback position, then removes it at
  2.1 s.

Source files change frequency every 200 or 300 ms. That makes both gain and exact
playback position observable in the decoded AAC spectrum. The output is exactly 2.3 s
with 23 H.264 frames, stereo 48 kHz AAC and 110,400 decoded mono samples.

| Timeline window | Operation being proven | Measured result |
|---|---|---|
| 0.05–0.25 s | initial gain 0.5 | 440 Hz **0.199974**, largest other tone 0.000021 |
| 0.35–0.55 s | gain changed to 1.0 | 550 Hz **0.399967**, other 0.000031 |
| 0.62–0.72 s | muted but playback continues | RMS **0.00000304** |
| 0.80–0.90 s | resume at source position 0.8 s | 660 Hz **0.399946**, other 0.000038 |
| 0.92–1.02 s | source created by hook | 330 Hz **0.160012**, other 0.000014 |
| 1.12–1.22 s | runtime seek to 0.4 s | 880 Hz **0.160039**, other 0.000007 |
| 1.34–1.44 s | seek continues to 0.6 s | 990 Hz **0.159963**, other 0.000008 |
| 1.52–1.62 s | looped source created | 660 Hz **0.099986**, other 0.000003 |
| 1.70–1.80 s | second loop pass | 660 Hz **0.099981**, other 0.000007 |
| 1.82–1.92 s | src replacement restarts at zero | 1320 Hz **0.100029**, other 0.000002 |
| 2.00–2.10 s | new source loops independently | 1320 Hz **0.099985**, other 0.000002 |
| 2.12–2.25 s | final node removed | RMS **0.00001219** |

All **19/19** assertions passed. Single- and two-worker output bytes and SHA-256 are
identical:
02f3d2060c4018edcf73b31be4b712b4b6fe2762663065d7d1df82284c9ab376.
The one-worker CLI receipt was 199 ms and the two-worker receipt 207 ms; these short
timings are not a parallel-speedup claim.

## State semantics

Volume and mute changes preserve the element's playback epoch: muting at 0.6 s and
unmuting at 0.8 s resumes at source position 0.8 s. Removing a node resets its epoch;
reconnecting or creating one starts from its current offset. Assigning runtime src or
currentTime increments internal revisions, resets the epoch and uses the new offset.
The src setter also removes the old offset, matching browser currentTime reset behavior.

Identical consecutive states are coalesced. Only gain, mute/resume, connection, source,
seek and loop boundaries create mix segments. This avoids one FFmpeg input per frame
for a steady sound while retaining frame-accurate transitions.

## Cache and regression evidence

The dependency digest includes static HTML audio and ordinary local audio literals in
inline scripts, external classic scripts and module graphs. The cache stores the
canonical mixed-content key and, only when every mixed path is tracked, a raw fast-hit
alias.

On this dynamic fixture, the cold cached receipt was 209 ms. The next process returned
artifact_cache_hit in **4 ms** with identical bytes; external wall including startup was
301.6 ms cold and 92.5 ms warm. Changing only swap-b.wav bytes invalidated the alias:
the next run missed, reported 23 frame writes, changed the MP4 from 34,142 to 34,201
bytes and produced a different SHA-256.

The earlier initialization-time runtime-audio probe and declarative 440/880 Hz audio
probe both pass unchanged. The media-rich HyperFrames comparison was also rerun:
RenderWeave median moved from 769 to 917 ms (+148 ms / 19.2%) on that audible page,
while retaining 8.39x median wall-time advantage in the refreshed independent pair.
This is the measured price of timeline preflight on a page with audio; pages that do
not declare or mention audio skip it. The refreshed result is in the
[media-rich report](web-media-rich-benchmark.md).

## Boundary

Changes are sampled immediately after each __rw_set_time call, matching the discrete
frame timeline. Continuous sub-frame curves are quantized to rendered frames. Browser
media events, buffering/network behavior and full playback-clock parity remain open.
The later [offline Web Audio graph report](webaudio-graph.md) covers a bounded basic
node graph; broader Web Audio media-source/filter graphs remain open. Script detection
uses ordinary Audio/HTMLAudioElement/AudioContext/quoted-audio indicators; deliberately
obfuscated audio construction without those indicators does not opt into preflight.

This stage adds no language-model call or token percentage. Raw measurements, receipts,
cache invalidation, window checks and commands are in
[audio-timeline-automation.json](audio-timeline-automation.json). Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/audio_timeline_automation_probe.py
~~~
