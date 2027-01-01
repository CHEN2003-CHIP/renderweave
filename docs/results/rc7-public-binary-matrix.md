# Published v0.1.0-rc.7 binary: 640p/720p/1080p matrix

The Windows x86_64 archive downloaded from the public `v0.1.0-rc.7` GitHub
prerelease was extracted and used unchanged for three complete media-rich
comparisons. The measured executable SHA-256 was
`739426543b1e77fa7e5ff0203539b3f715fc7fd4801db62dcba3fa6f94f818c8`.

Each row used three alternating fresh-process pairs, one CPU worker, 24 fps, 36 frames,
medium libx264, CRF 18 and stereo AAC. Every output fully decoded, each arm had one
stable SHA-256, and all completion, determinism, SSIM, PSNR, speed and size gates
passed.

| Output | RenderWeave wall | HyperFrames wall | Speedup / reduction | Bytes vs HyperFrames | SSIM | RGB PSNR |
|---|---:|---:|---:|---:|---:|---:|
| 640x360 | **821 ms** | 7,982 ms | **9.7223x / 89.71%** | **16.87% smaller** | 0.964495 | **25.0877 dB** |
| 1280x720 | **1,412 ms** | 8,241 ms | **5.8364x / 82.87%** | **20.29% smaller** | **0.979192** | **28.2339 dB** |
| 1920x1080 | **1,966 ms** | 9,376 ms | **4.7691x / 79.03%** | **15.80% smaller** | **0.982101** | **29.4738 dB** |

## Quality details

| Output | Renderer receipt median | MAE | Channels above 16 | Per-frame PSNR |
|---|---:|---:|---:|---:|
| 640x360 | 707 ms | 4.315529 | 4.2795% | 24.7058-26.3214 dB |
| 1280x720 | 1,291 ms | 3.109355 | 2.7141% | 27.7983-29.3200 dB |
| 1920x1080 | 1,857 ms | 2.746121 | 2.2196% | 28.9954-30.7455 dB |

Relative to the earlier checked-in measurements, the released binary improved the
larger error metrics:

- 640x360: PSNR 24.8210 to **25.0877 dB**, MAE -2.83%, bytes -0.61%; SSIM changed
  from 0.964672 to 0.964495, a small negative movement that is retained.
- 1280x720: PSNR 26.3789 to **28.2339 dB**, SSIM 0.970852 to **0.979192**, MAE
  -10.82%, bytes -2.14%.
- 1920x1080: SSIM **0.982101**, PSNR **29.4738 dB**, MAE **2.746121**, 15.80%
  smaller than the paired HyperFrames output.

Cross-product wall ratios include HyperFrames batch variability and are observed
product results, not isolated feature attribution. Controlled binary A/B evidence for
individual sampler, color and geometry changes remains in their dedicated reports.

The measured raw data and artifact hashes are in
[640p](web-media-rich-benchmark.json), [720p](web-media-rich-720-benchmark.json) and
[1080p](web-media-rich-1080-benchmark.json). All three JSON files identify the same
published executable hash and `release_gate.passed: true`. No language model ran, so
token evidence is unchanged.
