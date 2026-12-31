# Real-model tool-use token trials

Measured on 2026-12-31 with the authenticated Codex CLI, explicit
`deepseek-v4-pro`, workspace-write sandbox and real filesystem/shell tools. This follows
the no-tool trials in [`token-trials.md`](token-trials.md) with a task that requires
agents to create files, call tools and verify a final artifact.

## Arms

Both arms must change the accent fill from `#ffb43c` to
`[0,200,255,255]` / `#00c8ff` and leave a complete result file.

| Arm | Workspace and required path |
|---|---|
| `native_patch` | `scene.json` plus release `rweave.exe`. Agent creates `patch.json`, runs `rweave patch --scene scene.json --patch patch.json --output result.scene.json`, and verifies it. Original scene must remain byte-identical. |
| `hyperframes` | HyperFrames 0.10.81 baseline `index.html`. Agent edits the project with tools and leaves the complete document as `result.html`. |

Outputs were parsed and checked for the exact fill, retained scene fields or retained
HyperFrames timing/GSAP structure. Runs alternated arm order. All six measured runs
completed successfully: 3/3 in each arm. Raw per-run usage is in
[`codex-tool-trials.json`](codex-tool-trials.json).

## Results

`total_tokens = input_tokens + output_tokens` from `turn.completed.usage`. Cached input
and reasoning output are reported subsets and are not added twice. Tool calls count
completed `command_execution`, `file_change`, `mcp_tool_call` and `web_search` items.

| Three-trial median | Native `rweave patch` | HyperFrames source edit |
|---|---:|---:|
| Input tokens | 92,507 | 73,124 |
| Cached input tokens | 89,472 | 70,656 |
| Uncached input tokens | 6,226 | 2,714 |
| Output tokens | 816 | 878 |
| Reasoning output tokens | 230 | 241 |
| **Total tokens** | **94,092** | **74,002** |
| Completed tool calls | 7 | 5 |
| Wall time | 20,599 ms | 23,398 ms |

| Trial | Native total / output / tools / wall | HyperFrames total / output / tools / wall |
|---:|---:|---:|
| 1 | 92,454 / 800 / 7 / 19,664 ms | 74,002 / 878 / 5 / 18,021 ms |
| 2 | 118,018 / 816 / 9 / 20,599 ms | 73,853 / 864 / 4 / 23,398 ms |
| 3 | 94,092 / 1,585 / 6 / 27,024 ms | 111,546 / 2,336 / 6 / 33,607 ms |

## Finding

The native patch arm used **27.1% more total tokens** than the HyperFrames file-edit arm.
It produced 7.1% fewer output tokens and was 12.0% faster by median wall time, but used
more uncached input and tool turns. Therefore the previously measured output-token
reduction did not translate into a general end-to-end token win once real tools were used.

The first diagnostic call before improving CLI help spent 328,155 total tokens and 12
tool calls reverse-engineering the binary because `rweave patch --help` did not describe
the NodePatch JSON shape. The CLI now prints required fields, examples and omitted-field
semantics directly. The measured three-run median after that fix was 94,092 tokens and 7
tool calls. This before/after observation is diagnostic rather than a controlled paired
study, but it identifies discoverability and verification loops as the dominant cost.

## Structured MCP tool arm

The next arm removes shell discovery and file round trips. Codex launches
`target/release/rweave-mcp.exe --root <trial-directory>` as a temporary stdio MCP
server. Its advertised `patch_scene` schema directly exposes `scene_path`, `output_path`
and the inline `patch` object. The trial config sets only that server's
`default_tools_approval_mode = "approve"`; no shell or file-edit tools are requested in
the prompt. The server still confines paths to the trial directory and returns its
ordinary compact receipt as the single tool result.

Five measured MCP trials all succeeded:

| Trial | Total | Input | Cached input | Output | Tools | Wall |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 29,882 | 29,671 | 28,160 | 211 | 1 | 6,564 ms |
| 2 | 29,907 | 29,685 | 28,288 | 222 | 1 | 7,226 ms |
| 3 | 29,894 | 29,681 | 28,288 | 213 | 1 | 6,120 ms |
| 4 | 29,989 | 29,720 | 28,288 | 269 | 1 | 7,026 ms |
| 5 | 30,072 | 29,769 | 28,288 | 303 | 1 | 11,910 ms |
| **Median** | **29,907** | **29,685** | **28,288** | **222** | **1** | **7,026 ms** |

