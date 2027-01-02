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

A second three-trial comparison required real workspace tools and final artifacts. Native
agents created a patch, invoked `rweave patch` and checked the result; the baseline edited
the HyperFrames project with tools and saved `result.html`. All six runs succeeded. Native
patch used a median 94,092 total and 816 output tokens with 7 tool calls and 20.6 s;
HyperFrames editing used 74,002 total and 878 output with 5 calls and 23.4 s. Native output
was 7.1% smaller and wall time 12.0% faster, but total tokens were 27.1% larger. The CLI
now exposes NodePatch fields and examples in `rweave patch --help`, removing a diagnostic
binary reverse-engineering loop, but total-token savings in real tool workflows remain
unproven. See [`results/tool-trials.md`](results/tool-trials.md).

The structured MCP path then resolved that workflow cost. Five successful trials against
the local `rweave-mcp` `patch_scene` tool each used one `mcp_tool_call` and a median
29,907 total / 222 output tokens with 7.0 s wall time. Relative to the native shell CLI
workflow, total tokens fell 68.2% and wall time fell 2.93x. Relative to tool-based
HyperFrames source editing, total tokens fell 59.6%, output tokens fell 74.7%, and wall
time fell 70.0% (3.33x). This is the first end-to-end total-token benefit measured with
real tool calls. It is still one small edit and one model; structured tools and direct
approval are essential parts of the workflow.

The atomic `patch_nodes` follow-up changed accent fill and card opacity together. Across
three successful MCP trials the median was 30,614 total / 528 output tokens, one tool call
and 12.7 s. Tool-based HyperFrames editing of the same two CSS properties needed a median
307,355 total / 4,862 output tokens, 14 calls and 78.7 s, with a 130k–474k total range.
MCP reduced total tokens 90.0%, output tokens 89.1%, and wall time 6.20x on this batch
task. This demonstrates scaling value for structured atomic tools, while failed-call
recovery, larger scenes, cross-model behaviour and rendering completion remain to test.

Five recovery trials deliberately called `patch_scene` with nonexistent node `missing`,
then corrected to `accent`. Each run received the MCP failure, kept the original scene
byte-identical, and used exactly two calls before producing the valid output. Median
usage was 45,255 total / 357 output tokens and 10.5 s; recovery cost about 15.3k tokens
and 3.52 s over first-call success, demonstrating safe no-partial-write semantics while
keeping retry overhead visible.

The single and atomic-batch arms were also repeated on `deepseek-flash`, 12/12 successful.
MCP single editing was 44,955 total / 318 output tokens versus 100,316 / 2,131 for
HyperFrames: 55.2% fewer total and 85.1% fewer output tokens, with 3.17x lower wall time.
Batch MCP was 45,205 / 402 versus 95,160 / 1,796: 52.5% fewer total and 77.6% fewer
output tokens, with 2.01x lower wall time. Absolute totals depend on model/runtime cache
behaviour, but savings reproduced on both tested models.

Three trials per arm on the checked-in 27-node scene also succeeded 6/6. MCP atomic
editing used a median 30,725 total / 514 output tokens, one call and 11.8 s; HyperFrames
large-source editing used 233,763 / 6,770, 10 calls and 110.8 s. MCP reduced total tokens
86.9%, output tokens 92.4%, and wall time 9.41x while preserving all 24 additional tiles.
This is a deterministic static-tile scaling fixture, not a claim over arbitrary large apps.

