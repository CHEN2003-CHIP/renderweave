# Web Audio feedback through DelayNode recurrence boundaries

The Rust offline Web Audio renderer now evaluates feedback loops that cross a
`DelayNode`. A connection is accepted only when every cycle it would create contains a
delay. A loop built from gains or other combinational nodes remains an algebraic cycle
and is still rejected by `AudioNode.connect()`.

## Evaluation model

For each rendered sample, a DelayNode on a cycle is treated as a recurrence boundary.
Its output is read from previously stored input samples before the rest of the graph is
evaluated. The remaining nodes are topologically ordered after incoming dependencies of
those boundary delays are removed from the scheduling graph. Finally, the renderer sums
each boundary delay's current inputs and stores that sample for a later output.

This makes feedback deterministic without recursion. A delay in a cycle has a minimum
latency of one sample even when its requested `delayTime` is zero. Delays outside a cycle
retain their previous behavior, including zero-latency passthrough and fractional
interpolation. Delay history remains bounded by the declared maximum, with the existing
60-second ceiling.

The unit contract includes a cycle with two delays. The encoded release measurement below
is deliberately narrower: one 120 ms delay with a 0.5 GainNode return path, plus a
zero-requested-time delay self-loop in the same graph. No AudioWorklet, nonlinear
saturation node or Web Audio render-quantum conformance claim is made.

## Measured release result

The pure-script 160x90, 10 fps, 11-frame fixture has no input audio files. It creates a
20 ms Hann-shaped pulse in an `AudioBuffer`, feeds a `DelayNode`, returns its output
through a GainNode of 0.5, and writes the delay output to the destination. The release
renderer produced 1.1 seconds of H.264 video and 48 kHz stereo AAC. FFmpeg decoded 52,800
sample frames before the following energy measurements.

| Delayed pulse | Decoded RMS | Ratio to previous echo |
|---|---:|---:|
| 1, first echo at 120 ms | 0.399930 | — |
| 2 | 0.200087 | 0.500305 |
| 3 | 0.100002 | 0.499791 |
| 4 | 0.050015 | 0.500145 |
| 5 | 0.024956 | 0.498974 |
| 6 | 0.012501 | 0.500915 |
| 7 | 0.006245 | 0.499532 |

The RMS before the first delayed arrival is exactly 0 in the decoded PCM. Each return
trip should halve amplitude because its gain is 0.5; all six measured ratios fall in
`[0.49897, 0.50092]` after AAC encoding and decoding. All **10/10** checks pass. The same
page also attempts a two-gain cycle; JavaScript observes the rejection and does not throw
the page guard.

The unit suite additionally observes exact PCM impulse echoes of `1.0, 0.5, 0.25, 0.125`
for a four-frame delay. A second cycle with two- and three-frame delays and gains 0.5 and
0.25 produces exact echoes of `1.0, 0.125, 0.015625` every five frames, confirming that
both delays act as history boundaries in one strongly connected loop. The tests confirm
that a requested zero delay in a self-cycle emits the impulse one frame later, and that
a new edge is rejected when even one return path avoids a delay. The 20 library tests
and 61 headless integration tests pass, as do the existing 17-check graph, 14-check
buffer/effect and 9-check media-source release probes.

The single- and two-worker MP4 files are byte-identical, with SHA-256
`3f5925495b5d9e179ee52f6a97ea0ff85255a0ff2884b4c93bff59cd8f944f25`.
The one-worker CLI receipt took 164 ms and the two-worker receipt 174 ms on this small
fixture; including process startup the measured one-worker run took 257 ms. These numbers
describe this fixture only and do not establish a parallel speedup or a performance gain
over another renderer.

## Boundary and evidence

This stage adds a verified feedback DSP primitive and increases compatibility with
interactive Web Audio effect graphs. It does not add a model call, so there is no new
token percentage to report. It also makes no universal performance claim: reading
recurrence boundaries before the schedule and committing their inputs afterward adds
work whose magnitude depends on graph size and must be measured separately.

Raw measurements, receipts and commands are in
[webaudio-feedback-delay.json](webaudio-feedback-delay.json). Reproduce with:

```sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_feedback_delay_probe.py
```
