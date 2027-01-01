# Web Audio AudioNode-to-AudioParam modulation

RenderWeave now supports `sourceNode.connect(audioParam)` and
`sourceNode.disconnect(audioParam, output?)`. Modulation edges are stored in Rust beside
audio connections, participate in graph dependency ordering and cycle detection, and
are added to the parameter's intrinsic value and scheduled automation at render time.

## Signal and rate rules

Each modulation connection uses the same output-port index as an audio connection.
Stereo and multichannel sources are downmixed to mono with the speakers rules before
summing; a mono ChannelSplitter port therefore remains an independent control source.
Multiple modulation sources fan into one AudioParam and are summed before being added
to the intrinsic baseline. Disconnecting by target, parameter and optional output
removes only matching modulation edges.

Audio-rate parameters evaluate their modulation sum at every sample. The five k-rate
DynamicsCompressor parameters take a modulation snapshot at each 128-frame boundary
and reuse it for that block. Intrinsic AudioParam getters continue to return the stored
intrinsic schedule value, which is kept separate from the computed modulated value.

Audio and modulation edges share topological dependencies. A cycle with no DelayNode is
rejected. Self-modulation is rejected for this slice, and modulation targeting a
feedback DelayNode's own parameters is rejected before rendering because its recurrence
boundary is evaluated from history before current graph values exist. Ordinary
Delay-contained signal feedback plus modulation of other nodes remains supported.

## Measured release result

The 160x90, 10 fps, 19-frame fixture uses no input files. In the first 0.2-0.9 second
segment, a 440 Hz oscillator feeds GainNode with intrinsic gain 0.5. A 20 Hz oscillator
at depth 0.35 and a 40 Hz oscillator at depth 0.15 both connect to that gain AudioParam.
The resulting signal is:

```text
0.5 sin(440) + 0.35 sin(20) sin(440) + 0.15 sin(40) sin(440)
```

This predicts a 0.5 carrier and sidebands of 0.175 at 420/460 Hz plus 0.075 at
400/480 Hz. In a second segment a mono 1100 Hz oscillator passes through StereoPanner
with intrinsic pan 0 while a ConstantSource adds 0.5 to `pan`, predicting left/right
amplitudes `0.382683 / 0.923880`.

FFmpeg decoded the final 1.9-second H.264/stereo-AAC artifact into 91,200 frames.

| Measured component | Expected | Decoded AAC |
|---|---:|---:|
| Gain-modulated carrier 440 Hz | 0.500000 | 0.499946 |
| 20 Hz lower sideband 420 Hz | 0.175000 | 0.174980 |
| 20 Hz upper sideband 460 Hz | 0.175000 | 0.175002 |
| 40 Hz lower sideband 400 Hz | 0.075000 | 0.074996 |
| 40 Hz upper sideband 480 Hz | 0.075000 | 0.074995 |
| Pan-modulated 1100 Hz on left | 0.382683 | 0.382187 |
| Pan-modulated 1100 Hz on right | 0.923880 | 0.923729 |

The carrier and all four sidebands verify modulation depth, frequency and fan-in after
AAC encoding. The panner pair verifies modulation of a different AudioNode parameter
and the existing mono equal-power panning law. All **11/11** checks pass.

Exact PCM tests additionally verify a 0.5 gain plus 0.25 ConstantSource becomes 0.75
and returns to 0.5 after disconnect; stereo 0.8/0.4 modulation averages to 0.6 before
fan-in summation; DC 0.5 drives pan to the expected left/right coefficients; duplicate
connections are idempotent; zero-delay modulation cycles and self-modulation are
rejected. A k-rate case raises compressor threshold by 20 dB through a ConstantSource
and verifies the 128-frame snapshot changes graph reduction. The 38 library tests and
61 headless integration tests pass. Existing release probes pass with 17 graph, 14
buffer/effect, 9 media-source, 10 feedback-delay, 22 stereo-panner, 20 channel-routing,
16 node-layout and 10 dynamics-compressor checks.

Single- and two-worker MP4 files are byte-identical, with SHA-256
`f4a90d5624c65f1fd21abdffe92a344f41e37fdf7dadb67403ee1819effa187f`.
The one-worker CLI receipt took 404 ms, the two-worker receipt 232 ms, and the measured
one-worker run including process start took 497 ms. This small fixture is not a
controlled parallel-speedup result.

## Supported slice and limits

- Output-port-aware node-to-AudioParam connection, duplicate suppression, exact
  disconnect, speaker mono downmix, fan-in summing, AudioParam schedules and k-rate
  block snapshots are supported.
- Modulation of feedback DelayNode parameters and self-modulation remain unsupported and
  are rejected rather than evaluated as an algebraic loop.
- List-valued `connect()` overloads, AudioWorklets, sidechain inputs, manual compressor
  makeupGain and exact browser sample parity remain open.

This stage adds no model call and therefore no token percentage. It makes no generic
performance claim: modulation adds a control-signal graph pass, and any cost or benefit
depends on graph size and must be measured with a fixed workload.

Raw metrics, receipts and commands are in
[webaudio-param-modulation.json](webaudio-param-modulation.json). Reproduce with:

```sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_param_modulation_probe.py
```
