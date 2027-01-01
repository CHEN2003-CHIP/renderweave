# Web Audio ConvolverNode with partitioned FFT convolution

RenderWeave now exposes `AudioContext.createConvolver()` and `ConvolverNode` with a
nullable `buffer` property and the `normalize` attribute. The impulse response is
uploaded into Rust when `buffer` is assigned and is snapshotted at that point. Assigning
`null` clears it; later changes to `normalize` take effect only after assigning the
buffer again.

## Partitioned convolution

The renderer uses a zero-extra-latency hybrid partition scheme at 48 kHz:

- The first 128 IR coefficients are evaluated as a direct FIR head for each sample.
- Later 128-coefficient partitions are transformed with a fixed 256-point radix-2 FFT.
- Completed input blocks are transformed once, multiplied across IR partition spectra,
  and accumulated into their future output-block spectra.
- Each output channel performs one inverse FFT per completed block. Overlap-add supplies
  the second half of the preceding block.

This keeps every tail partition in the frequency domain while the direct head supplies
samples that cannot wait for a complete input block. The returned signal is therefore
linear convolution without an added 128-sample algorithmic delay. A causal tap that
crosses from the first partition into a later FFT partition still arrives on its exact
requested sample. The transform is safe Rust, uses no external FFT library and keeps all
tables and overlap state owned by the node renderer.

## Channel mapping and normalization

The current `AudioBuffer` supports one or two channels. Convolver supports every
corresponding input/IR mapping: mono input with mono IR produces mono; mono input with
stereo IR produces stereo from the two IR channels; stereo input with mono IR applies
that IR independently to both inputs; stereo input with stereo IR maps left input/left
IR to left and right input/right IR to right. Inputs with more than two channels are
downmixed according to the node layout before convolution.

For `normalize=true`, the IR is scaled using the specification's RMS-power formula:
square all samples in all channels, divide by `channels * length`, take the square root,
floor at `0.000125`, then apply `0.00125 / power * 44100 / sampleRate`. Normalization
changes are recorded only when a buffer is assigned. `normalize=false` uses exact linear
convolution coefficients. This slice accepts one or two IR channels at the context's
48 kHz sample rate and up to 30 seconds of IR data.

## Measured release result

The 160x90, 10 fps, 14-frame fixture synthesizes both input bursts and both IR buffers
in JavaScript; it reads no input audio files and disables normalization for predictable
amplitudes.

1. A mono 440 Hz burst at amplitude 0.8 feeds a 12,000-sample IR with taps 0.4 at 80 ms
   and 0.2 at 240 ms. The expected delayed bursts are 0.32 and 0.16.
2. A stereo 2400-sample source contains left 660 Hz at 0.4 and right 1320 Hz at 0.2. Its
   5,761-sample stereo IR places 0.5 on left at 50 ms and 1.0 on right at 120 ms,
   predicting independent 0.2 amplitudes on the matching sides.

FFmpeg decoded the final 1.4-second H.264/stereo-AAC artifact into 67,200 frames.

| Measurement | Expected | Decoded AAC |
|---|---:|---:|
| 440 Hz before first mono tap | 0 | 0 |
| First mono tap, 80 ms after burst start | 0.320000 | 0.321684 |
| Second mono tap, 240 ms after burst start | 0.160000 | 0.160828 |
| Stereo left tap at 660 Hz | 0.200000 | 0.199300 |
| Stereo left 1320 Hz cross-talk residual | 0 | 0.002770 |
| Stereo right tap at 1320 Hz | 0.200000 | 0.200435 |
| Stereo right 660 Hz cross-talk residual | 0 | 0.002760 |

Both delayed bursts occur after their source has stopped, proving tail retention. All
**9/9** checks pass.

Direct PCM tests compare the 256-point FFT engine against an independent time-domain
convolution over 700 pseudo-random input samples and a 300-coefficient multi-partition
IR; absolute error stays below `1e-9`. Another test places a single tap at index 130,
across the direct-head/FFT boundary, and observes zero at every other sample. Unit cases
also verify all four one/two-channel mappings, the exact normalization scale and graph
tail rendering after a one-sample source buffer ends. The 42 library tests and 61
headless integration tests pass. Existing probes retain 17 graph, 14 buffer/effect,
9 media-source, 10 feedback-delay, 22 stereo-panner, 20 channel-routing, 16 node-layout,
10 dynamics-compressor and 11 AudioParam-modulation checks.

Single- and two-worker MP4 files are byte-identical, with SHA-256
`9db1d491e8bc88addaefeb83060d3e375a421afe09ada2750e550eb6a83fe4dc`.
The one-worker CLI receipt took 431 ms, the two-worker receipt 243 ms, and the measured
one-worker run including process start took 517 ms. This small fixture is not a
controlled parallel-speedup comparison.

## Supported slice and limits

- Mono/stereo input, mono/stereo IR, default automatic normalization, disabled
  normalization, null clearing, finite impulse validation and source-tail
  rendering are supported.
- Four-channel true-stereo IR is specified by Web Audio but cannot be represented by the
  current two-channel `AudioBuffer`; it remains open rather than being silently folded
  into a two-channel mapping.
- IR sample rate must equal the 48 kHz context rate as required by the specification.
  The node options-object constructor and configurable multichannel destination remain
  open.
- A 30-second stereo IR can require about 2.88 million input coefficients before derived
  FFT tables. Storage is bounded by validation, but a general graph-wide convolution
  memory budget and benchmark suite remain production work.
- AudioWorklets, DynamicsCompressor manual makeup, browser-identical floating-point
  parity and sample-accurate Web Audio render quanta remain open.

This stage adds no model call and no token percentage. The partitioning changes the
implementation from per-sample direct work to a frequency-domain tail, but no generic
speedup is claimed without a matched long-IR benchmark against another renderer.

Raw metrics, receipts and commands are in
[webaudio-convolver.json](webaudio-convolver.json). Reproduce with:

```sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_convolver_probe.py
```