Machine-readable MCP usage is in [`codex-mcp-trials.json`](codex-mcp-trials.json).

Compared with the real shell-tool workflows:

| Real tool workflow | Native shell patch | MCP `patch_scene` | Result |
|---|---:|---:|---:|
| Total tokens | 94,092 | **29,907** | MCP **68.2% lower** |
| Output tokens | 816 | **222** | MCP **72.8% lower** |
| Uncached input | 6,226 | **1,432** | MCP **77.0% lower** |
| Tool calls | 7 | **1** | 6 fewer turns |
| Wall time | 20,599 ms | **7,026 ms** | MCP **2.93x faster** |

Against the tool-based HyperFrames file edit, MCP reduced total tokens by **59.6%**,
output tokens by **74.7%**, uncached input by **47.2%**, and wall time by **70.0%
(3.33x)**. This is the first tested real tool workflow with a verified end-to-end total
token reduction. It depends on exposing the structured tool schema and approval directly
to the model; it does not show that a shell-only CLI or arbitrary HTML runtime saves
tokens by itself.

## Two-node atomic MCP batch arm

The next task changed two nodes and two properties atomically: accent fill to
`[0,200,255,255]` and card opacity from 1.0 to 0.8. The MCP arm used `patch_nodes` with
an inline two-element patches array. The comparison directly edited both CSS rules in the
HyperFrames project and saved the complete result document. All six runs succeeded;
raw MCP data is in [`codex-mcp-batch-trials.json`](codex-mcp-batch-trials.json).

| Trial | MCP total / output / tools / wall | HyperFrames batch total / output / tools / wall |
|---:|---:|---:|
| 1 | 46,326 / 759 / 2 / 13,943 ms | 474,288 / 8,127 / 19 / 119,183 ms |
| 2 | 30,412 / 432 / 1 / 9,266 ms | 130,725 / 3,087 / 6 / 42,008 ms |
| 3 | 30,614 / 528 / 1 / 12,690 ms | 307,355 / 4,862 / 14 / 78,741 ms |
| **Median** | **30,614 / 528 / 1 / 12,690 ms** | **307,355 / 4,862 / 14 / 78,741 ms** |

| Median comparison | MCP `patch_nodes` | HyperFrames source batch | Result |
|---|---:|---:|---:|
| Total tokens | 30,614 | 307,355 | MCP **90.0% lower** |
| Output tokens | 528 | 4,862 | MCP **89.1% lower** |
| Uncached input | 1,564 | 4,893 | MCP **68.0% lower** |
| Tool calls | 1 | 14 | 13 fewer turns |
| Wall time | 12,690 ms | 78,741 ms | MCP **6.20x faster** |

The native MCP path stayed near 30k total tokens when moving from one property to two
nodes/properties, while free-form HTML editing increased by about 4.15x in the median and
showed large trajectory variance (6–19 tools). One MCP trial chose to call `inspect_scene`
before `patch_nodes` and used two calls; the other two submitted the atomic patch directly.
This variance is retained in the raw runs rather than discarded.

## Cross-model check: deepseek-flash

The four tool arms were repeated with the other model exposed by the same endpoint,
`deepseek-flash`, three trials per arm. All 12 tasks succeeded. Raw usage is in
[`codex-tool-trials-deepseek-flash.json`](codex-tool-trials-deepseek-flash.json).

| Three-trial median | MCP single | HyperFrames single | MCP batch | HyperFrames batch |
|---|---:|---:|---:|---:|
| Total tokens | **44,955** | 100,316 | **45,205** | 95,160 |
| Output tokens | **318** | 2,131 | **402** | 1,796 |
| Uncached input | **2,551** | 8,073 | **2,691** | 2,992 |
| Tool calls | **1** | 7 | **1** | 5 |
| Wall time | **6,508 ms** | 20,620 ms | **6,870 ms** | 13,837 ms |

