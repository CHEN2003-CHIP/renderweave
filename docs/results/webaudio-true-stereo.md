# Four-channel AudioBuffer and true-stereo convolution

`AudioBuffer` now supports one through six channels instead of only mono/stereo.
`AudioBufferSourceNode` uploads and renders every channel, layout-preserving nodes carry
it through the six-channel frame model, and the stereo destination applies the existing
speakers downmix matrices. `ConvolverNode` accepts the specification's 1-, 2- or
4-channel impulse responses.

## True-stereo matrix

For a four-channel IR, the renderer builds four independent partitioned FFT paths:

| IR channel | Input | Output |
|---|---|---|
| 0 | left | left |
| 1 | left | right |
| 2 | right | left |
| 3 | right | right |

The two paths targeting an output are accumulated in the same frequency-domain output
block before its single inverse FFT. Their time-domain head contributions are also
summed. With mono input, both virtual left and right input buses use the same source, so
all four IR channels contribute to the stereo output as required by the Web Audio
channel diagram. Four-channel normalization includes the specification's additional
0.5 true-stereo compensation.

The JS `ConvolverNode.buffer` setter snapshots all four channels. A buffer with three
channels or a sample rate other than the 48 kHz context is rejected with a
`NotSupportedError`-named error before graph configuration changes.

## Measured release result

The 160x90, 10 fps, 6-frame fixture contains no input files. It synthesizes a stereo
source with left 660 Hz at 0.4 and right 1320 Hz at 0.2, plus a 5,761-sample four-channel
IR with normalization disabled. The IR taps are:

- channel 0: left-to-left, 0.5 at 30 ms;
- channel 1: left-to-right, 0.25 at 60 ms;
- channel 2: right-to-left, 0.75 at 90 ms;
- channel 3: right-to-right, 1.0 at 120 ms.

FFmpeg decoded the final 0.6-second H.264/stereo-AAC artifact into 28,800 sample frames.

| IR path | Expected amplitude | Decoded amplitude | Opposite-tone residual in window |
|---|---:|---:|---:|
| IR0 left → left, 660 Hz | 0.200000 | 0.199821 | 0.0000175 |
| IR1 left → right, 660 Hz | 0.100000 | 0.100102 | 0.0000190 |
| IR2 right → left, 1320 Hz | 0.150000 | 0.149989 | 0.0000321 |
| IR3 right → right, 1320 Hz | 0.200000 | 0.200357 | 0.0000998 |

Each tap appears on the specified physical output side at its specified delay. The
residual column measures the opposite input tone during that tap's window, confirming
that a single IR channel is not leaking into another path. All **12/12** checks pass.

Exact PCM tests additionally multiply stereo input `[5, 7]` by delta IR channels
`[1, 2, 3, 4]` and verify left `5*1 + 7*3 = 26`, right `5*2 + 7*4 = 38`; mono input 5
produces `20 / 30` from all four virtual buses. The 4-channel normalization scale is
checked against the extra 0.5 compensation. A direct four-channel `AudioBufferSource`
with channels `0.1, 0.2, 0.3, 0.4` downmixes at the destination to `0.2 / 0.3`, matching
the quad speaker matrix. The 43 library tests and 61 headless integration tests pass.
Existing probes retain 17 graph, 14 buffer/effect, 9 media-source, 10 feedback-delay,
22 stereo-panner, 20 channel-routing, 16 node-layout, 10 dynamics-compressor,
11 AudioParam-modulation and 9 original convolver checks.

Single- and two-worker MP4 files are byte-identical, with SHA-256
`3539cf9c2b6ade887b2e4f75f8da3ff95e881cd116c940537cb64c04b215c005`.
The one-worker CLI receipt took 356 ms, the two-worker receipt 194 ms, and the measured
one-worker run including process start took 448 ms. This fixture is not a controlled
parallel-speedup result.

## Supported slice and limits

- AudioBuffer allocation supports 1–6 channels. BufferSource preserves that layout up
  to the six-channel frame limit. Standard mono, stereo, quad and 5.1 speaker matrices
  are supported; nonstandard counts use the documented discrete fallback.
- Convolver IR accepts exactly 1, 2 or 4 channels at the context sample rate. All valid
  mono/stereo input combinations and the four-channel matrix are implemented.
- IR length remains capped at 30 seconds. Four channels can require about 5.76 million
  raw coefficients at the cap, before FFT tables and queued spectra. A graph-wide memory
  budget remains open production work.
- AudioBuffer arrays above six channels, configurable multichannel destination,
  AudioWorklets, exact browser floating-point parity and realtime convolution scheduling
  remain open.

This stage makes no model call and adds no token percentage. It also makes no universal
speed claim: true-stereo convolution performs four logical convolution paths by design,
and throughput must be judged against a fixed long-IR workload.

Raw metrics, receipts and commands are in
[webaudio-true-stereo.json](webaudio-true-stereo.json). Reproduce with:

```sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_true_stereo_probe.py
```
