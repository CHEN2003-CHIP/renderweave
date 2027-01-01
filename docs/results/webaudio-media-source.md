# MediaElementAudioSource routing into the offline graph

AudioContext.createMediaElementSource now connects a real HTML audio element to the
Rust Web Audio graph. Once bound, the element is excluded from the direct HTML mix.
RenderWeave decodes that element's frame-sampled timeline to PCM, feeds it into the
MediaElementAudioSourceNode and runs it through the graph's Gain, Delay, Biquad and
other supported nodes before the final AAC mix. Binding the same element twice is
rejected, matching the one-source-per-element rule.

## Release evidence

The fixture supplies a real 1.7-second local WAV containing 440 Hz at source amplitude
0.4. HTML attributes place it at 0.1 s for a 1.4 s visible duration with data-volume 0.5.
Script binds the element to AudioContext, then routes it through Gain 0.5 into a 0.1 s
Delay. At 0.8 s, Gain changes to 1.0.

The 160x90, 10 fps, 17-frame render produced exact 1.7-second H.264 and stereo 48 kHz
AAC.

| Window | What it proves | Measured |
|---|---|---|
| 0.00–0.08 s | before element start | RMS **0** |
| 0.12–0.18 s | element is active, but graph delay is 0.1 s | RMS **0**; no bypass/direct path |
| 0.25–0.60 s | WAV -> media source -> Gain 0.5 -> Delay | 440 Hz per channel **0.070692** |
| 1.00–1.30 s | Gain changed to 1.0, change arrives after Delay | 440 Hz per channel **0.141433** |
| 1.64–1.70 s | after HTML visible end | RMS **0** |

The mono source is upmixed with FFmpeg's equal-power coefficient 1/sqrt(2). Before the
graph gain it is therefore 0.141421 per channel for a nominal 0.2 full-power amplitude;
after Gain 0.5 it is 0.070711. If the element had also remained in the direct mix, its
0.141421 channel contribution would have been added and the first measurement would be
about three times larger. The complete silence before Delay proves that bypass is absent.

All **9/9** checks passed. Single- and two-worker outputs have identical SHA-256:
9b72f72f5c5ef8e79e8985de1bbc504b9a1c83b58f6d12cf07a83e3db46fcb60.
The one-worker CLI receipt was 264 ms and two-worker 257 ms. These short process timings
are recorded as reproducibility data, not as a speedup claim.

## Integration semantics

- Static or frame-sampled HTML audio compiled for the bound DOM handle becomes the
  graph input; its volume, start, duration, offset, mute and source timeline still
  apply before graph processing.
- The bound handle is removed from direct HTML mixing. External --audio remains a
  separate direct input.
- Per-element decoded input is padded to the video duration and supplied to graph
  render at 48 kHz. Graph output then joins ordinary direct HTML audio in the final mix.
- Canonical encoded artifacts include the synthesized/mixed audio bytes; the raw
  fast-hit alias remains guarded by all source and HTML-audio dependency hashes.

The preceding 17-check oscillator graph and 14-check buffer/delay/filter probes pass
unchanged, as do initialization-time runtime audio and frame-sampled automation.

## Boundary

The release probe covers HTMLAudioElement with a local mono WAV. HTMLVideoElement is
accepted by the bridge and uses the same compiler handle, but a video-embedded audio
probe is still required before claiming that path. Remote/streaming media, buffering,
full media events/playback gating, multiple contexts, mutable graph connection history,
AudioWorklet and feedback delay cycles remain open.

This stage adds no model call or token percentage. Raw spectra, receipts, checks and
commands are in [webaudio-media-source.json](webaudio-media-source.json). Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_media_source_probe.py
~~~
