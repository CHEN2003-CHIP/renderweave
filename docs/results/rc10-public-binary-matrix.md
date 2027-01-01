# Published v0.1.0-rc.10 binary: 640p/720p/1080p matrix

The Windows x86_64 archive downloaded from the public `v0.1.0-rc.10` prerelease was
extracted and used unchanged for the three media-rich complete-delivery corpora. Its
executable SHA-256 is
`31f33e163207dae98f4a244e9547917c03f4fe35e04b7f6841fd6c559109595a`.

Each row ran three alternating fresh-process pairs with one CPU worker, 24 fps, 36
frames, medium libx264, CRF 18 and stereo AAC. Every output fully decoded, each arm had
one stable SHA-256, and every completion, determinism, SSIM, PSNR, speed and size gate
passed.

| Output | RenderWeave wall | HyperFrames wall | Speedup / reduction | Bytes vs HyperFrames | SSIM | RGB PSNR |
|---|---:|---:|---:|---:|---:|---:|
| 640x360 | **1,099 ms** | 9,083 ms | **8.2648x / 87.90%** | **16.87% smaller** | 0.964495 | **25.0877 dB** |
| 1280x720 | **1,578 ms** | 9,338 ms | **5.9176x / 83.10%** | **20.29% smaller** | **0.979192** | **28.2339 dB** |
| 1920x1080 | **2,252 ms** | 10,855 ms | **4.8202x / 79.25%** | **15.80% smaller** | **0.982101** | **29.4738 dB** |

Renderer receipt medians were **974 / 1,459 / 2,139 ms**. All visual and byte outputs
are identical to the RC7 published-binary matrix: SSIM, PSNR, MAE, per-frame values,
output bytes and encoded hashes are unchanged. This confirms the import-map/integrity
and font changes did not regress media rendering or encoding.

Wall ratios vary with host load and HyperFrames scheduling. They are observed
product-level results; controlled feature attribution remains in the sampler, color,
geometry and fractional-fit A/B reports.

Raw data are in [640p](web-media-rich-benchmark.json),
[720p](web-media-rich-720-benchmark.json) and
[1080p](web-media-rich-1080-benchmark.json). Each file names the same published RC10
executable and reports `release_gate.passed: true`. No language model ran and token
evidence is unchanged.
