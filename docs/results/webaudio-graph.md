# Deterministic offline Web Audio graph rendering

RenderWeave now executes a bounded Web Audio graph entirely in Rust. QuickJS exposes
AudioContext, AudioParam, AudioNode, OscillatorNode, GainNode and ConstantSourceNode;
all graph state, connections, source phase and parameter automation live in Rust.
During audio preflight the graph currentTime advances with the output frame clock, so
nodes created inside __rw_set_time receive the correct default start time.

The renderer topologically orders the directed graph, rejects connections that create a
cycle, evaluates AudioParam schedules at 48 kHz and writes interleaved stereo PCM. That
PCM becomes a deterministic WAV input to the existing mixer, where it is combined with
ordinary HTML audio and optional external --audio before AAC encoding. Temporary graph
and mixed WAVs are removed after success or failure.

## Measured pure-graph output

The release fixture contains no audio files and no HTML audio tags. A single script
creates the complete graph. The 160x90, 10 fps, 21-frame render produced exact
2.1-second H.264 video and stereo 48 kHz AAC with 100,800 decoded sample frames.

| Signal | Contract | Decoded stereo average |
|---|---|---|
| Sine initial gain | 440 Hz, gain 0.1 | **0.099897** |
| Linear gain plateau | 440 Hz, ramp to gain 0.3 at 0.45 s | **0.300008** |
| Exponential frequency ramp endpoint | 660 Hz to 1320 Hz, gain 0.2 | 1320 Hz **0.199951** |
| Exponential gain target | 1320 Hz, target 0.05 | late window **0.052642** |
| Square fundamental | 220 Hz, gain 0.1 | 220 Hz **0.127183**; third harmonic 660 Hz **0.042400** |
| Sawtooth fundamental | 330 Hz, gain 0.1 | 330 Hz **0.063738**; second harmonic 660 Hz **0.031740** |
| Triangle fundamental | 550 Hz, gain 0.1 | 550 Hz **0.081092**; third harmonic 1650 Hz **0.008990** |
| ConstantSource | DC 0.1 created from the 1.9 s hook | RMS **0.099970** |

The expected square, sawtooth and triangle fundamental/harmonic amplitudes follow their
Fourier series and confirm that the measured values are different waveform families,
not renamed sine sources. All **17/17** checks pass, including no remaining .rw-*
temporary files. The one- and two-worker outputs have identical SHA-256:
2a0eb2aed77aaa4c8c6244234ddaef0d8215dd488c9785d9194728e92168769a.
The one-worker CLI receipt took 207 ms and two-worker 208 ms; these short timings are
not a parallel-speedup claim.

The ConstantSource is deliberately created only when the hook reaches 1.9 s and calls
start() without an explicit time. Its DC appears only in the last 0.2 s, proving that
the preflight context clock, not a hard-coded zero, supplies default scheduling time.

## HTML and graph coexistence

A second render adds a local 990 Hz mono HTML audio element with data-volume 0.5 to the
same graph. In the initial window the stereo average measures 440 Hz **0.099864** from
Web Audio and 990 Hz **0.070767** from HTML. During the square window it measures 220 Hz
**0.127206** and 990 Hz **0.070714** together.

The HTML bed is mono; FFmpeg's existing equal-power mono-to-stereo upmix places 0.070711
in each channel for a nominal 0.1 full-power signal. Averaging decoded stereo channels
therefore reports 0.0707, while total acoustic power is conserved. This also explains
why older mono probes using FFmpeg -ac 1 measured a √2 higher per-channel value.

## Supported graph slice

- AudioContext with 48 kHz sampleRate and deterministic currentTime.
- OscillatorNode sine/square/sawtooth/triangle, frequency AudioParam, start and stop.
- GainNode gain AudioParam and fan-out/fan-in connections before rendering.
- ConstantSourceNode offset AudioParam, start and stop.
- DestinationNode and cycle-rejecting connect/disconnect.
- AudioParam value, setValueAtTime, linearRampToValueAtTime,
  exponentialRampToValueAtTime, setTargetAtTime, cancelScheduledValues and
  cancelAndHoldAtTime.
- Rendering into the same mix as static/dynamic HTML audio and external --audio.

The oscillator generators are intentionally simple non-band-limited waveforms; high
fundamental frequencies can alias and are not claimed to match Chromium's WAVetable
anti-aliasing. Only one context per document is supported. The graph is snapshot after
preflight, so scheduling and sources created inside hooks work, but disconnect/reconnect
history, MediaElementAudioSourceNode, convolution, compression, panners, channel
splitters/mergers, OfflineAudioContext, AudioWorklet, connected AudioParams and full
suspend/close gating remain open. The later
[buffer/effect report](webaudio-buffers-effects.md) adds bounded AudioBufferSource,
non-feedback Delay and lowpass/highpass/bandpass/notch/allpass Biquad slices.
[Media-source routing](webaudio-media-source.md) adds the verified local HTML audio
source path.

The existing declarative, initialization-time runtime-audio and frame-sampled
automation probes all pass unchanged. This stage makes no language-model call or new
token claim. Raw spectra, receipts, checks and commands are in
[webaudio-graph.json](webaudio-graph.json). Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_graph_probe.py
~~~
