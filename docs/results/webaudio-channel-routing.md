# Web Audio channel ports, splitter, merger and six-channel mixing

RenderWeave now exposes `createChannelSplitter()`, `createChannelMerger()`,
`ChannelSplitterNode` and `ChannelMergerNode`. Graph connections carry explicit output and
input port indices, so one node can fan out through independent outputs and a merger can
receive independent streams on separate inputs. The Rust renderer keeps those ports and
their channel layouts through the sample graph rather than emulating them in JavaScript.
The port behavior follows the W3C [AudioNode connection algorithm][connect] and
[channel mixing rules][mixing].

[connect]: https://www.w3.org/TR/webaudio-1.1/#AudioNode-methods
[mixing]: https://www.w3.org/TR/webaudio-1.1/#channel-up-mixing-and-down-mixing

## Channel model and mixing

An internal audio frame now holds up to six channels. Oscillator and ConstantSource
outputs are mono, a buffer output has one or two channels, StereoPanner and decoded media
outputs are stereo, and a merger output has exactly its declared number of inputs.
Gain, Delay and Biquad propagate the maximum incoming channel count using a monotone
fixed-point pass that also resolves multichannel feedback loops.

ChannelSplitter exposes each input channel as a separate mono output port so downstream
Gain nodes can implement a routing matrix. Its input is mixed with the specification's
explicit/discrete rule: mono or stereo channels occupy the first ports and remaining
ports are silent. ChannelMerger treats every input as a mono summing point, downmixing
each connected stream to mono before assigning it to the matching output channel.
Unconnected merger inputs remain silent in their position.

The renderer implements the W3C speaker up/downmix matrices for mono, stereo, quad and
5.1, including stereo-to-mono averaging, aggregate mono downmix, quad-to-stereo and the
5.1 center/surround coefficients. LFE does not contribute to the stereo downmix.
Counts three and five are accepted by the factories; the specification does not define
speaker matrices for them, so speaker conversion on those nonstandard layouts falls
back to discrete copy/truncation. The final AudioDestination output remains stereo.

## Measured release result

The 160x90, 10 fps, 24-frame fixture has no input audio files. It renders two stages:

1. A stereo buffer contains 660 Hz at 0.4 on its left and 1320 Hz at 0.2 on its right.
   The default six-output splitter sends port 1 through Gain 0.8 to merger input 0 and
   port 0 through Gain 0.5 to merger input 1, swapping and re-scaling the channels.
2. Six mono oscillators enter ports 0 through 5 of a six-input merger at amplitude 0.2:
   front left 220, front right 330, center 440, LFE 550, surround left 660 and surround
   right 880 Hz. The six-channel merger feeds the stereo destination directly.

FFmpeg decoded the final 2.4-second H.264/stereo-AAC artifact into 115,200 frames before
measuring each tone separately.

| Check | Expected amplitude | Decoded left | Decoded right |
|---|---:|---:|---:|
| Swapped matrix 660 Hz | left absent, right 0.200000 | 0.000000485 | 0.199948 |
| Swapped matrix 1320 Hz | left 0.160000, right absent | 0.159990 | 0.000000158 |
| Front left 220 Hz | left 0.200000 | 0.199902 | 0.000015 |
| Front right 330 Hz | right 0.200000 | 0.000010 | 0.199912 |
| Center 440 Hz | both `0.2 / sqrt(2) = 0.141421` | 0.141379 | 0.141424 |
| LFE 550 Hz | excluded from stereo | 0.000008 | 0.000004 |
| Surround left 660 Hz | left 0.141421 | 0.141395 | 0.000001 |
| Surround right 880 Hz | right 0.141421 | 0.000001 | 0.141349 |

All **20/20** checks pass. The results verify both distinct splitter output ports and
distinct merger input ports, because swapping the source tones changes which physical
output channel carries each frequency. The 5.1 stage verifies channel ordering, center
and surround coefficients and exclusion of LFE in encoded output.

Exact Rust PCM tests additionally cover a two-port matrix, stereo input downmixed to a
merger port, mono inputs routed to specific merger ports, six-channel data preserved
through Gain and Delay before stereo downmix, mono-to-5.1 upmix into the center channel,
out-of-range port rejection and filtered port disconnection. The 27 library tests and 61
headless integration tests pass. Existing release probes also retain their behavior:
17 graph, 14 buffer/effect, 9 media-source, 10 feedback-delay and 22 stereo-panner
checks.

Single- and two-worker MP4 files are byte-identical, with SHA-256
`64d365396979e13e982ec5d0f4a5f1a08b85d4a82a9e1addcc76be1bcff8f825`.
The one-worker CLI receipt took 477 ms, the two-worker receipt 291 ms, and the measured
one-worker run including process start took 579 ms. This is one small fixture, not a
controlled parallel-speedup result.

## Supported slice and limits

- `connect(destination, output, input)` validates both port indices. Duplicate termini
  are idempotent; out-of-range ports are rejected. `disconnect` supports all outgoing
  edges, a destination, an output and destination, or a specific destination input.
- Splitter and merger counts support 1 through 6 channels, including the API default of
  6. The Web Audio specification requires implementations to support up to 32; counts
  above 6 remain open and are rejected rather than silently truncated.
- `numberOfInputs` and `numberOfOutputs` are exposed on the two new wrappers. The
  options-object constructors and configurable `channelCount`/mixing-mode properties are
  not implemented yet.
- Internal frames have six fixed channel slots. This preserves correct layouts but can
  increase Delay history memory relative to the previous stereo-only representation;
  multi-channel delay storage budgeting remains production work.
- AudioWorklets, convolver/dynamics nodes, PannerNode/HRTF and browser-identical render
  quanta remain open.

This stage adds no model call and therefore no new token percentage. It also makes no
general performance claim: the new capability is routed multichannel fidelity, and any
speed benefit must be measured separately against a fixed workload.

Raw measurements, receipts and commands are in
[webaudio-channel-routing.json](webaudio-channel-routing.json). Reproduce with:

```sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_channel_routing_probe.py
```