On `deepseek-flash`, MCP reduced total tokens by **55.2%** and output tokens by **85.1%**
for the single edit; wall time fell 68.4% (3.17x). For the atomic two-node/two-property
edit, MCP reduced total tokens by **52.5%**, output tokens by **77.6%**, and wall time by
50.4% (2.01x). The absolute MCP token baseline is higher than `deepseek-v4-pro` because
this model's cached trajectory differs, but the direction and large savings reproduce on
both models tested.

## Larger 27-node authoring scene

To test document-size sensitivity, checked-in fixtures add 24 deterministic tile nodes to
the original three-node example. `fixtures/token/scene-large.json` is 6,821 bytes and
`fixtures/token/hyperframes-large.html` is 5,761 bytes with 24 additional CSS rules and
clip elements. The same atomic two-property task (accent fill and card opacity) was run
three times per arm with `deepseek-v4-pro`; all six tasks succeeded and preserved all 24
tiles. Raw usage is in [`codex-tool-trials-large.json`](codex-tool-trials-large.json).

| Trial | MCP total / output / tools / wall | HyperFrames large total / output / tools / wall |
|---:|---:|---:|
| 1 | 30,553 / 428 / 1 / 10,131 ms | 281,172 / 6,684 / 11 / 117,645 ms |
| 2 | 30,725 / 514 / 1 / 11,774 ms | 160,058 / 6,770 / 10 / 110,781 ms |
| 3 | 47,172 / 1,050 / 2 / 21,807 ms | 233,763 / 8,211 / 10 / 108,149 ms |
| **Median** | **30,725 / 514 / 1 / 11,774 ms** | **233,763 / 6,770 / 10 / 110,781 ms** |

| Median comparison | MCP large | HyperFrames large | Result |
|---|---:|---:|---:|
| Total tokens | 30,725 | 233,763 | MCP **86.9% lower** |
| Output tokens | 514 | 6,770 | MCP **92.4% lower** |
| Uncached input | 1,453 | 7,184 | MCP **79.8% lower** |
| Tool calls | 1 | 10 | 9 fewer turns |
| Wall time | 11,774 ms | 110,781 ms | MCP **9.41x faster** |

MCP total stayed near 30.7k going from the three-node to 27-node scene, while free-form
source editing required 10–11 calls and 160k–281k tokens. One MCP trial inspected the
scene before patching (47,172 tokens, two calls); the other two patched directly. The
structured path therefore removes most of the token growth associated with larger source
documents, though this remains one generated static-tile scene rather than an arbitrary
large web application.

## Failed-call recovery

The recovery arm deliberately calls `patch_scene` first with nonexistent node
`missing`, then corrects the same task to node `accent` in the same turn. The server must
return a tool error without publishing an output, leave `scene.json` unchanged, and let
the model recover from the structured error. Five trials all followed exactly two calls:

| Trial | Total | Input | Cached | Uncached | Output | Tools | Wall |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 45,122 | 44,803 | 43,264 | 1,539 | 319 | 2 | 9,411 ms |
| 2 | 45,649 | 45,138 | 43,520 | 1,618 | 511 | 2 | 11,276 ms |
| 3 | 45,247 | 44,898 | 43,264 | 1,634 | 349 | 2 | 10,545 ms |
| 4 | 45,255 | 44,898 | 43,264 | 1,634 | 357 | 2 | 9,320 ms |
| 5 | 45,634 | 45,125 | 43,520 | 1,605 | 509 | 2 | 10,669 ms |
| **Median** | **45,255** | **44,898** | **43,264** | **1,618** | **357** | **2** | **10,545 ms** |

In every run the completed tool event sequence was `missing: failed` followed by
`accent: completed`; the original scene stayed byte-identical and only the second call
produced the valid result. Recovery added a median 15,348 total tokens, 135 output tokens,
one tool call and 3.52 s over the first-call-success MCP edit. The structured error path
therefore works without partial writes, while retry cost remains material relative to a
tiny one-node edit. Raw events and usage are in
[`codex-mcp-recovery-trials.json`](codex-mcp-recovery-trials.json).

## Complete edit-and-render task

