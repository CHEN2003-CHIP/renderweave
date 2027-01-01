# Web Audio StereoPannerNode and channel-layout routing

RenderWeave now exposes `AudioContext.createStereoPanner()` and
`StereoPannerNode`. Its `pan` AudioParam uses the existing bounded schedule engine,
defaults to 0, is processed at audio rate and is clamped to `[-1, 1]` for each sample.
The Rust graph evaluates the mandatory [W3C panning algorithm][panning] separately for
mono and stereo inputs; JavaScript only creates nodes and schedules their parameters.

[panning]: https://www.w3.org/TR/webaudio-1.1/#stereopanner-algorithm

## Channel-layout evaluation

Mono oscillators, constant sources and one-channel buffers retain a mono layout through
Gain, Delay and Biquad nodes. One or more mono connections still form a mono panner
input. A two-channel buffer, a panner output, or the current interleaved-stereo decoded
media path seeds a stereo layout that propagates through layout-preserving processors.
This distinction is required because the same pan value intentionally produces
different channel gains for mono and stereo input.

For a mono input, the implementation computes `x = (pan + 1) / 2`, then applies
`cos(x*pi/2)` to the left output and `sin(x*pi/2)` to the right. Power is constant across
the pan sweep. For stereo input it follows the specification's piecewise crossfeed: a
negative pan keeps the left channel at full level, crossfeeds right into left and
equal-power attenuates right; a positive pan performs the mirror operation. At pan 0 a
stereo source passes through unchanged, and at either extreme both input channels are
summed into the selected side.

## Measured release result

The 160x90, 10 fps, 46-frame fixture has no input audio files. It synthesizes three
mono cases, a linear pan sweep from `-1` at 2.0 s to `+1` at 2.8 s, and a stereo buffer
with 660 Hz at 0.4 on the left and 1320 Hz at 0.2 on the right. FFmpeg decoded the
resulting 4.6-second H.264/stereo-AAC artifact into 220,800 sample frames before
measuring tone amplitude and RMS.

| Case | Expected | Decoded measurement |
|---|---:|---:|
| Mono 440 Hz at pan 0, left | `0.4 * cos(pi/4) = 0.282843` | 0.282801 |
| Mono 440 Hz at pan 0, right | `0.4 * sin(pi/4) = 0.282843` | 0.282801 |
| Mono 660 Hz at pan -1, left | 0.400000 | 0.399992 |
| Mono 660 Hz at pan -1, right | 0 | 0 |
| Mono 880 Hz at pan +1, right | 0.400000 | 0.399990 |
| Mono 880 Hz at pan +1, left | 0 | 0 |
| Stereo 660/1320 Hz at pan 0 | left 0.4, right 0.2, no crossfeed | 0.399950 / 0.199940 |
| Stereo 1320 Hz cross-talk into left at pan 0 | 0 | 0.000000459 |
| Stereo hard left, left 660/1320 Hz | 0.4 / 0.2 | 0.399969 / 0.199976 |
| Stereo hard left, right residuals | 0 / 0 | 0 / 0 |
| Stereo hard right, right 660/1320 Hz | 0.4 / 0.2 | 0.399939 / 0.199995 |
| Stereo hard right, left residuals | 0 / 0 | 0 / 0 |

During the automated sweep, left RMS moves from **0.271680** in the early window to
**0.078233** late, while right RMS moves from **0.078319** to **0.271820**. Early and
late combined power are **0.079944** and **0.080007**, agreeing with the constant-power
target despite AAC encoding. All **22/22** checks pass.

Exact Rust PCM tests additionally compare mono output at every integer and half-pan
position, out-of-range inputs at -3 and +3, all five spec branch cases for stereo input,
and five consecutive automated samples. The automated PCM frames conserve unit power
within `1e-7`. The 23 library tests and 61 headless integration tests pass. The existing
release probes also pass: 17 graph checks, 14 buffer/effect checks, 9 media-source checks
and 10 feedback-delay checks.

Single- and two-worker MP4 files are byte-identical, with SHA-256
`1a417fc95227d9c879f732fe392101fc02380b06bd9d20cf3f90ec9a43d2df47`.
The one-worker CLI receipt took 511 ms, the two-worker receipt 333 ms, and the measured
one-worker run including process startup took 610 ms. This single 46-frame fixture is
not a parallel-speedup experiment; no generic performance claim is made from it.

## Supported slice and limits

- `createStereoPanner()` produces an instance of the exported `StereoPannerNode` class.
  The options-object constructor form is not implemented.
- `pan.value` stores finite JavaScript values; rendering clamps the computed sample value
  to the specification range. Set, linear, exponential and target automation use the
  shared AudioParam evaluator.
- Mono and stereo layouts are verified for the listed source types. The current media
  decoder emits interleaved stereo PCM, so its graph source is treated as stereo even
  when the underlying container was mono. Channel count is not yet exposed through the
  complete AudioNode property model.
- Channel splitters/mergers, PannerNode/HRTF, more than two input channels,
  AudioWorklets and browser-identical render quanta remain open.

This stage adds no model call and therefore no new token percentage. Raw metrics,
receipts and commands are in
[webaudio-stereo-panner.json](webaudio-stereo-panner.json). Reproduce with:

```sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_stereo_panner_probe.py
```
