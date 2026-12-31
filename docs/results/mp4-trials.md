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

## Boundary

This is the first matched evidence that the native edit-plus-MP4 path saves both total
model tokens and wall time against an actual HyperFrames render. It is one small scene,
three repetitions per model and two tested models. It does not establish savings for
multi-file projects, long or media-heavy compositions, other models or quality-normalized
codec output. The earlier large-scene results cover editing separately. Larger and more
complex compositions and encoder-quality normalization remain next gates.

Raw events, usage, hashes and probe metadata are retained in
[`codex-mp4-trials.json`](codex-mp4-trials.json) and
[`codex-mp4-trials-deepseek-flash.json`](codex-mp4-trials-deepseek-flash.json). The
portable FFmpeg archive used here
had SHA-256 `B9BBBB3ACECE000CBEEC994F856649354E52C773807841E78908374B24D658FD`.

```powershell
$ffmpeg = (Resolve-Path 'target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe').Path
node scripts/codex-mp4-trial.mjs `
  --repetitions 3 --arms mcp_mp4,hyperframes_mp4 --model deepseek-v4-pro `
  --sandbox danger-full-access --timeout-ms 180000 --ffmpeg $ffmpeg `
  --out-dir target/bench/codex-mp4-trials/formal
```
