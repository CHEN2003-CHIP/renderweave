# Matched model edit-and-MP4 trials

Measured on the Windows x86-64 development machine with the authenticated Codex CLI and
two models, `deepseek-v4-pro` and `deepseek-flash`, Node 24.10.0, HyperFrames 0.10.81 and
FFmpeg/FFprobe 9.1 essentials with `libx264`. Both tools, browser and package caches were
warmed before the measured runs.

## Task and accounting

Each trial started from a fresh project with the same 160x100, 10 fps, one-second scene:
a card, an animated accent and a caption whose opacity follows a cubic-out curve. The
model changed the accent from orange to `#00c8ff`, then had to deliver a decodable
`result.mp4` containing ten frames. An independent runner used FFprobe and a full FFmpeg
decode to verify H.264, 160x100, 10/1 frame rate, ten frames and one-second duration.

- **RenderWeave arm:** Codex used the MCP `patch_scene` then `render_scene` tools. The
  scene renderer is Rust CPU and the encoder is `medium`, CRF 16. The MCP receipt returns
  frames, bytes and encode elapsed time.
- **HyperFrames arm:** Codex inspected and edited `index.html`, invoked the pinned
  `npx --no-install hyperframes render --quality looks --workers 1 --output result.mp4`
  CLI, and verified the output. HyperFrames used its cached pinned headless shell and
  hardware GPU capture. Its `looks` preset is also CRF 16.

Token usage comes from Codex `turn.completed.usage`. Total is input plus output; cached
input and reasoning output are subsets and are not added again. Wall time surrounds the
whole Codex child process and therefore includes model inference, tool calls, rendering,
encoding, tool output and retries. It excludes package installation, portable-tool
setup and human review. The encoder presets and rasterizers are not quality-identical,
so this is a practical workflow TCO comparison rather than a codec-only benchmark.

Three repetitions ran in alternating arm order. Codex used `danger-full-access` because
the Windows workspace sandbox cannot launch Chrome's GPU subprocess from inside the
sandbox; preliminary `workspace-write` attempts failed before producing video and are not
included in the results. Both arms used the same permission setting in the formal runs.

## Results

| Metric | RenderWeave MCP | HyperFrames CLI | Difference |
|---|---:|---:|---:|
| Successful decoded outputs | 3/3 | 3/3 | both stable |
| Total tokens | **44,748** | 91,787 | **-51.25%** |
| Output tokens | **393** | 1,055 | **-62.75%** |
| Uncached input tokens | **1,407** | 2,782 | **-49.42%** |
| Tool calls | **2** | 8 | **-75.0%** |
| End-to-end wall time | **15.0 s** | 30.6 s | **2.04x faster** |
| MP4 bytes | 3,155 | 3,228 | -2.26% |

All three RenderWeave runs produced the same MP4 SHA-256
`d00bc1dc4725576f04be724e0e3bb452023123ca8c1318408cb07c008269c3b2`.
All three HyperFrames runs produced
`bdfecf0818b6f2d62d088e375e2d9876db3057849996d866414c2809fcf15aa7`.

| Arm / trial | Total tokens | Output | Uncached | Tools | Wall | Bytes |
|---|---:|---:|---:|---:|---:|---:|
| RenderWeave 1 | 44,748 | 393 | 7,875 | 2 | 20,621 ms | 3,155 |
| RenderWeave 2 | 44,997 | 454 | 1,407 | 2 | 15,012 ms | 3,155 |
| RenderWeave 3 | 44,694 | 371 | 547 | 2 | 9,936 ms | 3,155 |
| HyperFrames 1 | 91,787 | 1,055 | 3,436 | 8 | 30,552 ms | 3,228 |
| HyperFrames 2 | 107,135 | 1,185 | 2,782 | 8 | 36,514 ms | 3,228 |
| HyperFrames 3 | 90,775 | 910 | 2,697 | 6 | 28,328 ms | 3,228 |

Decoding the first MP4 from each arm and comparing the ten frames with FFmpeg produced
SSIM All **0.996825** and average PSNR **46.41 dB**. Both outputs show the requested edit
and motion; the difference combines Rust rasterization versus Chrome capture and the two
encoder configurations.

## Cross-model replication

The same six formal trials were repeated with `deepseek-flash`, again alternating arm
order. All six produced the same decoded MP4 properties and the same per-arm hashes as the
`deepseek-v4-pro` runs.

