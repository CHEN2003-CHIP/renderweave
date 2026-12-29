# HyperFrames same-fixture baseline

Measured 2026-12-29 on the Windows x86-64 machine used for RenderWeave's reference
benchmark. This is a small startup-sensitive fixture, not a general throughput claim.

## Shared workload

- Output: 160x100, 10 fps, 1 second, 10 frames, H.264 MP4.
- Scene: dark background, 120x70 card, 40x20 orange accent.
- Motion: accent translates from `x=-8` to `x=36` with linear timing over one second.
- HyperFrames: 0.10.81, blank project edited only under ignored `target/`, GSAP timeline,
  one worker, draft quality, cached Chrome, hardware GPU.
- RenderWeave: current release CLI, `import-html` followed by `encode --preset medium
  --crf 18`; FFmpeg 9.1. NPM/FFmpeg caches were present for both.

The visual scene and motion match, but authoring systems and encoder quality presets are
not identical. This is a practical same-size workflow comparison, not a quality-normalized
codec benchmark.

## Results

| Metric | HyperFrames 0.10.81 | RenderWeave |
|---|---:|---:|
| Process-to-process wall time | 6,329 ms | **685 ms** |
| Renderer self-reported time | 3.4 s | 71 ms encode |
| MP4 bytes | 4,138 | 2,519 |
| ffprobe | h264,160x100,10/1,10 | h264,160x100,10/1,10 |

RenderWeave's wall time surrounds two processes (`import-html`, then `encode`). The
HyperFrames wall time surrounds npm CLI startup, a cached-Chrome render and exit. The
6,329 / 685 ms ratio is 9.24x on this fixture. HyperFrames reported compile 0.0 s, setup
0.7 s, capture 2.3 s and encode-during-capture 2.3 s; its 3.4 s renderer time excludes
part of process startup, so wall time is the primary comparison.

HyperFrames output SHA-256:
`F61884A386C661D7E649FA3B1B8AA7593576A3F6A73C8ADDD010CD35DC9744D9`

RenderWeave output SHA-256:
`EB2890026E850596DE24A6EACFEBF6F97D1504477CF0A76AFEC12E29CA79B41F`

The small clip magnifies Node/npm/Chromium startup costs; longer compositions, video
layers, complex CSS and GPU effects are expected to narrow this ratio. Repeated trials,
matched visual/codec quality metrics and larger fixtures remain required before broad
claims.