FFmpeg was unavailable locally and package retrieval failed on TLS, so video encoding was
not used as the success gate. The MCP server now exposes `render_preview`, which calls the
existing deterministic Rust rasterizer and writes a PNG without external processes. The
new integration test patches a scene through MCP and renders frame 4 in the same stdio
session, decodes the PNG and verifies 160x100 output.

Five model trials then completed a full edit-preview loop using only MCP tools: first
`patch_scene`, then `render_preview(result.scene.json, preview.png, frame=5)`. Every run
produced valid scene JSON plus a decodable 160x100 PNG (743 bytes); the renderer returned
frame 5 and elapsed below 1 ms in each run.

| Trial | Total | Input | Cached | Uncached | Output | Tools | Wall | PNG bytes |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 45,513 | 45,244 | 36,864 | 8,380 | 269 | 2 | 13,832 ms | 743 |
| 2 | 45,535 | 45,258 | 43,520 | 1,738 | 277 | 2 | 8,622 ms | 743 |
| 3 | 45,460 | 45,222 | 43,520 | 1,702 | 238 | 2 | 7,711 ms | 743 |
| 4 | 45,802 | 45,416 | 43,776 | 1,640 | 386 | 2 | 13,759 ms | 743 |
| 5 | 45,488 | 45,236 | 43,520 | 1,716 | 252 | 2 | 8,133 ms | 743 |
| **Median** | **45,513** | **45,244** | **43,520** | **1,716** | **269** | **2** | **8,622 ms** | **743** |

Against the patch-only MCP task, rendering the preview added a median 15,606 total
tokens, 47 output tokens, one tool call and 1.60 s in this model workflow. Actual raster
time was below the receipt's 1 ms integer resolution. Raw usage and tool receipts are in
[`codex-mcp-render-trials.json`](codex-mcp-render-trials.json). This verifies the complete
edit-to-rendered-artifact loop for a native preview. A later matched three-pair follow-up
added actual H.264 MP4 delivery through MCP `render_scene` and HyperFrames 0.10.81 CLI.
All six tasks produced decoded 160x100, ten-frame videos. RenderWeave's median was
44,748 total / 393 output tokens, two calls and 15.0 s; HyperFrames used 91,787 / 1,055,
eight calls and 30.6 s. The complete 51.25% total-token reduction, 62.75% output-token
reduction, 2.04x wall-time result, quality comparison and permissions boundary are in
[`mp4-trials.md`](mp4-trials.md). `deepseek-flash` replicated 6/6 on the same task:
RenderWeave used a 59,564 total-token median versus 91,519 for HyperFrames (34.92%
lower), with 50.92% fewer output tokens and 2.61x lower wall time. A 27-node/two-edit
MP4 task then completed 6/6 per model: RenderWeave used 44,873 / 60,293 total tokens
for pro/flash versus 105,527 / 161,699 for HyperFrames, with 2.64x / 2.98x lower wall
time. All per-run size, hashes, tokens and decoded metadata are in the MP4 report.

## Scope

These edit trials measure small tasks with one model, Codex runtime/system prompt,
workspace or MCP tools, tool outputs, retries and native preview rendering when
requested. They exclude human review. MP4 delivery is measured separately in the
matched report linked above. They do not establish a general token advantage for
arbitrary HTML, complex scenes, multi-file projects or other models. MP4 delivery itself
replicated across two models for both the small scene and a 27-node/two-edit scene;
multi-file and long/media-heavy compositions remain open.

## Reproduce

The command makes paid model requests and requires the already-authenticated Codex CLI:

```powershell
cargo build --release -p renderweave-cli --bin rweave
cargo build --release -p renderweave-mcp --bin rweave-mcp
node scripts/codex-tool-trial.mjs `
  --repetitions 3 `
  --model deepseek-v4-pro `
  --out-dir target/bench/codex-tool-trials/reproduction
```

Run only the structured MCP arm with:

```powershell
node scripts/codex-tool-trial.mjs `
  --arms mcp_patch `
  --repetitions 5 `
  --model deepseek-v4-pro `
  --out-dir target/bench/codex-tool-trials/mcp-reproduction
```

Reproduce the two-node atomic comparison with
`--arms mcp_batch,hyperframes_batch --repetitions 3` and the same output option.