| Metric | RenderWeave MCP | HyperFrames CLI | Difference |
|---|---:|---:|---:|
| Successful decoded outputs | 3/3 | 3/3 | both stable |
| Total tokens | **59,564** | 91,519 | **-34.92%** |
| Output tokens | **506** | 1,031 | **-50.92%** |
| Uncached input tokens | **2,116** | 2,808 | **-24.64%** |
| Tool calls | **2** | 5 | **-60.0%** |
| End-to-end wall time | **7.7 s** | 20.1 s | **2.61x faster** |

The total-token, output-token, uncached-input and wall-time benefits therefore reproduce
across both tested models. Absolute totals differ because model input caching and tool
plans differ.

## Larger source and atomic two-change task

A second matched workload kept the 160x100, 10 fps, one-second video boundary while
expanding the source to 27 nodes: card, accent, caption and 24 translucent color-gradient
tiles. The native Scene is 6,821 bytes; its visually aligned HyperFrames document is
7,122 bytes, compared with 963 bytes for the small-arm HyperFrames document. The model
made two changes atomically: accent fill to `[0,200,255,255]` / `#00c8ff`, and card
opacity from 1 to 0.8. The 24 tiles, card geometry, caption and GSAP timing had to remain
intact. RenderWeave used `patch_nodes` then `render_scene`; HyperFrames edited the larger
document and rendered through its CLI. The independent validator checked decoded H.264
properties and all 24 tile IDs/rules.

| Model / metric | RenderWeave MCP | HyperFrames CLI | Difference |
|---|---:|---:|---:|
| `deepseek-v4-pro` total tokens | **44,873** | 105,527 | **-57.48%** |
| Output tokens | **396** | 1,690 | **-76.57%** |
| Uncached input | **863** | 5,364 | **-83.91%** |
| Tool calls | **2** | 8 | **-75.0%** |
| Wall time | **16.9 s** | 44.7 s | **2.64x faster** |
| `deepseek-flash` total tokens | **60,293** | 161,699 | **-62.71%** |
| Output tokens | **670** | 1,705 | **-60.70%** |
| Uncached input | **1,904** | 5,846 | **-67.43%** |
| Tool calls | **2** | 8 | **-75.0%** |
| Wall time | **8.9 s** | 26.4 s | **2.98x faster** |

Both models completed 3/3 tasks on each arm. RenderWeave produced the same MP4 SHA-256
`568da923f146dae7c10a66f4468950dccd4ddb351008a3cd8becc8837a0434c0` in all six runs;
HyperFrames produced
`4f6d48521c79d0d50933d6c952b6a8762b10f48843f84faa6c3a0b5bf154345b` in all six.
MP4 sizes were 4,546 and 4,683 bytes respectively. Decoding the paired pro outputs gave
SSIM All **0.994440** and average PSNR **44.05 dB**; the remaining difference includes
rasterization, translucent tile compositing and encoder behavior.

The larger task includes one additional property edit, so small-to-large token changes
are descriptive rather than a controlled scaling curve. RenderWeave stayed near its
small-task total (44,748 -> 44,873 pro; 59,564 -> 60,293 flash). HyperFrames medians rose
from 91,787 -> 105,527 pro and 91,519 -> 161,699 flash. The flash HyperFrames runs were
121,964 / 229,623 / 161,699 total tokens and 26.4 / 46.6 / 24.9 s, so the median hides
large plan variance; all raw runs are retained.

## Boundary

This is the first matched evidence that the native edit-plus-MP4 path saves both total
model tokens and wall time against an actual HyperFrames render. It now covers a small
scene and a 27-node/two-edit source, three repetitions per arm and two tested models.
Both videos remain one-second, 160x100 and ten frames. The results do not establish
savings for multi-file projects, long or media-heavy compositions, other models or
quality-normalized codec output. Those composition and encoder-quality boundaries remain
next gates.

Raw events, usage, hashes and probe metadata are retained in
[`codex-mp4-trials.json`](codex-mp4-trials.json) and
[`codex-mp4-trials-deepseek-flash.json`](codex-mp4-trials-deepseek-flash.json). Large-task
data are in [`codex-mp4-trials-large.json`](codex-mp4-trials-large.json) and
[`codex-mp4-trials-large-deepseek-flash.json`](codex-mp4-trials-large-deepseek-flash.json).
The
portable FFmpeg archive used here
had SHA-256 `B9BBBB3ACECE000CBEEC994F856649354E52C773807841E78908374B24D658FD`.

```powershell
$ffmpeg = (Resolve-Path 'target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe').Path
node scripts/codex-mp4-trial.mjs `
  --repetitions 3 --arms mcp_mp4,hyperframes_mp4 --model deepseek-v4-pro `
  --sandbox danger-full-access --timeout-ms 180000 --ffmpeg $ffmpeg `
  --out-dir target/bench/codex-mp4-trials/formal
```
