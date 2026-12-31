# Transactional semantic patches

Agents should not rewrite an entire scene to change one property. `renderweave-agent`
accepts a small JSON patch containing a stable node ID and only changed properties:

```json
{"id":"accent","fill":[0,200,255,255]}
```

```sh
rweave patch --scene scene.json --patch patch.json --output next.scene.json
```

The operation clones and validates the input revision, applies the patch, validates the
result and computes semantic frame impact. The original scene is unchanged on every
error. The written scene is the complete next immutable revision; stdout is one compact
receipt containing before/after revisions, changed fields, dirty frames/ranges and
all-frame invalidation status.

On the checked-in fixture, rewriting old and new pretty scene JSON requires 2,336 bytes,
encoded as 888 `cl100k_base` tokens. The 39-byte semantic request plus compact receipt
takes 326 bytes and 142 tokens. For this one-node colour edit, payload tokens fall 84.0%.

This is a deterministic tokenizer measurement of protocol payload only. It excludes
system prompts, hidden reasoning, tool-call wrappers and retries, and is not a general
claim across all edits or models. Full model evaluation still requires repeated trials
through the same models while counting input, output and reasoning tokens.

The first such trial is recorded in
[`results/token-trials.md`](results/token-trials.md). Across five successful
`deepseek-v4-pro` trials through the authenticated Codex CLI, one semantic fill patch
used a median 14,564 total tokens and 85 output tokens. Rewriting the equivalent
HyperFrames HTML/CSS/GSAP source used 15,203 total and 424 output tokens; rewriting the
complete RenderWeave scene used 15,365 total and 495 output tokens. The measured
reduction versus the HyperFrames source edit is 4.2% total and 80.0% output tokens.
Fixed Codex runtime context accounts for roughly 14.2k cached input tokens per trial.
This single small edit excludes tool calls and retries and does not establish general
token savings across projects or models.

Current patch fields are `fill`, base `opacity`, `x`, `y`, `width`, `height`, `translate`,
`opacity_track` and `text`; multiple fields on one node apply atomically. Text content,
font size, colour, alignment and line height are validated by the native IR. Animation track
Setting `text` and `clear_text: true` in the same patch is rejected. `clear_text` removes
existing text without replacing other node properties.
`clear_translate` and `clear_opacity_track` remove animation tracks while preserving the
node's base geometry, fill, opacity and text. Setting a track and requesting its clear in
the same patch is rejected.
intervals, endpoints, easing and duration are validated by the native IR. `apply_patches`
accepts an array and runs it as one transaction: every node change succeeds or the
original scene remains untouched. `rweave patch-batch` writes the resulting revision and
emits one compact receipt with per-node fields and combined dirty frames. Disk rollback
after a process crash between file operations and detailed nested MCP animation schemas
remain later layers.