The server additionally exposes `render_preview`, a deterministic Rust PNG render without
FFmpeg. Five real-model tasks first patched the scene and then rendered frame 5 through
MCP; all 5/5 produced a decodable 160x100 PNG (743 bytes) with exactly two completed tool
calls. Median usage was 45,513 total / 269 output tokens and 8.62 s; raster time was below
1 ms receipt resolution. Compared with patch-only, preview added one call and about 15.6k
total tokens in the model workflow. This validates the edit-to-rendered-artifact loop;
MP4 encoding and HyperFrames full-task TCO remain open.
`render_web_preview` extends the same structured preview contract to scripted
HTML/Three.js pages. Its complete JSON-RPC request plus compact receipt measures 292 bytes
and 98 `cl100k_base` tokens; this is protocol payload only. The actual MCP binary test
decodes its PNG output, and the release CLI smoke executes the same native GPU resident
blend path. See [`results/web-preview-tool.md`](results/web-preview-tool.md).
Runtime findings and linked WebGL draws add structured `adapter_diagnostics`; ordinary
clean MCP receipts omit them, so the 292-byte/98-token measurement is unchanged. See
[`runtime diagnostics`](runtime-diagnostics.md).
`render_web` turns the same explicit-time runtime into a video endpoint: optional
`__rw_set_time(seconds)` updates page state, Rust samples that timestamp, and a shared
streaming encoder publishes H.264 MP4 atomically. Independent workers may sample absolute
frames concurrently while the encoder restores index order; one- and four-worker test
videos were byte-identical. A release GPU Three.js smoke produced a 4-frame, 160x90,
10 fps H.264 file that `ffprobe` decoded. One complete two-worker request plus receipt
measures 374 bytes / 119 `cl100k_base` tokens; see
[`results/web-video-tool.md`](results/web-video-tool.md).
MCP video receipts follow the same conditional diagnostics rule, preserving the existing
374-byte/119-token clean response.
Local declarative `<audio src>` tracks support delayed starts, source trims, finite or
looped durations and gain, and are mixed with external `audio` into one AAC stream. See
[`results/web-audio-mix.md`](results/web-audio-mix.md) for the authoring contract and
release spectral evidence.
Local `<video src>` layers are decoded through the supplied FFmpeg executable at each
explicit sample time and share the runtime image compositor; poster, delay, offset,
duration, playback rate and loop controls are available, and unmuted embedded audio
joins the offline mix. See [`results/web-video-layer.md`](results/web-video-layer.md).
The sample hook runs after media preparation, so scripts can read synchronized
`currentTime`, `duration` and `ended` for overlays and animation state, or assign a
non-negative `currentTime` to seek and continue playback from that source position. See
[`results/video-clock.md`](results/video-clock.md).
Assigning `video.src` to another local media file reprobes and replaces the visual layer
immediately, resets the clock and emits media lifecycle events. See
[`results/video-source-swap.md`](results/video-source-swap.md).
Scripts may also create and append new local video nodes in an initially video-free
document; visual decoding, lifecycle events, clock, seek and CSS sizing are available.
See [`results/video-runtime-create.md`](results/video-runtime-create.md).
Static `<video>`/`<audio>` elements accept local `<source src>` children. Video candidates
fall through on actual FFprobe failure; audio selects its first local candidate. See
[`results/media-source-fallback.md`](results/media-source-fallback.md).
Local and data-URL `<img>` sources support static SVG through resvg/usvg; see
[`results/svg-image.md`](results/svg-image.md).
CSS background-image URLs resolve only through the deterministic local asset provider;
HTTP/HTTPS are rejected. See [`results/css-local-assets.md`](results/css-local-assets.md).
Static `srcset`/`picture` selection at DPR=1 reports the chosen `currentSrc`; see
[`results/responsive-images.md`](results/responsive-images.md).
DOM CSS `@font-face` accepts local/data TTF/OTF/WOFF/WOFF2 and registers faces with
Parley; see [`results/webfont.md`](results/webfont.md).
Canvas 2D also resolves static CSS @font-face registrations from a per-document registry
before system fonts; see [`results/canvas-webfonts.md`](results/canvas-webfonts.md).
`cache_dir` adds two verified layers: RGBA frame checkpoints resume rendering after
interruption, while completed MP4+SHA-256 artifacts make unchanged reruns a fast verified
copy. Source or encoder configuration changes invalidate their keys; artifact hits and
frame hits are reported separately. Supplying `chunk_frames` as well stores independently
encoded, SHA-256-verified GOP segments, so a killed job resumes before final assembly
instead of restarting one FFmpeg encode. The CLI additionally exposes `progress_file` and
`cancel_file` for long-running jobs; the synchronous MCP call keeps bounded side-effect
resume but does not expose those two control paths in its input schema. See
[the render control evidence](results/render-control-plane.md).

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
