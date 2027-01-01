# Web Audio buffers, delay lines and biquad filters

The offline Rust Web Audio engine now includes AudioBuffer/AudioBufferSourceNode,
DelayNode and BiquadFilterNode. JavaScript fills channels through getChannelData or the
copyFromChannel/copyToChannel helpers; at start(time), RenderWeave uploads the final
floating-point channels to the Rust graph. Buffer playback uses linear interpolation at
fractional source positions, independent stereo channels, playbackRate AudioParam,
start/stop, offset, duration and looping fields.

DelayNode allocates a bounded stereo history and reads fractional positions controlled
by its delayTime AudioParam. BiquadFilterNode implements RBJ coefficients for lowpass,
highpass, bandpass, notch and allpass with frequency, Q and detune AudioParams evaluated
at every sample. The graph still rejects cycles, so feedback delay loops are outside
this slice.

## Measured release result

The 160x90, 10 fps, 26-frame fixture creates all audio in JavaScript and writes no input
audio files. Its output is exact 2.6-second H.264 video and stereo 48 kHz AAC with
124,800 decoded sample frames.

| Test | Contract | Measured result |
|---|---|---|
| Stereo AudioBuffer left | 528 Hz at 1.25x playbackRate becomes 660 Hz | 660 Hz **0.199921**, residual 528 Hz 0.002554 |
| Stereo AudioBuffer right | 800 Hz at 1.25x becomes 1000 Hz | 1000 Hz **0.099835**, residual 800 Hz 0.000004 |
| Delay pre-arrival | 0.2 s delay on a source beginning at 0.4 s | RMS **0** during 0.45–0.58 s |
| Delay arrived signal | 440 Hz with gain 0.2 | **0.199979** during 0.64–0.84 s |
| Lowpass cutoff 1 kHz at 400 Hz | passband | **0.197507** from nominal 0.2 |
| Lowpass at 4000 Hz | stopband | **0.011951** |
| Highpass cutoff 1 kHz at 400 Hz | expected second-order attenuation to 0.0316 | **0.031517** |
| Highpass at 4000 Hz | passband | **0.199417** |

All **14/14** checks passed. The 400 Hz highpass value is intentionally retained rather
than rounded to zero: for Q=0.707 its theoretical gain is about 0.158, giving 0.0316
from the nominal 0.2 input. The lowpass/highpass asymmetry confirms the two filters use
their corresponding coefficients.

Single- and two-worker files have identical SHA-256:
813b9086a691289d3cb5060a44dae6602fc7a2f189b06ebe19cae4d7530ca947.
The one-worker CLI receipt took 271 ms and two-worker 276 ms; these startup-heavy
numbers are not a parallel-speedup claim.

## Regression and cache boundary

The preceding 17-check oscillator/gain/ConstantSource graph probe still passes,
including coexisting Web Audio and local HTML audio. The declarative, initialization-time
runtime-audio and frame-sampled automation probes also pass unchanged. Buffer samples
and graph parameters are derived entirely from already-hashed page/script sources; the
canonical encoded-artifact key additionally includes the synthesized mixed audio bytes.

## Supported slice and limits

- AudioBuffer accepts one or two channels, 1000–384000 Hz source rate and at most
  28.8 million frames per channel, with bounded graph memory.
- Buffer playback uploads channel contents when start is called. Mutating a JavaScript
  buffer after start is not observed.
- Delay supports fractional delay, AudioParam schedules and fixed maximum history.
  Graph cycles remain disabled, so feedback delays and resonant loops are not claimed.
- Biquad implements lowpass, highpass, bandpass, notch and allpass coefficients with
  dynamic frequency/Q/detune. getFrequencyResponse, peaking/shelf filters, oversampling
  and browser-identical coefficient edge cases remain open.
- Worklets, convolution, panners, channel splitters/mergers and band-limited
  oscillator parity remain open. The later
  [media-source report](webaudio-media-source.md) adds a verified local HTML audio
  routing slice.

This stage adds no model call, token percentage or universal performance claim. Raw
metrics, receipts and commands are in
[webaudio-buffers-effects.json](webaudio-buffers-effects.json). Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/webaudio_buffers_effects_probe.py
~~~
