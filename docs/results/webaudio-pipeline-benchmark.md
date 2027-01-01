# Complete Web Audio pipeline benchmark

This benchmark measures the complete Rust Web Audio stack inside a fixed video
composition, then checks whether the same source can produce a comparable deliverable
through HyperFrames 0.10.81 and its pinned Chrome headless shell. It is a fixture result,
not a universal browser-performance estimate.

## Fixed workload

The [fixture](../../fixtures/web/webaudio-rich/index.html) is a 640×360, 24 fps,
3-second composition with 72 frames, GSAP/Canvas motion and one continuous Web Audio
graph. There are no input audio files. The graph contains:

- 220 Hz and 330 Hz sine oscillators merged into stereo;
- a synthesized stereo 9,600-frame impulse response and normalized-disabled FFT
  convolution;
- DynamicsCompressor with threshold -18 dB, knee 12 dB, ratio 4, 5 ms attack and 120 ms
  release;
- a 129-point `tanh(2.2*x)` WaveShaper curve with 4× oversampling;
- a 3 Hz LFO fanning into both StereoPanner.pan and master Gain.gain modulation.

The graph feeds the AAC encoder, while the same document drives GSAP and Canvas Web
visuals for the video encoder. H.264 used `libx264`, CRF 18, preset `medium`; audio was
stereo AAC at 48 kHz. Every run used a fresh output directory and reported no artifact
cache hits.

## Measured results

Five alternated runs were executed on Windows x64, AMD Ryzen 7 7735H, 16 logical CPUs,
16 GB RAM, FFmpeg 9.1, RenderWeave 0.1.0, Node 24.10.0 and HyperFrames 0.10.81. One
RenderWeave arm used two workers with otherwise identical settings.

| Arm | Complete delivery | Video valid | Audio present | Median wall | Range | Median bytes |
|---|---:|---:|---:|---:|---:|---:|
| RenderWeave, 1 worker | 5/5 | 5/5 | 5/5 | **2,933 ms** | 2,894–2,959 ms | 246,783 |
| RenderWeave, 2 workers | 5/5 | 5/5 | 5/5 | **1,493 ms** | 1,452–1,517 ms | 246,783 |
| HyperFrames 0.10.81 | 0/5 | 5/5 | **0/5** | 8,727 ms | 7,353–15,367 ms | 45,069 |

RenderWeave's decoded audio contained 144,000 stereo frames, mixed RMS **0.202177**,
left/right RMS **0.258315 / 0.249217**, and peak **0.726472**. Its one-worker output was
byte-identical across all five runs, SHA-256
`5dd9f72b300482f47fde0d606106335d16b1da8d78bca7a492716b51f23296c2`.

HyperFrames returned exit code zero and produced valid 72-frame H.264 video in every
run, but FFprobe found no audio stream in any of the five outputs. The recorded failure
is `missing_audio_stream`; RenderWeave's FFmpeg decode included both video and audio.
Therefore the same-source wall comparison is **not an equivalent-deliverable speedup**:

- RenderWeave / HyperFrames median wall ratio: **2.975×**, or **66.39% less wall time**.
- Using the RenderWeave CLI receipt instead of process wall: **3.092×**.
- RenderWeave delivered complete video+audio 5/5; HyperFrames delivered complete
  video+audio 0/5.
- First-pair video SSIM was **0.739913**. These visuals are not quality-equivalent, so
  this benchmark makes no Chrome-quality-adjusted speed claim.

## Verified parallel benefit

The worker comparison holds the binary, fixture, codec, CRF, frame count and source
identical and changes only `--workers 1` to `--workers 2`. All ten deliverables had the
same SHA-256.

| Metric | One worker | Two workers | Result |
|---|---:|---:|---:|
| Median process wall | 2,933 ms | 1,493 ms | **1.965×**, 49.10% less wall |
| Median RenderWeave receipt | 2,822 ms | 1,388 ms | **2.033×** |
| Output bytes / SHA-256 | 246,783 / identical | 246,783 / identical | Byte-equivalent |

This is a measured, controlled performance benefit for this 3-second complete
composition. It is consistent with the earlier paired media-rich result but is a
separate workload and is not extrapolated to arbitrary pages or worker counts.

## Correctness, regression and token boundary

Both arms consumed the same fixture hash
`12d0e5e5872a0c66961a690dd8a9e66ec1e8c77feb3effa740053d93e3710188`
and the same GSAP file. HyperFrames produced H.264 video, proving the composition loaded
and reached its encoder; the absent audio was specifically the WebAudio delivery gap.
This does not prove that every HyperFrames/WebAudio integration is impossible, only that
the pinned configuration failed to deliver audio for this fixture in all five runs.

No language model was invoked. This stage adds **no new token percentage**: the measured
token reductions from separate structured-edit and small model trials remain unchanged.
No source-authoring or model-output token advantage is inferred from rendering speed.

Raw runs, commands, receipts, hashes, environment and summary are in
[webaudio-pipeline-benchmark.json](webaudio-pipeline-benchmark.json). Reproduce with:

```sh
cargo build --release -p renderweave-cli --bin rweave
node scripts/webaudio_pipeline_benchmark.mjs --repetitions 5
```
