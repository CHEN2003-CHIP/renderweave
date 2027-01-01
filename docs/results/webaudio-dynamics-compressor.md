# Web Audio DynamicsCompressorNode

RenderWeave now exposes `AudioContext.createDynamicsCompressor()` and the
`DynamicsCompressorNode` wrapper. Threshold, knee, ratio, attack and release use the
existing AudioParam scheduler; Rust clamps their nominal ranges and samples them at
render-quantum boundaries. `reduction` reports the last metered gain reduction in dB.

## Processing model

The implementation follows the structure and published constants of Chromium's
`DynamicsCompressor` kernel while using safe Rust and the existing multichannel graph.
The node has 6 ms of look-ahead, or 288 frames at 48 kHz. It computes the detector from
the current undelayed input and applies the resulting linked gain to the delayed signal.
Stereo channels therefore receive the same gain while retaining their independent
waveforms. Mono inputs follow the same linked detector and gain path.

The compression curve is identity below threshold, then a first-derivative-matched
exponential knee whose slope is solved for the requested ratio. Beyond the knee it is
linear in decibels with slope `1 / ratio`. Parameters change every 128 samples; the
attack/release envelope target and adaptive release rate are recalculated every 32
samples. Attack uses the target detector gain, release uses the adaptive fourth-order
release polynomial, and the resulting compressor gain is warped with `sin(pi/2*g)` to
smooth transitions.

Automatic makeup gain is computed from the full-range compression curve, matching the
Chromium kernel. Metering follows the post-warp gain reduction and releases with a
0.325-second time constant. The compression parameters retain the Web Audio defaults:
threshold -24 dB, knee 30 dB, ratio 12, attack 3 ms and release 250 ms.

## Measured release result

The 160x90, 10 fps, 40-frame fixture compares four separated 440 Hz sine windows at
amplitude 0.8. The first bypasses the compressor. The remaining windows use a hard knee
and 0.1-second release:

1. threshold 0 dB, ratio 20;
2. threshold -20 dB, ratio 2;
3. threshold -20 dB, ratio 20.

FFmpeg decoded the final 4.0-second H.264/stereo-AAC artifact into 192,000 frames before
measuring the fundamental amplitude.

| Configuration | Decoded 440 Hz amplitude | Left/right delta |
|---|---:|---:|
| Bypass | 0.799916 | — |
| Threshold 0 dB, ratio 20 | 0.799980 | — |
| Threshold -20 dB, ratio 2 | 0.581821 | 0 |
| Threshold -20 dB, ratio 20 | 0.435892 | 0 |

At a 0 dB threshold the 0.8 peak input stays below compression and matches bypass. At
-20 dB the same input is above threshold: ratio 2 reduces its fundamental and ratio 20
reduces it further, after automatic makeup has already been included. Both stereo
channels are identical because gain reduction is linked. All **10/10** checks pass.

Direct Rust state tests additionally verify exact 288-frame zero output before the
first look-ahead signal, monotonic and continuous compression curve values, an output
dB slope of 0.25 for ratio 4 above the knee, stereo linked gain, convergence to the
static curve, deeper reduction with faster attack, and faster recovery with a shorter
release time. The graph retains negative dB in `reduction` after rendering compressed
signal. The 34 library tests and 61 headless integration tests pass. Existing release
probes also pass with 17 graph, 14 buffer/effect, 9 media-source, 10 feedback-delay,
22 stereo-panner, 20 channel-routing and 16 node-layout checks.

Single- and two-worker MP4 files are byte-identical, with SHA-256
`1a264c9ae913a9f23730ff760230f8d7c69390486fcd1242c441f05e9a4cfed4`.
The one-worker CLI receipt took 509 ms, the two-worker receipt 339 ms, and the measured
one-worker run including process start took 597 ms. This fixture is not a controlled
parallel-speedup experiment.

## Supported slice and limits

- `threshold`, `knee`, `ratio`, `attack`, `release` and read-only `reduction` are
  exposed. Parameter schedules are sampled once per 128-frame render block as required
  for these k-rate controls.
- The node defaults to count 2, `clamped-max`, `speakers`. Counts 1 or 2 and the
  `clamped-max`/`explicit` modes are supported; `max` and counts above 2 are rejected.
  The shared layout interpretation may select speaker or discrete input conversion.
- Values use the Chromium kernel's algorithm and constants in `f64`. This is not a claim
  of sample-for-sample Chrome equality, whose implementation and browser version can
  differ in floating-point rounding.
- Automatic makeup is implemented. The newer `makeupGain` AudioParam, manual makeup,
  sidechain input, parameter modulation connections and AudioWorklets remain open.
- The meter is graph state updated during offline PCM rendering. It is not a realtime
  UI meter, and concurrent reads during an active render are not synchronized.

This stage adds no model call and therefore no new token percentage. It makes no generic
speed claim; dynamic range and curve correctness are the verified outcomes.

Raw metrics, receipts and commands are in
[webaudio-dynamics-compressor.json](webaudio-dynamics-compressor.json). Reproduce with:

```sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_dynamics_compressor_probe.py
```
