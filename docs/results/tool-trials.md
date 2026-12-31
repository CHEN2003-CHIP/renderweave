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

## Scope

This measures one tiny fill edit with one model, Codex runtime/system prompt, workspace
tools, tool outputs and retries. It excludes rendering, video encoding and human review.
It does not establish any general token advantage for arbitrary HTML, complex scenes,
multi-file projects or other models. A structured MCP schema exposed directly to the
model, fewer verification round trips and compact receipts are required before repeating
the tool trial.

## Reproduce

The command makes paid model requests and requires the already-authenticated Codex CLI:

```powershell
cargo build --release -p renderweave-cli --bin rweave
node scripts/codex-tool-trial.mjs `
  --repetitions 3 `
  --model deepseek-v4-pro `
  --out-dir target/bench/codex-tool-trials/reproduction
```
