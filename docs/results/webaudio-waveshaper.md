# Web Audio WaveShaperNode curve mapping and oversampling

RenderWeave now exposes `AudioContext.createWaveShaper()` and `WaveShaperNode` with a
nullable `Float32Array` curve and `none`, `2x` or `4x` oversampling. Curves are copied
into Rust when assigned; JavaScript mutations after assignment do not affect rendering.

## Curve and oversampling implementation

With no curve, samples pass through unchanged. A finite curve of at least two values is
received through `Float32Array`, copied into the graph and locked after its first
non-null assignment as required by the curve-set slot. Assigning `null` clears and
disables shaping but does not unlock the slot for a second non-null curve.

For input `x` and an `N`-value curve, Rust computes
`v = (N - 1) * (x + 1) / 2`. Values below zero use the first coefficient, values at or
above `N - 1` use the last coefficient, and interior samples linearly interpolate the
two surrounding coefficients. This works for odd and even lengths. Modern Web Audio
does not force odd symmetry: an even curve interpolates its two center values at zero,
while an odd curve can intentionally return a non-zero DC value for zero input. This
renderer preserves that specification behavior, including DC output when no source is
started.

`2x` and `4x` use deterministic Blackman-windowed sinc FIR stages. The 2x path uses
33-tap filters and the 4x path uses 65-tap filters at their high-rate domain, with cutoff
at the original Nyquist frequency. The upsampler has gain equal to its factor and the
downsampler has unity DC gain; both are normalized after windowing. Each channel keeps
its own filter histories. The filters are causal and introduce implementation-defined
latency/tail work, which the specification permits. Exact browser filter coefficients
are not part of the standard and are not claimed equal.

## Measured release result

The 160x90, 10 fps, 29-frame fixture synthesizes a 101-point `tanh(4*x)` curve and four
separate bursts; no input files are read.

- A 440 Hz, amplitude-0.8 sine passes through the curve without oversampling to expose
  meaningful odd harmonics at 1320 and 2200 Hz.
- Three 10 kHz, amplitude-0.8 bursts use `none`, `2x` and `4x`. Without oversampling,
  the fifth nonlinear harmonic folds from 50 kHz to a 2 kHz alias. Oversampling shapes
  at the higher rate before anti-alias filtering and downsampling.

FFmpeg decoded the final 2.9-second H.264/stereo-AAC artifact into 139,200 sample frames.

| Measurement | Decoded AAC amplitude |
|---|---:|
| 440 Hz soft-clipped fundamental | 1.215966 |
| 1320 Hz third harmonic | 0.297117 |
| 2200 Hz fifth harmonic | 0.107357 |
| 10 kHz fundamental, no oversampling | 1.061394 |
| 2 kHz alias, no oversampling | 0.093753 |
| 10 kHz fundamental, 2x | 0.973762 |
| 2 kHz alias, 2x | 0.033266 |
| 10 kHz fundamental, 4x | 0.972614 |
| 2 kHz alias, 4x | 0.032627 |

The third and fifth harmonics confirm nonlinear shaping rather than pass-through.
After AAC, 2x reduces the 2 kHz alias by **64.5%** and 4x by **65.2%**, while their
10 kHz fundamentals remain within 8.4% of the unsampled case. AAC coding noise masks a
meaningful additional 4x reduction at this frequency, so the encoded result does not
claim a 4x-over-2x advantage. All **11/11** checks pass.

Direct PCM analysis uses the same curve on a 10 kHz sine, discards filter startup, and
measures an integer-cycle 12,000-sample window. Against no oversampling, 2x reduces the
2 kHz alias to below 25% and 4x to below 10%, while both preserve the fundamental within
10%. Other exact tests verify odd/even curve interpolation, clamping outside `[-1, 1]`,
curve snapshot/lock/clear behavior, null pass-through and non-zero curve output with no
active source. The 46 library tests and 61 headless integration tests pass. Existing
release probes retain 17 graph, 14 buffer/effect, 9 media-source, 10 feedback-delay,
22 stereo-panner, 20 channel-routing, 16 node-layout, 10 dynamics-compressor,
11 AudioParam-modulation, 9 original convolver and 12 true-stereo checks.

Single- and two-worker MP4 files are byte-identical, with SHA-256
`50f3713a71b6499cb30b21064933b2bc28384d55eba659ef03664d539358c9d7`.
The one-worker CLI receipt took 317 ms, the two-worker receipt 344 ms, and the measured
one-worker run including process start took 400 ms. This small fixture is not a
controlled parallel-speedup comparison.

## Supported slice and limits

- Null passthrough, finite copied curves of length at least two, exact linear curve
  interpolation, DC tails, all input channel layouts up to six channels and
  `none`/`2x`/`4x` oversampling are supported.
- Infinite and NaN curve values are rejected. The Web Audio options-object constructor
  remains separate from this factory/property implementation.
- Oversampling filters are fixed safe-Rust Blackman-windowed sinc FIRs. Their latency
  and stopband are deterministic but intentionally not identical to Chrome or another
  browser, whose specification allows different filters.
- AudioWorklet, arbitrary browser DSP parity, graph-wide oversampling memory budgeting
  and configurable multichannel Destination remain open.

This stage adds no model call and no token percentage. Oversampling performs additional
filter work by design, so no speed benefit is claimed; the verified benefit is reduced
aliasing at a controlled quality threshold.

Raw metrics, receipts and commands are in
[webaudio-waveshaper.json](webaudio-waveshaper.json). Reproduce with:

```sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_waveshaper_probe.py
```
