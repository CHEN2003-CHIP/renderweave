# Real-model token trials for one semantic fill edit

Measured on 2026-12-31 with the already authenticated Codex CLI and an explicit
`deepseek-v4-pro` model. The endpoint accepted this model name; the model name shown in
the local configuration was not accepted when passed explicitly. The runner records
usage reported by the CLI without reading API keys or estimating counts locally.

## Task and arms

All arms perform the same visible edit: change the accent fill from `#ffb43c` to
`[0,200,255,255]`, also written `#00c8ff`, while preserving geometry and animation.

| Arm | Input supplied to the model | Required output |
|---|---|---|
| `native_patch` | RenderWeave `NodePatch` field contract and target node ID | One compact semantic patch |
| `full_rewrite` | Complete checked-in RenderWeave `fixtures/basic/scene.json` | Complete updated scene JSON |
| `hyperframes` | Complete HTML/CSS/GSAP project from the HyperFrames 0.10.81 baseline | Complete updated HTML document |

Each trial used a fresh ephemeral Codex thread, the same model, a read-only empty working
directory and an instruction to return only the artifact without calling tools. Runs were
interleaved, with arm order reversed on alternating repetitions. Outputs were parsed and
checked for the requested fill, retained scene fields or retained HyperFrames structure
and GSAP motion. All 15 measured runs succeeded and reported zero tool items.

## Token accounting

`total_tokens` is `input_tokens + output_tokens` exactly as reported in the CLI's
`turn.completed.usage`. `cached_input_tokens` is a subset of input, and
`reasoning_output_tokens` is a subset of output; neither is added a second time.
`uncached_input_tokens = input_tokens - cached_input_tokens`.

| Five-trial median | Native patch | Full JSON rewrite | HyperFrames HTML rewrite |
|---|---:|---:|---:|
| Input tokens | 14,479 | 14,870 | 14,779 |
| Cached input tokens | 14,208 | 14,208 | 14,208 |
| Uncached input tokens | 271 | 662 | 571 |
| Output tokens | 85 | 495 | 424 |
| Reasoning output tokens | 68 | 71 | 89 |
| **Total tokens** | **14,564** | **15,365** | **15,203** |
| Wall time | 5,257 ms | 9,985 ms | 10,651 ms |

Per-trial measurements:

| Trial | Patch total / output / wall | Full rewrite total / output / wall | HyperFrames total / output / wall |
|---:|---:|---:|---:|
| 1 | 14,576 / 97 / 5,266 ms | 15,413 / 543 / 8,944 ms | 15,180 / 401 / 7,969 ms |
| 2 | 14,534 / 55 / 4,629 ms | 15,355 / 485 / 9,985 ms | 15,155 / 376 / 11,267 ms |
| 3 | 14,578 / 99 / 5,725 ms | 15,365 / 495 / 13,072 ms | 15,247 / 468 / 11,414 ms |
| 4 | 14,564 / 85 / 5,039 ms | 15,350 / 480 / 13,130 ms | 15,226 / 447 / 8,409 ms |
| 5 | 14,546 / 67 / 5,257 ms | 15,396 / 526 / 8,955 ms | 15,203 / 424 / 10,651 ms |

## Measured result

Relative to the complete JSON rewrite, the semantic patch reduced median total tokens
by **5.2%**, output tokens by **82.8%**, uncached input by **300 tokens**, and wall time
by **47.3% (1.90x faster)**.

Relative to the actual HyperFrames-style HTML/CSS/GSAP source rewrite, the semantic patch
reduced median total tokens by **4.2%**, output tokens by **80.0%**, uncached input by
**300 tokens**, and wall time by **50.6% (2.03x faster)**.

The large proportional output-token reduction comes from not regenerating the full
authoring document. The total-token reduction is much smaller because the Codex system
prompt, skills and fixed tool protocol occupy about 14.2k cached input tokens in every
arm. Removing or adding fixed runtime tokens would change the total percentage while
leaving the measured output difference.

## Scope and limits

This is five repeated real-model trials on one tiny single-property edit. It measures
authoring output and reported usage with fixed Codex runtime overhead. It excludes model
tool calls, retries, multi-file projects, complex timing/layout edits, rendering,
HyperFrames CLI execution, video encoding and human review. The fixture preserves the
HyperFrames 0.10.81 baseline document structure, but this trial does not compile that
edited document or claim general HyperFrames superiority. Another model, longer task or
uncached system prefix can produce a different percentage.

The full machine-readable usage for every run is checked in at
[`codex-token-trials.json`](codex-token-trials.json).

## Reproduce

This command invokes the authenticated Codex CLI and makes paid model requests:

```powershell
node scripts/codex-token-trial.mjs `
  --repetitions 5 `
  --model deepseek-v4-pro `
  --out-dir target/bench/codex-token-trials/reproduction
```

Each run saves its prompt, JSONL events, final artifact and stderr separately under the
output directory. The command prints a summary and writes `summary.json` there.
