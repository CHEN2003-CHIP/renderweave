# Web Audio node channel-layout configuration

`AudioNode.channelCount`, `channelCountMode` and `channelInterpretation` are now stored
in the Rust Web Audio graph and forwarded through QuickJS. Changes affect channel-count
calculation and the per-connection up/downmix used during rendering; they are not
JavaScript-only metadata.

## Layout resolution

Each node carries its channel layout configuration alongside its typed DSP state.
Defaults follow the node contract: Gain, Delay and Biquad use count 2, `max` and
`speakers`; StereoPanner uses count 2, `clamped-max` and `speakers`; Splitter uses its
output count, `explicit` and `discrete`; Merger uses count 1, `explicit` and
`speakers`. The final AudioDestination is fixed to stereo and `explicit`; its default
interpretation is `speakers` and can be changed to `discrete` in this offline renderer.

For Gain, Delay and Biquad, the renderer first finds the maximum channel count across
connected outputs, then computes the target count:

- `max` uses the maximum input count and ignores `channelCount`.
- `clamped-max` caps that maximum at `channelCount`.
- `explicit` uses `channelCount` regardless of the input maximum.

Each connection is then mixed to that target with either `speakers` matrices or
`discrete` copy/truncate rules. StereoPanner uses the same configuration to decide
whether its input is mono or stereo before applying equal-power panning. ChannelMerger
uses its interpretation when each input is reduced to mono. The Destination uses its
interpretation when incoming channels are converted to final stereo.

The JavaScript wrapper exposes the three read/write properties with specification
values. Invalid types or enum values throw `TypeError`; attempts to change constrained
properties on Splitter, Merger, StereoPanner or Destination throw an error named
`InvalidStateError`. Setting a constrained property to its existing value is accepted.

## Measured release result

The 160x90, 10 fps, 23-frame fixture uses the same 48 kHz stereo buffer three times:
left contains 660 Hz at 0.4 and right contains 1320 Hz at 0.2. Each copy feeds one Gain
configuration before the destination. FFmpeg decoded the final H.264/stereo-AAC into
110,400 sample frames before measuring the four possible tones on each side.

| Configuration | Left 660 Hz | Left 1320 Hz | Right 660 Hz | Right 1320 Hz |
|---|---:|---:|---:|---:|
| `max`, count 1 | 0.399973 | 0.000000370 | 0.000000558 | 0.199982 |
| `clamped-max`, count 1, speakers | 0.199979 | 0.099980 | 0.199979 | 0.099980 |
| `explicit`, count 1, discrete | 0.399968 | 0.000000215 | 0.399968 | 0.000000215 |

In the first case, `max` correctly ignores the stored count of 1 and preserves the two
independent stereo tones. In the second, the stereo source is averaged to mono
(`0.4/2 = 0.2` and `0.2/2 = 0.1`) and that mono signal is upmixed to both destination
channels. In the third, discrete mono conversion keeps only the first input channel,
so both sides contain 0.4 at 660 Hz and reject the right-channel 1320 Hz tone. All
**16/16** checks pass.

Exact Rust PCM cases additionally verify every default and constraint, all three
counting modes on Gain, speaker averaging versus discrete selection, explicit stereo
override, StereoPanner mono/stereo branch selection under clamped-max and explicit
layouts, Merger input interpretation, and Destination quad-to-stereo versus discrete
truncation. The 30 library tests and 61 headless integration tests pass. Existing
release probes pass with 17 graph, 14 buffer/effect, 9 media-source, 10 feedback-delay,
22 stereo-panner and 20 channel-routing checks.

Single- and two-worker MP4 files are byte-identical, with SHA-256
`39ce6e7f194c8f97a003180bf81077bb29411deaa7cd7921b2076fb47125d314`.
The one-worker CLI receipt took 416 ms, the two-worker receipt 233 ms, and the measured
one-worker run including process start took 520 ms. This small fixture is not a
controlled parallel-speedup result.

## Supported slice and limits

- Configurable counts are 1 through 6. The Web Audio specification requires support up
  to 32; counts above six remain open and are rejected.
- Gain, Delay and Biquad honor all three modes and both interpretations. StereoPanner
  supports `clamped-max` and `explicit` with a maximum count of 2, while `max` remains
  constrained as required. Splitter and Merger constraints are enforced.
- The final Destination count and counting mode are fixed to stereo/`explicit`; its
  `speakers`/`discrete` interpretation remains configurable and verified. Configuring a
  different hardware destination channel count remains open.
- Source nodes retain their layout fields but have no audio input on which those fields
  could act. Options-object constructors remain separate from these property setters.
- AudioWorklets, list-valued `connect()` overloads, AudioParam modulation of parameters,
  convolution/dynamics nodes, PannerNode/HRTF and multichannel Delay memory budgeting
  remain open.

This stage makes no model call and adds no token percentage. It also makes no generic
performance claim: layout configuration removes a compatibility limitation, while any
speed statement must come from a fixed benchmark separately.

Raw metrics, receipts and commands are in
[webaudio-node-layout.json](webaudio-node-layout.json). Reproduce with:

```sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_node_layout_probe.py
```
