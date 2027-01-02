# RenderWeave industrialization scorecard

This page is the audited entry point to current delivery evidence. Every number is tied
to a fixture and report; it is not a general website or HyperFrames replacement claim.

## Architecture and ownership

| Crate | Responsibility |
|---|---|
| `renderweave-ir` | Versioned scene schema and validation |
| `renderweave-html` | Strict supported HTML/CSS importer with typed unsupported errors |
| `renderweave-script` | QuickJS scripting, timelines and CSS/GSAP-compatible animation sampling |
| `renderweave-web` | Blitz DOM/layout, TinySkia Canvas2D, WebGL bridge, scripted runtime, video workers/checkpoints |
| `renderweave-chrome` | Bounded worker pool, isolated/shared browser ownership, progress/cancel, leased checkpoints, content-addressed encoded segments, budget eviction, diagnostics |
| `renderweave-glsl` | GLSL frontend, deterministic interpreter, Naga→wgpu native fragment pipeline |
| `renderweave-render` | Rust frame scene rasterization |
| `renderweave-encode` | RGBA or PNG stream→H.264/FFmpeg boundary and atomic publication |
| `renderweave-cache` | Verified frame/artifact caches and bounded eviction |
| `renderweave-agent` / `renderweave-mcp` | Compact semantic editing tools and MCP protocol |
| `renderweave-cli` / `renderweave-bench` | Product commands and reproducible measurements |

All production crates forbid unsafe Rust. GPU resources, CPU conformance and cache
ownership stay inside their named crates; evidence fixtures live under `fixtures/web`,
reproduction scripts under `scripts`, raw JSON and human reports under `docs/results`.
`scripts/package_release.py` builds deterministic archive layouts with per-file
manifests, and the tag-only release workflow runs the workspace suite before publishing
Linux, Windows and macOS binary artifacts.

## Delivery estimate

The current estimate is **about 92% (credible range 91%–93%)** under the four equally
weighted dimensions requested for this project: capability coverage 97%, output quality
85%, measured performance/token benefit 85%, and engineering maturity 99% (weighted
average 91.5%). The old
roadmap-proximity index of “about 99%” is retired because it mixed completion of planned
internal slices with readiness to replace real HyperFrames projects. Later historical
entries that mention 99% preserve what was reported at that time.

Every successful Chrome video render now records a 25 ms in-process process-tree RSS
observation covering the Rust parent, Chrome descendants and FFmpeg children. The receipt
contains peak bytes, process count at that peak and successful sample count, with null/zero
semantics when sampling is unavailable. On the real 180-frame automatic-overlap probe, the
product observed 718,737,408 B across 15 processes while an external psutil sampler observed
718,700,544 B across 15 processes: a 36,864 B difference. This is observation rather than
reservation, VRAM measurement or runtime re-planning. Engineering maturity rises from 98 to
99 while the other dimensions remain 94/85/85, giving 90.75%, reported as about 91%. See
[in-process RSS observation](results/chrome-rss-sampler.md).

An opt-in `--rss-high-water-mb N` now feeds sampled process-tree RSS into live capture and
segment-encoder scheduling. Above the high-water mark both active allowances drop from two
workers to one; below 80% they recover. Shared work queues plus exhaustion signals let a
paused worker exit cleanly without losing frames or segments. On a forced 1 MiB threshold,
the real 180-frame probe recorded one downshift on each side and completed with the same
byte-identical MP4 as baseline; debug wall time rose from 7.07 to 11.94 seconds as expected
under one-worker capture and encoding. Recovery below 80% is covered by a hysteresis unit
test. Paused threads do not immediately release Chrome memory. Capability coverage rises
from 95 to 97, yielding an equal-weight 91.5%, reported as about 92%. See
[adaptive concurrency](results/chrome-adaptive-rss.md).

The explicit `--max-rss-mb N` option also uses those samples as a cooperative guard. On a
64 MiB limit the renderer stopped at 509,698,048 B, returned `MemoryLimitExceeded`, wrote a
failed progress snapshot and left no output. A 2048 MiB limit allowed a separate 180-frame
render to publish with a measured 732,405,760 B peak across 15 processes. The guard is
sampled cooperative cancellation rather than an OS hard ceiling and remains opt-in. This
raises capability coverage from 94 to 95; with engineering at 99 and quality/performance at
85 each, the equal-weight score is 91.0%. See [RSS limit probe](chrome-rss-limit.json).

The native Web renderer now enables the pinned Vello CPU single-node CSS filter adapter and
patches a redundant filter-region clip that previously removed the upper part of filtered
containers. On a fixed Chrome oracle fixture, the patched renderer raises whole-frame PSNR
from 23.841735 to 28.771293 dB, reduces shadow-band MAE from 10.822698 to 0.608413, and
keeps sticker-body MAE at 1.505682 instead of the upstream-feature regression to 4.006993.
Three sampled pixels for source, original sticker and offset shadow match Chrome exactly.
Multi-node graph chains still fall back whole rather than applying a partial filter. The
complete official Play Mode project was then re-rendered against HyperFrames 0.10.81 at
seven exact timestamps: sticker stages gained 0.04-0.37 dB, unchanged stages held their
previous values, and minimum PSNR rose from 28.31 to 28.35 dB. Output quality rises
from 84 to 85 while the other dimensions stay 94/85/98, yielding 90.5%, reported as about
90%. See [CSS container shadows](results/css-container-drop-shadow.md).

`v0.1.0-rc.16` became the prior public prerelease. Release run `53289430878` attempt 1
delivered successful Linux and Windows archives but lost its macOS hosted runner; the
standard failed-jobs rerun in attempt 2 retained those artifacts, passed macOS tests/build,
and published all three archives. Downloads match `SHA256SUMS`. The public Windows binary
passed the 28.771293 dB container-shadow Chrome oracle, recorded capture and encode
downshifts under a forced RSS threshold, rejected a render at the 64 MiB ceiling without
publishing output, and passed a 1,093 ms Chrome probe. No new speed/token experiment ran;
the dimensions remain 97/85/85/99, equal-weight 91.5%, reported as about 92%. See
[the RC16 release report](results/release-v0.1.0-rc.16.md).

`v0.1.0-rc.17` is now the current public prerelease. Its tag carries the duplicate content-key
fix: non-overlap segments are scheduled once per key and identical segments reuse the immutable
result. Release run `53295362386` attempt 1 completed Linux and Windows packaging but its macOS
job received no runner and was cancelled; the standard failed-jobs rerun in attempt 2 retained
those artifacts, completed macOS tests/build and published at 12:41:41 UTC. All three downloaded
archives match `SHA256SUMS`. The public Windows binary ran a 64x36 static page for 8 frames with
2-frame chunks and 2 encode workers: four identical chunks produced `segments_created=1`, two
launched workers, exit code 0 and a 4,039-byte MP4 in 1,887 ms. This closes the observed public
RC16 concurrency defect. No new speed/token experiment ran, so the dimensions remain
97/85/85/99, equal-weight 91.5%, reported as about 92%. See
[the RC17 release report](results/release-v0.1.0-rc.17.md).

CI run `53299054876` at commit `5f77a15` then exercised that same public RC16-to-RC17
upgrade on Linux x86_64, Windows x86_64 and macOS aarch64. Each platform installed a real
Chrome and rendered the fixed 64x36, 180-frame, 15-frame-chunk task. After cancellation,
RC16 left 26/28/26 digest-checked PNGs; RC17 reused all of them, captured 154/152/154 missing
frames, and created two encoded segments. Fully cached reruns hit all 180 frames, reused all
12 segments and launched zero browsers. On each platform the interrupted-and-resumed,
fully-cached and fresh-baseline MP4s were byte-identical. All five recovery checks passed on
all three jobs. Raw receipts are
[Linux](results/release-upgrade-rc16-to-rc17-linux.json),
[Windows](results/release-upgrade-rc16-to-rc17-windows.json) and
[macOS](results/release-upgrade-rc16-to-rc17-macos.json). This establishes an adjacent-version
upgrade direction across three platforms; downgrade, every future format and a long
multi-version coexistence window remain open. It adds no speed/token experiment, so the
dimensions remain 97/85/85/99, equal-weight 91.5%, reported as about 92%.

The overall CI run later concluded `success` at 12:57:18 UTC, including the remaining
Windows and macOS Chrome-runtime jobs.

The Chrome video backend then added conservative static-frame reuse. `auto` accepts only a
local UTF-8 HTML document up to 4 MiB with no script, linked resource, image/media/canvas,
embedded document, editable/form control, CSS animation or transition, external CSS image
resource, declarative SVG animation/reference or inline event handler; `off` disables it and `force` is an explicit caller assertion. Effective static
reuse uses a separate checkpoint marker, while `off` and ineligible `auto` retain the RC17
frame-by-frame key. Receipts report the stable decision reason and reused count.
On Windows with Chrome 159, FFmpeg 9.1, a 64x36/30 fps/90-frame debug workload and five
alternating-order pairs after warmup, median wall time fell from 3,000.5 to 1,651 ms
(44.98% lower, 1.817x), capture work receipt median from 3,438 to 498 ms (85.51% lower),
and sampled peak process-tree RSS from 665 to 604 MiB. All ten MP4s were 5,388 bytes with
one SHA-256; `force` matched as well. A real scripted fixture under `auto` was rejected as
`script_element_present`, retained two capture workers and remained byte-identical to the
single-worker output. This is controlled attribution on one debug binary, not a release
absolute-speed or HyperFrames comparison; arbitrary script-animation dependency skipping
remains open. Chrome library unit tests passed 15/15 and all four real-Chrome integration
tests passed, including the dynamic overlap case corrected to RC17's unique-segment
accounting. No score is raised without broader release evidence. See
[static frame reuse](results/chrome-static-frame-reuse.md).

The Rust Web Runtime now emits `renderweave.web-diagnostics.v1` alongside the existing
diagnostic strings in preview, video, MCP and completed progress receipts. Known script and
media gaps receive stable codes, category, severity and an explicit browser-fallback flag.
Events are bounded to 256 while full counts remain available; repeated worker findings are
deduplicated. An artifact-cache hit reports `evaluated=false` rather than claiming a clean
runtime. WebGL accounting separates completed GPU, deferred GPU, CPU reference fallback and
unclassified linked draws. On the new runtime-diagnostics fixture, the default path recorded
one CPU fallback (`gpu_path_opt_in_disabled`) while `RW_GPU_FRAGMENTS=1` recorded one GPU path;
both produced the same 519-byte PNG with SHA-256 `abdc5950...89f571`. A two-worker video
deduplicated one remote-script warning to one event while summing two actual canvas draws.
Web unit tests passed 56/56, headless regressions 83/83, CLI integration 15/15, MCP protocol
3/3 and strict Clippy across all affected targets. See
[structured adapter diagnostics](results/runtime-adapter-diagnostics.md). This closes the
structured-fallback part of production operations; durable telemetry sinks, VRAM measurement
and generic encoder failure recovery remain open. It changes no speed/token result, so the
dimensions remain 97/85/85/99, equal-weight 91.5%, reported as about 92%.

Upgrade recovery was then exercised with two public Windows binaries. RC15 was cancelled
after 28 digest-checked PNGs had been durably written; public RC16 read that same cache,
reused all 28 frames, captured the remaining 152 and produced the same SHA-256 as an
uninterrupted RC16 baseline. A second RC16 run reused all 180 PNGs and 12 encoded segments
without launching Chrome. This proves one upgrade direction and cache-format recognition,
not downgrade, cross-platform upgrade or a long stability window. No speed/token experiment
was added, so the 97/85/85/99 dimensions and 91.5% equal-weight score remain 92% rounded.
See [upgrade recovery](results/release-upgrade-compatibility.md).

The recovery chain was extended across public RC14, RC15 and RC16. RC14 left 18 verified
PNGs; RC15 reused them and extended the cache to 39 before cancellation. One old PNG was
then deliberately corrupted. RC16 validated the remaining 38 frames, repaired the corrupt
entry, captured 142 frames, and produced the same SHA-256 as a fresh baseline; a fully
cached rerun launched no browser. This strengthens Windows upgrade compatibility but still
does not prove downgrade or Linux/macOS upgrade. No performance/token experiment was
added and the 97/85/85/99 score remains 91.5%, about 92%. See
[the continuous upgrade chain](release-upgrade-chain-rc14-to-rc16.json).

`v0.1.0-rc.15` became the prior public prerelease. Release run `53280197818` passed all
three platform package jobs and publish in 20m32s; all three downloaded archives match
`SHA256SUMS`. Its public Windows executable selected and performed automatic overlap on
the 180-frame probe, rendered a tiled filtered-SVG background with measurable procedural
noise, and passed a 1,107 ms real Chrome/WebGL2 probe. This makes the three recent
capabilities installable rather than branch-only. It adds no new controlled speed/token
experiment, so capability remains 94, output quality 84, performance/token 85 and
engineering 98, equal-weight 90.25%, reported as about 90%. See
[the RC15 release report](results/release-v0.1.0-rc.15.md).

The evidence-auto planner now selects the measured capture/encode overlap only for jobs of
at least 180 frames with multiple meaningful segments and an effective memory budget of at
least 1536 MiB. This leaves 467 MiB above the measured 1,069 MiB overlap peak. A real CLI
probe selected and performed overlap at 2048 MiB, stayed sequential at 1535 MiB, and wrote
byte-identical MP4 outputs; the receipt explains the choice and reports an 1100 MiB
estimate. Explicit `--overlap-encode` remains an operator override. This adds no new
throughput/token experiment or model call, so the dimensions remain 94/84/85/98 and the
equal-weight score remains 90.25%. See [automatic overlap planning](results/chrome-auto-overlap-plan.md).

CSS SVG backgrounds with concrete intrinsic dimensions and filters now rasterize through
the pinned resvg 0.50 implementation before the normal CSS raster tiling path. This
restores Warm Grain's procedural `feTurbulence` instead of drawing a flat cream background.
At 0.8 seconds the top background band's blue-channel spatial standard deviation is
0.487041 versus 0.490459 for HyperFrames, across all eight 256px horizontal tiles. Seven
official timestamps score 34.0590-36.8696 dB whole-frame PSNR. The noise amplitude and
distribution match the reference, while the deterministic pattern is not pixel-identical.
Headless regressions pass 82/82 and the new test requires tiled noise plus deterministic
pixels. Output quality rises from 83 to 84; capability remains 94, performance/token stay
85 and engineering stays 98, for an equal-weight 90.25%, reported as about 90%. See
[procedural grain](results/hyperframes-warm-grain-turbulence.md).

The Chrome backend now has an explicit capture/segment-encode overlap mode. In three
alternating 1080p/180-frame runs it reduced median wall time from 12,787.120 to
10,828.510 ms (1.181x, 15.32% less) and was faster in all three pairs. All six outputs
decoded; paired PSNR ranged from 63.517 to 66.581 dB. Overlap raised median sampled peak
RSS from 817.172 to 1,069.395 MiB, so it remains opt-in. A real cancellation published no
output; restart reused 10 verified PNGs and 22 encoded segments, then matched the
uninterrupted baseline in decoded pixels. Performance/token rises from 84 to 85 while
the other dimensions remain 94/83/98, producing an equal-weight score of 90.0%. See
[capture/encode overlap](results/chrome-overlap-encode.md).

`v0.1.0-rc.14` is now a public prerelease. Release run `53272814270` completed all three
package jobs and the publish job, and all three downloaded archives match the combined
`SHA256SUMS`. The public Windows executable passed a 1,046 ms real Chrome probe and
rendered the packaged poster into a fully decodable ten-frame H.264 file. This closes the
install-and-obtain gap for this candidate; because it adds no rendering capability,
controlled performance result or model-token experiment, the four dimension scores stay
at 94/83/84/98. See [the RC14 release report](results/release-v0.1.0-rc.14.md).

The ninth official project, `path-traced-3d`, now has a bounded 1080p pass through the
new Rust-owned Chrome executor. In alternating three-round comparisons on the pinned
project, the single-worker 30-frame task took a median 3.127 seconds versus HyperFrames
8.135 seconds, used a sampled 477 versus 615 MiB process-tree RSS, emitted 245 versus 313 kB, and the
three decoded output pairs each measured 45.17 dB PSNR. A three-frame task measured
1.579 versus 6.612 seconds and 322 versus 504 MiB. The previous pure-Rust diagnostic is
retained: it produced only a 22.52 dB derived 192x108 frame in 159.452 seconds. Project
sample coverage is 9/9, and real fault injection verifies progress, cooperative
cancellation, digest-checked PNG checkpoints, corrupt-frame repair and resume. The
bounded worker pool with begin-frame drops the 30-frame RenderWeave median to 2.680
seconds with two isolated browsers, at the cost of more sampled RSS. Four workers are
slower than two while doubling RSS. Real Chrome multiplexing showed begin-frame uses a
browser-level compositor clock, so auto mode keeps that path process-isolated. Screenshot
mode can share one Chrome across two pages: 3.136 seconds and 475 MiB versus 3.223 seconds
and 650 MiB for separate screenshot browsers, while remaining about 17% slower than the
fastest begin-frame path. Capability rises to 85 and engineering maturity to 89; automatic
resource/protocol calibration remains open. Operating-system file leases now serialize
same-key checkpoint work across independent processes; a waiter reused 60 frames without
launching Chrome and budget eviction removed a 6.33 MB inactive key while retaining the
current 30.01 MB key and byte-identical output. Content-addressed encoded segments now
reuse unchanged H.264 chunks: after changing only the late frames of a 12-frame fixture,
all PNGs were recaptured but one of three encoded segments was reused and two rebuilt;
the next run reused all three without launching Chrome and produced byte-identical output.
On a 1080p/90-frame six-segment matrix, two concurrent encoders reduced the encode phase
from 2.967 to 2.040 seconds (1.45x) and end-to-end 7.042 to 6.182 seconds (1.14x) with
essentially unchanged sampled RSS; four encoders reached 1.880 seconds encode and 5.984
seconds end-to-end but used 821 versus 668 MiB. This raises capability to 87, performance
to 83 and engineering maturity to 91. A full six-second 180-frame comparison sustains a
1.89x wall-time gain (7.922 versus 15.006 seconds) while reducing sampled RSS from 1,588
to 881 MiB and output bytes by 22.05%; the paired decode check remains 44.76 dB PSNR.
Performance rises to 84. Pixel-level capture skipping,
concurrent segment encoding, a background cache maintainer and bundled browser
provisioning remain open. An explicit evidence-auto policy now uses workload length and
an operator memory budget to choose only validated 1/2-worker elbows; high/low-budget
probes selected (2 capture, 2 encode) and (1 capture, 2 encode) with recorded reasons.
Capability rises to 88 and engineering maturity to 92; live GPU/memory probing remains
open. `doctor --probe-chrome` now launches the selected browser, awaits async `hf-seek`
work, captures a built-in frame and verifies its pixel; the 158 headless-shell probe
passed in 861 ms with begin-frame. This raises capability to 89 and engineering maturity
to 93 while keeping the claim narrower than full GPU/PBR validation. The ETA remains
4–8 weeks. See
[the Chrome backend report](results/chrome-assisted-backend.md) and
[the worker-pool report](results/chrome-worker-pool.md) and
[the shared-browser report](results/chrome-shared-browser-pool.md) and
[the cache-coordination report](results/chrome-cache-coordination.md) and
[the segmented-cache report](results/chrome-segment-cache.md) and
[the six-second benchmark](results/chrome-large-video-benchmark.md).
See also [the runtime probe](results/chrome-runtime-probe.md).
Standalone `cache-prune` now performs the same leased PNG and encoded-segment eviction
without launching Chrome; a real zero-budget run removed two PNG keys (16,949 B) and five
old segments (9,776 B). Capability rises to 90 and engineering maturity to 94 while the
ETA remains 4–8 weeks. See [cache maintenance](results/chrome-cache-prune.md).
The opt-in doctor render probe also creates a WebGL2 context and reports the unmasked
ANGLE renderer; the real host identified an NVIDIA RTX 4060 Laptop GPU with
`software=false`, raising capability to 91 and engineering maturity to 95. It remains a
context/adapter probe rather than PBR quality validation.
A local `v0.1.0-rc.13-local` Windows archive preflight includes the Chrome guide/example;
its extracted binary matches the manifest and independently passes doctor probing and a
60-frame example render/decode. This raises capability to 92 and engineering maturity to
96. The archive is explicitly local, not a public tag; Linux/macOS CI remains required.
The official `v0.1.0-rc.13` prerelease then completed all three package jobs and publish
in run `53259159944`; all public archives re-downloaded and matched `SHA256SUMS`, and the
public Windows binary passed the real Chrome GPU probe in 519 ms. Capability rises to 93
and engineering maturity to 97; this is installable supported-scope software, not a
claim of arbitrary Chrome equivalence or stable 1.0. See
[the RC13 release report](results/release-v0.1.0-rc.13.md).

The branch CI runtime matrix then completed all eight jobs in run `53264711916` at
commit `1a1ba76`. Ubuntu, Windows and macOS each launched Chromium 162.0.8255.0, waited
for asynchronous `hf-seek` work and captured the same 32x24 fixture. Linux passed with
ANGLE/Vulkan SwiftShader (`software=true`), Windows passed with ANGLE D3D11 Microsoft
Basic Render Driver/WARP (`software=true`), and macOS passed with ANGLE Metal on an Apple
Paravirtual device (`software=false`). All three returned pixel `[34,197,94,255]` and
byte-identical 134-byte PNGs with SHA-256
`dd5426c31c4f8437d1196ee14af8d4bc86361fb809fe2bb1bc00c640e28c53ab`. The work exposed
and fixed restricted-container browser startup, added an explicit trusted-CI sandbox
switch, enabled the Linux software WebGL fallback and corrected WARP classification.
Capability rises to 94 and engineering maturity to 98; quality and measured
performance/token stay at 83 and 84 because the probe is not an output-quality or speed
benchmark and no model ran. All jobs used the full Chromium `screenshot` path, so
cross-platform begin-frame equivalence and arbitrary Chrome support remain open. See
[the runtime CI matrix](results/chrome-runtime-ci-matrix.md).

Automatic planning now takes one host-memory snapshot before launch. On Windows, a
1,048,576 MiB caller budget was bounded to the observed 6,199 MiB available memory; Linux
also takes the remaining cgroup allowance. The receipt preserves the requested and
effective budgets, byte count and source. Threshold tests select (1,2) capture/encode
workers at a 600 MiB snapshot and (1,1) at 300 MiB, while a smaller caller budget remains
authoritative. A real shared-browser run exposed a background target that never receives
`requestAnimationFrame`; the renderer now waits for two frames only when the target is
visible and relies on the screenshot flush otherwise. Its 30-frame output is byte-identical
to the isolated-browser path. This closes a launch-time RAM blind spot and a shared-page
hang, but does not measure throughput, add model-token evidence, probe VRAM, reserve memory
or re-plan a running render. It is one Windows host, so the four scores remain 94/83/84/98
and delivery remains rolling 4–8 weeks. See [live memory and shared-page evidence](results/chrome-live-memory.md).

The provisioning path then gained a real cross-platform gate. The official Linux Chrome for
Testing archive has no `VERSION` file, so the installer now checks that file only when
present and always runs the staged executable with `--version`, requiring a complete version
token before atomic publication. CI run `53271755593` passed on Ubuntu, macOS arm64 and
Windows using the product installer, native FFmpeg packages and three actual renders per
host: two shared Chrome pages for 30 frames, two isolated browsers for the same frames with
byte-identical MP4 output, and a 3-frame `evidence-auto` run with real memory fields and a
short-job capture plan. All three evidence archives exist with recorded GitHub digests. This
repairs and proves an already claimed installation capability on current hosted runners; it
does not add a controlled throughput or token result, so the four scores remain 94/83/84/98.
See [cross-platform installation and video CI](results/chrome-cross-platform-install-video-ci.md).

The official HyperFrames registry `nyt-graph` at upstream commit `b458ab3` now runs
through nested compositions, SVG length animation, author-stylesheet presentation
properties and GSAP update callbacks. With five hash-pinned OFL fonts and a minimal
MIT/Apache-2.0 Blitz DOM serialization patch, its 10-second frame reaches **33.8524 dB
PSNR** against HyperFrames 0.10.81, mean absolute channel difference **0.2958**, and
0.385% of channels above 16 levels; bar and background pixels match. This is one external
project rather than a registry-wide pass rate, but it replaces the prior negative quality
evidence with a positive, reproducible result. See the
[official-project acceptance report](results/hyperframes-nyt-graph-acceptance.md).

The official `decision-tree` at the same commit is the second external case. With pinned
Inter fonts it covers CSS absolute positioning, GSAP callbacks and `innerHTML`, SVG
connector animation, and a full-screen repeating radial-gradient dot grid. Four sampled
frames from 1s through 9s score **36.4492–52.0316 dB PSNR** against HyperFrames 0.10.81.
A minimal vendored paint patch replaces 5,184 per-tile fills with one cached pattern brush
(observed debug frame 15.07s to 2.26s with identical pixels) and retains a bounded fallback
for irregular tiling. Official coverage is now two of nine projects; the
[decision-tree acceptance](results/hyperframes-decision-tree-acceptance.md) records all
time points and resource hashes.

The official `product-promo` is the third external project. It adds data-sized nested
scene roots, a root-level standalone caption timeline, and GSAP direct `innerText` writes
to the supported path. Seven frames from 0.5s through 19.5s measure **24.7439–37.3247 dB
PSNR** against HyperFrames 0.10.81; the faster Logo transitions are the lower samples and
are retained. See the
[product-promo acceptance](results/hyperframes-product-promo-acceptance.md). Official
coverage is three of nine projects.

The official `kinetic-type` is the fourth external project and the first real sparse-
keyframe video corpus. Six frames from 0.5s through 13.7s measure **29.4536–48.1298 dB
PSNR** against HyperFrames 0.10.81. Structure, typography and video timing match; dark
frames remain uniformly brighter in the native decode path. The acceptance is frame
preview only and does not claim final A-roll audio muxing. See the
[kinetic-type acceptance](results/hyperframes-kinetic-type-acceptance.md). Official
coverage is four of nine projects.

The official `swiss-grid` is the fifth external project. Five exact-time frames from 1.5s
through 13.0s measure **25.3002–35.1394 dB PSNR** after fixing remote GSAP/video
dependencies with the same hashed-asset rule as Kinetic Type. CSSOM inspection showed that
HyperFrames remaps Helvetica, Helvetica Neue and Arial to bundled Inter faces before
Chromium renders. RenderWeave now embeds the same unmodified OFL Inter 400/700/900
WOFF2 inputs for composition documents, preserves authored `@font-face` precedence,
leaves ordinary HTML on the host browser font path, and emits an opt-in selected-face
trace with `RW_FONT_DIAGNOSTICS=1`. The 4.9s caption-region mean channel difference fell
from 37.42 to 2.67. Weight 300 still resolves to the 400 face and remains the main
typographic gap. See the [swiss-grid acceptance](results/hyperframes-swiss-grid-acceptance.md).
Official coverage is five of nine projects.

The official `vignelli` is the sixth external project. Seven exact-time portrait frames
from 0.7s through 13.2s measure **27.3851–40.3717 dB PSNR** after applying the same
hashed GSAP/video migration and filling the video placeholders with the pinned 14.72-second
asset. The run exposed a missing DOM contract: GSAP temporarily reparents a target to
measure percentage transforms, reads `nextElementSibling`, then restores it with
`insertBefore`. RenderWeave now implements both text and element sibling navigation; the
62% full-canvas frame rose from 11.36 to 40.37 dB while the other phases stayed above
24 dB. Caption fade-in, video color and the preview-only audio boundary remain disclosed.
See the [vignelli acceptance](results/hyperframes-vignelli-acceptance.md). Official
coverage is six of nine projects.

The official `warm-grain` is the seventh external project. Seven exact-time frames from
0.8s through 14.6s measure **33.5815–35.4964 dB PSNR** after compositing HyperFrames'
straight RGBA captures over the declared cream background `rgb(245,240,224)`. The project
adds canonical Outfit 400/700/900 and an Inter 600 supplemental face, both embedded with
their OFL records and hashes. It also exposed an SVG serialization precedence bug: a
computed `fill:currentcolor` overrode the already resolved inherited fill. The serializer
now resolves computed fill and stroke current colors first, with a pixel regression for
the Editing Skills icon. The named feTurbulence grain is not synthesized by the native
SVG background path yet; the flat background-band residual is small (mean channel
difference about 0.388, region PSNR about 53.4) and disclosed rather than counted as an
implemented effect. See the [warm-grain acceptance](results/hyperframes-warm-grain-acceptance.md).
Official coverage is seven of nine projects.

The official `play-mode` is the eighth external project. Seven exact-time frames from
0.8s through 14.6s measure **28.3095–36.7569 dB PSNR**. Its author scripts require
`window.__timelines` before the root declarations execute, and its `width:100%; height:auto`
video exposed missing layout invalidation when a custom widget supplied intrinsic
dimensions. Both contracts are now implemented. The shared video path also gained
BT.709 accurate conversion, border-correct content coordinates, transform-aware Lanczos
prefiltering and scale-dependent compositor sampling phase; Swiss Grid and Kinetic Type
spot checks improved without regression. Complete text drop-shadow lists are painted by
the glyph shadow path. The optional Vello CPU filter feature was measured and rejected
because it degraded sticker edges; container-level sticker drop shadows remain an open
effect gap alongside Warm Grain's procedural turbulence. See the
[play-mode acceptance](results/hyperframes-play-mode-acceptance.md). Official coverage is
eight of nine projects.

## End-to-end media-rich HyperFrames comparison

A 640x360, 24 fps, 36-frame page now executes through both complete delivery paths with
the same GSAP/DOM motion, Canvas 2D chart and text, local webfont, CSS PNG/SVG
backgrounds, responsive `<picture>`/`srcset`, local H.264 video and delayed 440 Hz WAV
mixed to stereo AAC. Three alternating fresh-process pairs at CRF 18, one worker and CPU
rendering completed 6/6 with valid full video+audio decode. RenderWeave's refreshed median wall
time was **877 ms** versus HyperFrames 0.10.81 at **8,158 ms**: **9.30x faster** and
**89.25% lower wall time**. Every output was deterministic per arm; median size was
**188,333 B** versus **225,156 B**, **16.35% fewer bytes**. Both preserved the requested
440 Hz tone and silent edges; RenderWeave purity was 0.99999874 and active RMS
0.01082155.

The Chrome-reference comparison measured **SSIM 0.964672**, **PSNR 24.8210 dB**, mean
absolute channel difference 4.441339 and 4.30% of RGB channels above sixteen levels.
BT.709 metadata and replaced-element rounded clipping improved the structural and PSNR
scores; mean absolute difference rose and remains disclosed. Windows font masks and
video resampling remain visible, so this is below arbitrary-page parity.
The checked-in fixture declares a block content box for `<picture>`; default inline
layout for that wrapper and arbitrary media queries remain open. The benchmark invokes
no model and makes no new token claim. See the
[raw report](results/web-media-rich-benchmark.json) and
[analysis](results/web-media-rich-benchmark.md).

The refreshed number includes the frame-sampled dynamic-audio preflight described
below. The separate 1280x720 corpus completed 3/3 per arm with median **1,587 ms**
versus **9,910 ms**, **6.2445x** faster / 83.99% lower wall time, 18.55% smaller output,
SSIM **0.970852** and RGB PSNR **26.3789 dB**. See the
[720p report](results/web-media-rich-720-benchmark.md).

The final 1920x1080 corpus completed 3/3 per arm with median **2,084 ms** versus
**10,196 ms**, **4.8925x** faster / 79.56% lower wall time, 16.09% smaller output,
SSIM **0.981848** and RGB PSNR **29.3880 dB**. The runner supports fail-closed
completion, determinism, SSIM, PSNR, speedup and size thresholds and records executable
hashes. This run passed all enabled requirements; a negative smoke run returned exit
code 1. See the [1080p gate report](results/web-media-rich-1080-benchmark.md). No model
ran, so token claims do not change.

A region audit localized the dominant 1080p error to high-contrast video rather than
font masks. Filtered bilinear media preparation raised whole-frame PSNR by 0.0268 dB
and video-region PSNR by 0.04 dB while lowering photo-region PSNR by 0.19 dB and
increasing output bytes by 1.27%. In a controlled ten-pair two-binary run, renderer
receipt median fell 2,073 to 1,889.5 ms (8.85%) and external wall median fell
2,163.95 to 1,977.7 ms (8.61%); the candidate won 10/10 receipt and wall pairs. See
[filtered bilinear sampling](results/web-media-bilinear-sampler.md). The deterministic
headless suite passed 62/62 and the management estimate advances to about 96%. No model
ran, so this stage adds no token percentage.

The encoder now fixes RGB-to-BT.709 conversion to bilinear chroma interpolation with
accurate rounding in both native-scene and RGBA-frame entry points. A seven-filter
screen rejected the HyperFrames-style nearest-neighbor variant. Relative to the
prior build, PSNR rose 0.0489 dB, SSIM rose 0.000315, mean absolute error fell 3.90%
and output fell 1.20%. A controlled ten-pair binary run measured a +1.36% renderer
receipt cost and +1.69% wall cost; the stage is retained as a quality and output-size
improvement, not a speedup. Encoding tests passed 5/5 and CLI tests 15/15. See
[explicit RGB-to-BT.709 conversion](results/web-media-color-conversion.md). The
management estimate advanced to 97% without a new token claim.

Replacement media now resolves the CSS content box inside borders instead of applying
object-fit to the full border box. The old 606x342 video border box enlarged its source
to 608x342 and produced a six-pixel color-bar drift. Video-region PSNR rose 19.71 to
**22.51 dB**, the lower region rose 17.99 to **24.14 dB**, and unrelated regions stayed
unchanged. Whole-frame SSIM rose to **0.981848** and PSNR to **29.3880 dB**.
A ten-pair isolated binary run reduced receipt median 1,984 to **1,943 ms** (2.07%)
and wall median 2,073.8 to **2,030.2 ms** (2.10%), with 7/10 pairs faster on both
metrics and output 0.43% smaller. The full WebRuntime headless suite passed **63/63**.
See [replaced-media geometry](results/web-media-replaced-content-box.md). The planning
estimate advances to about 98% without a new token claim.

Prepared textures now retain the floating-point display fit computed from the original
source instead of recomputing object-fit from rounded texture dimensions. Final SSIM
is **0.982101**, PSNR **29.4738 dB**, mean absolute error **2.746121**, and video-region
PSNR **22.64 dB**. This refinement costs a controlled +0.71% renderer receipt and
+1.14% wall time while increasing output 0.35%; it is retained as CSS geometry
correctness rather than performance. The final product-level batch observed 2,038 ms
versus HyperFrames 12,792 ms, but the 9,614-14,009 ms HyperFrames range prevents using
that ratio for attribution. Headless tests remain 63/63. See
[fractional object-fit geometry](results/web-media-fractional-fit.md). The planning
estimate remains about 98% and no token claim changes.

The same 1080p scene was also organized as `index.html`, linked `assets/scene.css`, an
external classic `assets/app.js` and local media assets. Three paired runs completed
3/3 per arm with median wall **2,059 ms** versus HyperFrames **9,434 ms**, 15.80%
smaller output, SSIM **0.982101** and PSNR **29.4738 dB**. Both products produced the
same complete-file SHA-256 as their inline 1080p controls, proving external CSS/script
loading, stylesheet-relative font/image URLs, Canvas, responsive images, video and
audio preserved the complete result. Nested component graphs and remote production
assets remain open. See [multi-file project](results/web-media-files-1080-benchmark.md).
This validation adds no new rendering capability, so the planning estimate remains
about 98%.

The same project now also loads its animation entry as `type="module"`, importing an
exported Canvas chart function from a relative sibling module. Three paired runs
completed 3/3 per arm with RenderWeave median **2,017 ms** versus HyperFrames
**9,403 ms**, 15.80% smaller output, SSIM **0.982101** and PSNR **29.4738 dB**. Each
product's module output SHA-256 again equals its inline and classic-script controls
exactly. Deferred module initialization, relative exports and global GSAP
interoperability are covered; import maps, dynamic imports, cycles and remote modules
remain open. See [ES-module project](results/web-media-modules-1080-benchmark.md). The
planning estimate stays about 98%.

The module loader also resolves inline local import maps with exact, longest-prefix
and most-specific scoped mappings. A 1080p media-rich project importing `@app/chart.js` through `@app/ -> ./assets/`
completed 3/3 per arm with RenderWeave median **2,052 ms** versus HyperFrames
**9,336 ms**, SSIM **0.982101** and PSNR **29.4738 dB**. Each product's complete-file
hash again equals every inline, classic-file and relative-module control exactly.
Runtime `import()` and top-level `await import()` use the same exact/prefix/scoped
resolver and settle before DOMContentLoaded. Local external maps resolve addresses
relative to the map file itself. SHA-256/384/512 integrity metadata is enforced before
source declaration, with strongest supported algorithm selection. Unmapped bare names
and unsupported features fail explicitly. The WebRuntime suite passes **67/67** and
script boundary tests **10/10**; entry-module source is verified before declaration.
See [inline/external import maps](results/web-media-importmap-1080-benchmark.md).
Inline/scoped/dynamic support entered in `v0.1.0-rc.8`; external maps and integrity are
included from `v0.1.0-rc.9` onward.

The source branch after RC12 adds local package-style `#` mappings, longest trailing-slash
prefixes and scope-to-global fallback. The same fixture produced module result
`global|scoped:global|42`, identical lifecycle order and byte-identical pixels in Chrome
and RenderWeave; all 9,600 RGB channels had zero difference. Mapped dependencies are now
part of the complete-video dependency digest. This also fixes a Windows verbatim-path bug
that previously let an edited mapped module reuse a stale artifact-cache entry. CLI 2 + 15
tests, script boundary 11/11, WebRuntime 68/68 and its 48 library tests pass, as does
strict Clippy for those three packages. The published RC12 binary predates this change, and
the planning estimate remains about 99%. See [package-import evidence](results/package-import-maps.md).

The public `v0.1.0-rc.7` prerelease was the first produced by a successful four-job GitHub
workflow: Linux x86_64, macOS aarch64 and Windows x86_64 each passed the complete
workspace tests, built both product binaries, packaged and uploaded. All three
downloaded archives matched the published `SHA256SUMS`; the downloaded Windows binary
ran `rweave 0.1.0` and `rweave doctor`, finding FFmpeg 9.1 and libx264, and exposed a
seven-file internal manifest. The release exposed and fixed Linux fontconfig/font
dependencies, missing-family Canvas fallback and an Arial-specific shaping assertion.
The six failed candidate tags were removed. This public prerelease advances the
planning estimate to about 99%; stable 1.0 still requires external-project acceptance
and broader declared-scope evidence. See
[published prerelease](results/release-v0.1.0-rc.7.md).

`v0.1.0-rc.8` was the prior public prerelease. Release run 53147736759 completed
all four jobs with the 65-test WebRuntime and 9-test script boundary suites; all three
downloaded artifacts matched `SHA256SUMS`. The published Windows binary then rendered
the 1080p import-map/dynamic-import project to complete-file SHA-256
`c2c7dd…d3cf`, identical to every control. See
[RC8 release](results/release-v0.1.0-rc.8.md).

`v0.1.0-rc.9` added external map and dependency integrity. Run 53151137158 completed all three
platform package jobs and publish with WebRuntime **67/67** and script boundary **9/9**.
All downloaded archives matched `SHA256SUMS`; the published Windows binary verified a
SHA-384 module through the integrity Loader and emitted the expected preview. See
[RC9 release](results/release-v0.1.0-rc.9.md).

`v0.1.0-rc.10` added entry-module integrity.
Attempt 1 completed Linux/Windows while macOS was cancelled waiting for runner
allocation; standard rerun-failed-jobs attempt 2 recovered only macOS and publish.
All downloaded archives matched `SHA256SUMS`, and the published Windows binary passed
the entry-integrity preview. See [RC10 release](results/release-v0.1.0-rc.10.md).
The packaged MCP server also passed real stdio acceptance: 8 tools, atomic patch,
160x100 preview, and a 10-frame H.264 render confirmed by FFprobe. Raw receipt is in
[RC10 MCP acceptance](results/release-v0.1.0-rc.10-mcp-acceptance.json).

`v0.1.0-rc.11` was the public prerelease that packaged the module quickstart
example. Attempt 1 succeeded Linux/Windows while macOS again cancelled before runner
allocation; rerun-failed-jobs attempt 2 recovered macOS and publish. All downloaded
archives matched `SHA256SUMS`; the extracted Windows package contained the example and
its binary rendered it to 24 frames at 640x360. See
[RC11 release](results/release-v0.1.0-rc.11.md).

`v0.1.0-rc.12` is the current public prerelease. All four jobs succeeded in attempt 1,
including macOS after a roughly ten-minute runner wait. All downloaded archives matched
`SHA256SUMS`. The extracted Windows binary reported `renderweave.doctor.v1`, detected
FFmpeg 9.1 plus its `libx264` and AAC encoders, and retained the compiled capability and
unsupported-boundary report when FFmpeg was deliberately missing. See
[RC12 release](results/release-v0.1.0-rc.12.md) and [release cadence policy](release-policy.md).
This is installation diagnosis, not a rendering-speed or token claim.

The next binary package adds a dependency-free `examples/web-importmap/` quickstart:
inline map `@demo/draw -> ./draw.mjs`, explicit-time Canvas rendering, and installation
instructions. The published RC10 Windows binary rendered it to 24 frames at 640x360,
80,145 bytes, confirmed by FFprobe. A packaging dry run included 10 archive entries and
nine manifest files. RC10 archives predate the example; it will ship in the next RC.
See [quickstart example](results/rc10-quickstart-importmap-example.md). No token claim
changes.

The downloaded RC7 Windows executable was then rerun through the 640x360, 1280x720 and
1920x1080 media-rich corpora. All gates passed and all three JSON files bind the same
executable hash. Observed medians were **821 / 1,412 / 1,966 ms** versus HyperFrames
7,982 / 8,241 / 9,376 ms. PSNR was **25.0877 / 28.2339 / 29.4738 dB** and SSIM
0.964495 / 0.979192 / 0.982101. The 640p SSIM moved down 0.000177 from its earlier
measurement and is retained alongside the PSNR, MAE and size improvements. See the
[published binary matrix](results/rc7-public-binary-matrix.md). No token result changes.

The downloaded RC10 Windows executable was rerun unchanged through all three corpora.
Every gate passed and PSNR/SSIM/bytes/hashes are identical to RC7, confirming module
security changes did not affect rendering. Observed RC10 medians were
**1,099 / 1,578 / 2,252 ms** versus HyperFrames 9,083 / 9,338 / 10,855 ms; ratios are
8.26x / 5.92x / 4.82x in this batch and remain subject to host load. See the
[RC10 binary matrix](results/rc10-public-binary-matrix.md). No token result changes.

## WebGL performance and conformance

All performance rows below are release-profile, 640x360, three frames, three fresh-process
pairs on the RTX 4060 Laptop GPU through Vulkan unless stated. They compare Rust CPU and
Rust deferred/native GPU paths on the same fixture. They are not Chrome timing claims.

| Workload/state | CPU median | Rust GPU median | Total gain | Warm-frame gain | Pixel boundary |
|---|---:|---:|---:|---:|---|
| Straight SourceOver + Additive transparency | 30,488.768 ms | 957.724 ms | 31.83x | 108.37x | max 2 |
| Default canvas depth test, depth write disabled | 30,082.090 ms | 1,030.330 ms | 29.20x | 103.02x | max 2 |
| RGBA8 FBO + depth renderbuffer, opaque target | 31,757.107 ms | 1,059.729 ms | 29.97x | 104.06x | max 6 after sampling |
| Screen custom blend | 40,720.461 ms | 1,076.406 ms | 37.83x | 147.54x | max 1 |
| Subtract RGB / Add Alpha equations | 30,825.643 ms | 980.229 ms | 31.45x | 109.19x | max 1 |
| Constant color blend + `blendColor` | 30,794.661 ms | 974.676 ms | 31.59x | 109.89x | max 4 |
| Non-opaque RGBA8 FBO, clear alpha 0.25 | 32,847.461 ms | 1,039.838 ms | 31.59x | 111.51x | max 9, none >16 |
| Depth + stencil blended Three.js cards | 30,584.076 ms | 982.784 ms | 31.12x | 103.31x | max 2, none >4 |

Corresponding raw reports:

- [deferred transparency](results/three-deferred-blend-benchmark.md)
- [depth-aware default canvas](results/three-depth-native-blend-benchmark.md)
- [depth-aware FBO](results/three-depth-fbo-benchmark.md)
- [Screen blend](results/three-screen-blend-benchmark.md)
- [general equations](results/three-subtract-blend-benchmark.md)
- [constant blend color](results/three-constant-blend-benchmark.md)
- [non-opaque FBO](results/three-transparent-fbo-benchmark.md)
- [native stencil](results/three-native-stencil-benchmark.md)
- [framebuffer stencil attachments](results/webgl-fbo-stencil.md)
- [per-draw stencil and depth](results/webgl-per-draw-stencil.md)

Native coverage now includes persistent depth test/write/readback, depth-enabled RGBA8
FBOs, bottom/top writeback, arbitrary constant-free RGB/Alpha factors, separate Add /
Subtract / ReverseSubtract / Min / Max equations, dynamic blendColor, color write masks
(deferred and per-draw), lazy pipeline caching, multi-draw contour reconciliation, raw
non-opaque FBO alpha, and resident eight-bit stencil comparison/update through
`Depth32FloatStencil8` when the adapter exposes it. Native stencil coverage includes all
eight WebGL update operations, separate front/back state and masks, winding, depth-fail
updates, seed/readback, CPU contour replay, and unblended straight-to-premultiplied
replacement through fixed-function factors. Framebuffer objects now retain independent
or combined stencil renderbuffers, validate completeness, clear with masks and share the
CPU/native GPU state rules. Synchronous `GpuCompositor::render_with_state` seeds and
returns depth/stencil per call while reusing its target, including split face-mask
pipelines. Release GPU integration tests pass **21/21**.

Cold basic-material jobs can still lose to pipeline construction. The 160x90 basic smoke
showed 7.487 ms warm GPU versus 22.455 ms CPU but a slower 15-frame total because the
first frame compiled pipelines. Performance is always reported at the measured boundary.

## Canvas2D and visual quality

The deterministic CPU WebRuntime headless suite passes **62/62**. Coverage added around
the existing Blitz/TinySkia renderer includes:

- source-rectangle drawImage, Canvas/Image patterns, repeat-x/y/no-repeat spread,
  CanvasPattern transforms and DOMMatrix/DOMMatrixReadOnly interoperability, including
  CSS `matrix()` and affine `matrix3d()` parsing plus DOMPoint geometry transforms;
- linear, concentric/general two-circle radial and conic gradients, arcTo, roundRect,
  active-path reset and fill/stroke hit
  testing;
- Rustybuzz GSUB/GPOS shaped text with connected Arabic forms, GPOS offsets, one shared
  TinySkia outline path for solid/gradient/pattern fills and strokes,
  letterSpacing/wordSpacing, save/restore and reset;
- offset and blurred Canvas shadows for rectangles, filled/stroked paths, text and
  drawImage, with native save/restore, invalid-state handling, source coverage blur,
  clip and composite-mode coordination;
- ordered Canvas CSS filters for blur, brightness, contrast, grayscale, sepia,
  saturate, hue rotation, invert, opacity and subpixel drop-shadow chains, applied before
  Canvas shadow attributes and final clip;
- reusable Path2D with SVG M/L/H/V/C/S/Q/T/A/Z parsing, tangent arcTo, affine addPath
  and fill/stroke/clip hit paths;
- deterministic PNG, JPEG and quality-controlled lossy WebP data-URL/Blob export with
  alpha/signature checks, plus UTF-8 Blob text/bytes interoperability;
- detached OffscreenCanvas 2D/WebGL surfaces with dimensions, PNG/JPEG/WebP conversion,
  immutable transfer snapshots, createImageBitmap crop/resize, drawImage, CanvasPattern
  and WebGL texture interoperation.

ImageBitmap owns an immutable pixel snapshot and closed bitmaps reject later Canvas use;
worker structured clone and cross-realm ownership transfer remain open browser work.

Canvas WebP export now honors quality through libwebp lossy VP8 while retaining
lossless alpha. A release 640x360 procedural-image benchmark measured quality 92 at
9,624 bytes, 44.652 dB RGB PSNR and 13.308 ms median encode time. That is 88.85% fewer
bytes and 8.00x lower encode time than the previous 86,286-byte, 106.439 ms lossless
path. The result is one fixed-image encoder measurement, not a universal compression
or model-token claim. See [Canvas lossy WebP](results/canvas-lossy-webp.md).

An independent 96x96 radial-gradient/roundRect fixture compared with installed Chrome
159 headless (`--disable-gpu`) measured **55.960 dB PSNR**, mean absolute channel
difference **0.064959**, maximum 13, with 73 of 27,648 channels above four levels and
none above sixteen. See [Chrome Canvas oracle](results/chrome-canvas-oracle.md). This is
one external visual fixture; it is not arbitrary-site compatibility or byte identity.

A second 96x96 shadow fixture compared against Chrome 159 measured **49.282 dB PSNR**,
mean absolute channel difference **0.174588**, maximum 28, with 145 of 27,648 channels
above four levels and ten above sixteen. It covers integer and bilinear subpixel offsets,
partial-alpha, stroke, Gaussian/box blur and path shadows. See
[Canvas shadows](results/canvas-shadows.md) and
[Chrome shadow oracle](results/chrome-canvas-shadow-oracle.md). Large-blur approximation
remains an explicit boundary.

A third 96x96 filter fixture against Chrome 159 measured **54.339 dB PSNR**, mean absolute
channel difference **0.083695**, maximum 18, with 83 of 27,648 channels above four levels
and one above sixteen. The oracle caught and verified a corrected partial-sepia matrix.
See [Canvas filters](results/canvas-filters.md) and
[Chrome filter oracle](results/chrome-canvas-filter-oracle.md). The oracle fixture does
not include drop-shadow. After fixing blur mapping to use the drop-shadow length directly
as Gaussian standard deviation, a separate fixture measured **53.159 dB PSNR**, mean
absolute channel difference **0.082682**, maximum 14 and no channels above sixteen. It
remains separate from the color-only score. See
[drop-shadow oracle](results/chrome-canvas-drop-shadow-oracle.md).
URL and SVG-reference filters remain explicit syntax errors that
retain prior state.

A 96x96 conic-gradient fixture with five-stop wheels and a translated/rotated rectangle
measured **50.835 dB PSNR**, mean absolute channel difference **0.098307**, maximum 27,
with 106 channels above four levels and 14 above sixteen. See
[Canvas conic gradients](results/canvas-conic-gradient.md).

A general non-concentric two-circle radial fixture measured **55.627 dB PSNR**, mean
absolute channel difference **0.082718**, maximum 25, with 29 channels above four levels
and one above sixteen. See
[off-center radial gradients](results/canvas-offcenter-radial-gradient.md).

An Arabic shaping fixture measured **32.562 dB PSNR**, mean absolute channel difference
**0.524089**, maximum 220 and 237 channels above sixteen. Correcting Chrome-style
`top`/`hanging` em-box placement raised the score from 22.947 to 31.789 dB; a 1/100 em
solid-fill contour calibrated against Chrome's grayscale stem darkening raised it to
32.562 dB, reducing squared error by 89.1% from the first shaping implementation. The
fixture includes CSS compositor downsampling because its default 300x150 backing store is
styled to 96x96. Platform font masks remain the weakest measured visual boundary and are
not hidden inside the vector score. See
[Canvas text shaping](results/canvas-text-shaping.md).

The seven 96x96 fixtures now run through
[canvas_oracle_suite.py](../scripts/canvas_oracle_suite.py), which waits for stable
screenshots and aggregates 193,536 RGB channels. Aggregate agreement is **40.756 dB
PSNR**, mean absolute channel difference **0.158720**, with worst-case channel difference
220. This is the reproducible regression gate for fixed fixtures, not a general site
score. See [Canvas oracle suite](results/canvas-oracle-suite.md) and
[raw suite JSON](results/canvas-oracle-suite.json).

## Token and workflow benefits

These measurements come from real model calls with recorded raw usage. Cached input,
reasoning and output accounting remain as reported in the source trials.

| Workflow | RenderWeave | HyperFrames/source edit | Token result |
|---|---:|---:|---|
| Same 160x100 ten-frame edit→MP4, pro model | 44,748 total / 1,055 output | 91,787 / 2,830 | **51.25% fewer total**, **62.75% fewer output**, 2.04x faster |
| Same MP4 task, `deepseek-flash` | 59,564 total | 91,519 / 1,031 output | **34.92% fewer total**, **50.92% fewer output**, 2.61x faster |
| 27-node/two-edit MP4, pro | 44,873 total median | 105,527 | **57.48% fewer**, 2.64x faster |
| 27-node/two-edit MP4, flash | 60,293 total median | 161,699 | **62.71% fewer**, 2.98x faster |
| 27-node 6.8 KB large-scene MCP edit | 30,725 total | 233,763 | **86.9% fewer**, 9.41x faster |

The structured MCP arms completed 6/6 per model on the matched video tasks, 5/5 on
preview/edit tasks and 6/6 on the large-scene task. Failure/recovery trials distinguish
retry cost, and raw JSON remains under `docs/results/*trials*.json` and
[tool-trials.md](results/tool-trials.md) / [mp4-trials.md](results/mp4-trials.md).
Backend GPU speedups do not add token numbers; token claims come only from these model
workflows.

## Product pipeline

`rweave render-web-preview` and MCP `render_web_preview` return compact PNG+receipts;
`rweave render-web` and MCP `render_web` produce H.264 video. Request+receipt payloads
measure 292/374 bytes and 98/119 `cl100k_base` tokens (payload only). Independent workers
restored frame order and produced byte-identical MP4s. Verified RGBA checkpoints recover
render progress after restart, and completed-artifact cache hits reduce repeated jobs to
verification/copy time. The artifact/frame cache budgets are bounded and tested for
corruption, eviction and atomic repair.

Cache dependencies now recurse through linked CSS, `@import`, inline and linked `url()`
references, background images and webfonts with canonical cycle protection. A release
probe reused a warm MP4 for an unchanged PNG background, then invalidated both frame and
artifact caches when only the PNG bytes changed. See
[CSS cache invalidation](results/css-cache-invalidation.md).

Scripted Web video now accepts static local `<audio src>` timelines with delayed starts,
source offsets, finite or looped durations and linear gain. FFmpeg mixes them with an
existing `--audio` input into one 48kHz stereo AAC stream and pads silence to the complete
video duration. A release 6-frame probe verified exact 0.6s video/audio duration, a
440Hz track at requested 0.5 gain, an 880Hz track delayed to 0.2s, two-track overlap,
silence outside both windows and repeat playback beyond the first source pass. See
[HTML audio mixing](results/web-audio-mix.md). Initialization-time and frame-sampled
runtime nodes are covered below; the bounded offline Web Audio graph follows them.

Runtime script audio is now connected to that mixer. HTMLAudioElement exposes
src/volume/muted/loop/currentTime, Audio(src) creates a real element, and the worker
reads connected audio/video nodes from the initialized Blitz DOM before mixing. A
release 160x90, 12-frame probe created voice and looped bed nodes entirely from script;
decoded AAC measured 660Hz amplitude 0.200008 after runtime currentTime=0.15,
0.059993 on the bed's second loop pass, a 0.299952 bed/voice gain ratio, silent edges,
and at most 0.00000124 amplitude on muted or detached tones. Single- and two-worker
outputs were byte-identical. A raw-dependency alias also returned the verified warmed
MP4 in 5 ms without executing the page, versus 166 ms cold, with identical bytes.
Changing only the WAV bytes invalidated the alias and produced a different 18,570-byte
output. The
probe found and fixed an FFmpeg 9.1 case where
all-delayed tracks truncated through amix; a stereo silence anchor now defines the
timeline before the final exact-duration trim. See
[runtime audio](results/runtime-audio-mix.md). Frame-sampled timeline changes are added
next; continuous sub-frame automation and advanced Web Audio graphs remain open.

Frame-sampled runtime audio automation now enters that mixer. A probe document advances
the explicit media clock without painting or decoding video RGBA, reads connected nodes
after each __rw_set_time call, and compiles unchanged runs into continuous segments.
A release 160x90, 23-frame page started with zero audio nodes and measured all 19/19
checks across hook-created nodes, gain 0.5 to 1.0, mute/resume at the continuing source
position, runtime seek to 0.4s, source replacement reset, second loop passes and removal.
Single- and two-worker output SHA-256 matched. The dynamic cached fixture returned in
4ms warm versus 209ms cold, and changing only one WAV invalidated the alias and changed
the output from 34,142 to 34,201 bytes. See
[audio timeline automation](results/audio-timeline-automation.md). Sub-frame curves,
full media-event/playback parity and advanced Web Audio graphs remain open.

Deterministic Web Audio graph synthesis now joins that mix. QuickJS forwards graph
creation and AudioParam schedules to a Rust-owned topology renderer. A pure-script page
with no audio files measured all 17/17 checks for sine/square/sawtooth/triangle
oscillators, ConstantSource, Gain, linear/exponential/target automation, start/stop,
parameter getters, cycle rejection, temporary cleanup and a hook-created source using
the advanced context clock. One- and two-worker outputs had identical SHA-256. A second
render mixed the graph with a 990Hz local HTML audio element and measured both
components in the final AAC. The slice uses naive non-band-limited waveforms and lacks
convolution and Worklets. See
[offline Web Audio graph](results/webaudio-graph.md).

The graph added bounded AudioBufferSource, non-feedback Delay and Biquad
filters. A no-input-audio release fixture passed 14/14 checks: two independent buffer
channels resampled at 1.25x to expected tones, 0.2s delay produced silence before
arrival and the expected 440Hz amplitude afterward, and lowpass/highpass responses at
400/4000Hz matched second-order theory. One/two-worker SHA-256 matched. Supported
filters are lowpass/highpass/bandpass/notch/allpass; convolution and worklets remain
open. See
[Web Audio buffers and effects](results/webaudio-buffers-effects.md).

The graph now also evaluates feedback cycles whenever a DelayNode breaks the recurrence.
Delays on a cycle read stored history before the remaining schedule computes, then commit
their summed current input afterward. A release 160x90/11-frame fixture sent a shaped
pulse through a 120ms delay and Gain 0.5 return path and passed **10/10** checks. FFmpeg
decoded seven AAC echoes with RMS 0.399930 through 0.006245 and adjacent amplitude
ratios between 0.49897 and 0.50092; the delay-free gain cycle was rejected. Unit PCM
tests additionally observe exact one- and two-delay recurrences and the one-sample
minimum for a zero-requested-time feedback delay. Single/two-worker hashes matched.
AudioWorklets, browser render-quantum parity and nonlinear saturation remain open. See
[feedback delay](results/webaudio-feedback-delay.md). This verified addition moves the
management planning estimate from about 79% to **about 80%**; it is not a conformance
percentage or a generic speed/token claim.

StereoPannerNode now runs the W3C mono equal-power and stereo crossfeed algorithms in
Rust, driven by the same AudioParam schedules. Channel-layout flags propagate through
Gain, Delay and Biquad without confusing mono equal-power panning with stereo
crossfeed. A release 160x90/46-frame pure-script fixture passed **22/22** checks. Mono
center measured 0.282801 on both sides against theoretical 0.282843; hard pans produced
0.399992/0.399990 on the selected side and zero on the other. A stereo 660/1320Hz buffer
stayed independent at center and combined both signals at either hard pan. A linear
sweep moved left/right RMS from 0.271680/0.078319 to 0.078233/0.271820 while combined
power measured 0.079944 versus 0.080007. Exact PCM tests cover all five stereo branches,
mono pan positions and out-of-range clamping; single/two-worker hashes matched. See
[StereoPannerNode](results/webaudio-stereo-panner.md). This moves the management
planning estimate from about 80% to **about 81%**, without making a new speed or token
claim. That stage left multichannel routing open.

Web Audio connections now carry input/output port indices, and the Rust renderer uses
six-slot frames with topology-derived channel counts. ChannelSplitter and ChannelMerger
support 1–6 ports; Gain, Delay and Biquad preserve standard layouts, while destination
and StereoPanner apply W3C mono/stereo/quad/5.1 speaker matrices. A release
160x90/24-frame fixture passed **20/20** checks. Swapping two stereo buffer tones through
a default six-output splitter and two gains produced left 1320Hz at 0.159990 against
0.16 and right 660Hz at 0.199948 against 0.2, with cross-channel residuals below
0.0000005. Its six-input 5.1 merger downmix measured expected front, center and surround
amplitudes within tolerance; LFE 550Hz and excluded-channel residuals were at most
0.000015. Exact PCM cases cover port validation/disconnect, stereo-to-mono merger
inputs, mono-to-5.1 center upmix, six-channel Gain/Delay preservation and all standard
downmix matrices. Single/two-worker hashes matched. See
[channel routing](results/webaudio-channel-routing.md). This moves the management
planning estimate from about 81% to **about 82%**, without a new speed or token claim.
That stage left configurable channel-layout properties open.

AudioNode channelCount, channelCountMode and channelInterpretation are now Rust graph
state. Gain, Delay and Biquad implement `max`, `clamped-max` and `explicit` count
calculation with speaker or discrete per-connection mixing; StereoPanner uses the
configuration to select its mono/stereo branch, and Merger/Destination interpretations
feed real mixing. Splitter, Merger, StereoPanner and Destination constraints are
enforced through InvalidStateError in QuickJS. A release 160x90/23-frame fixture passed
**16/16** checks: max/count1 preserved the independent 0.4 left 660Hz and 0.2 right
1320Hz tones; clamped-max produced the expected 0.2 and 0.1 mono halves on both sides;
explicit/discrete selected left at 0.4 on both sides while excluding 1320Hz to about
2.1e-7. Exact PCM cases cover defaults, constraints, all Gain modes, StereoPanner
layout-driven branch changes, Merger and Destination interpretation. Single/two-worker
hashes matched. See [node layout](results/webaudio-node-layout.md). This moves the
management planning estimate from about 82% to **about 83%**, without a new speed or
token claim. Counts 7–32, configurable Destination count and multichannel Delay memory
budgeting remain open.

DynamicsCompressorNode now implements a safe-Rust version of Chromium's kernel structure:
288-frame look-ahead, first-derivative-matched exponential knee, ratio-matched dB slope,
linked stereo detection, 32-sample envelope control, adaptive release, attack/release
smoothing, automatic makeup and post-warp dB metering. A release 160x90/40-frame fixture
passed **10/10** checks: bypass 440Hz measured 0.799916, threshold0/ratio20 measured
0.799980, and threshold-20 on the same 0.8 input measured 0.581821 at ratio2 and
0.435892 at ratio20, with zero left/right delta. Unit tests verify the exact 288-frame
predelay, monotonic curve and ratio4 slope0.25, linked gain, envelope convergence and
different attack/release rates. Single/two-worker hashes matched. See
[DynamicsCompressorNode](results/webaudio-dynamics-compressor.md). This moves the
management planning estimate from about 83% to **about 84%**, without a new speed or
token claim. Manual makeupGain, sidechain input and exact browser sample parity remain
open.

AudioNode-to-AudioParam edges now participate in Rust topology and cycle detection.
Sources are speaker-downmixed to mono, fan-in summed and added to intrinsic schedules;
a-rate values update per sample and compressor k-rate values use 128-frame snapshots.
A release 160x90/19-frame fixture passed **11/11** checks: two LFOs modulated a 440Hz
carrier into 420/460Hz sidebands at 0.174980/0.175002 and 400/480Hz at
0.074996/0.074995, with carrier 0.499946. ConstantSource pan modulation produced
1100Hz left/right amplitudes 0.382187/0.923729. Exact PCM cases cover fan-in, stereo
downmix, disconnect, panner control, k-rate threshold reduction and zero-delay cycle
rejection. Single/two-worker hashes matched. See
[AudioParam modulation](results/webaudio-param-modulation.md). This moves the
management planning estimate from about 84% to **about 85%**, without a new speed or
token claim. Feedback-Delay parameter modulation, self-modulation and list-valued
connect overloads remain open.

ConvolverNode now provides impulse-response convolution through a hybrid partition
engine: a 128-coefficient direct head preserves zero added block latency and 256-point
FFT tail partitions handle longer IRs with overlap-add. Mono/stereo input and IR mappings
and the specification RMS normalization formula are implemented. A release
160x90/14-frame fixture passed **9/9** checks using synthesized 12,000-sample mono and
5,761-sample stereo IRs: delayed 80/240ms taps decoded at 0.321684/0.160828 against
0.32/0.16; stereo left660Hz/right1320Hz measured 0.199300/0.200435 with cross-talk near
0.00277. Exact PCM matches independent time-domain convolution below 1e-9 across three
IR partitions, including the direct/FFT boundary at coefficient130. See
[ConvolverNode](results/webaudio-convolver.md). This moves the management planning
estimate from about 85% to **about 86%**, without a new speed or token claim.
Graph-wide convolution memory budgets and exact browser floating-point parity remain
open.

AudioBuffer now supports one through six channels, AudioBufferSource preserves those
layouts and ConvolverNode accepts four-channel true-stereo IRs. Four partitioned paths
map L-to-L/R and R-to-L/R and are accumulated before each output IFFT. A release
160x90/6-frame fixture passed **12/12** checks: IR0 left-to-left measured 0.199821, IR1
left-to-right 0.100102, IR2 right-to-left 0.149989 and IR3 right-to-right 0.200357;
opposite-tone residuals were below 0.0001. Exact PCM cases verify the four-path matrix,
mono input across both virtual sources, four-channel normalization compensation and a
quad BufferSource downmix to 0.2/0.3. Single/two-worker hashes matched. See
[true-stereo convolution](results/webaudio-true-stereo.md). This moves the management
planning estimate from about 86% to **about 87%**, without a new speed or token claim.
Arrays above six channels, a graph-wide convolution memory budget and configurable
multichannel destination remain open.

WaveShaperNode now implements finite Float32Array curve snapshot/lock, null passthrough,
exact linear interpolation and boundary clamping for odd/even curves, DC-producing
curves without input, and deterministic 2x/4x Blackman-windowed sinc oversampling. A
release 160x90/29-frame fixture passed **11/11** checks: `tanh(4*x)` shaping produced a
1.215966 fundamental with 0.297117 third and 0.107357 fifth harmonics; on a 10 kHz drive,
decoded 2 kHz aliasing fell from 0.093753 with no oversampling to 0.033266 at2x and
0.032627 at4x, with fundamental within8.4%. Direct PCM analysis requires2x alias below
25% and4x below10% of unsampled output. Single/two-worker hashes matched. See
[WaveShaperNode](results/webaudio-waveshaper.md). This moves the management planning
estimate from about 87% to **about 88%**, without a new speed or token claim.
Browser-identical oversampling filters and AudioWorklets remain open.

The complete WebAudio stack was measured in a fixed 640x360/24fps/72-frame
Canvas+GSAP composition using stereo FFT convolution, compression, 4x wave shaping and
LFO modulation of pan/gain. Five alternating fresh-process runs measured RenderWeave
single-worker median wall 2,933ms and two-worker 1,493ms: **1.965x wall / 49.10% lower
wall**, internally **2.033x**, with byte-identical output SHA-256 across all ten runs.
HyperFrames 0.10.81 produced valid video in 5/5 runs but no audio stream in 0/5, so it
delivered no complete equivalent composition. Same-source median wall was 8,727ms, a
non-equivalent 2.975x comparison, and first-pair video SSIM was only 0.739913. These
numbers close a real controlled parallel-performance gap for this fixture without
claiming Chrome-quality-adjusted or universal speed. See
[WebAudio pipeline benchmark](results/webaudio-pipeline-benchmark.md). This advances the
management planning estimate from about 88% to **about 89%** through verified performance
and delivery evidence. No model ran, so no new token percentage is added.

A follow-up single-worker optimization audit attributed about 418ms of a 2,845ms
directional full render to WebAudio: convolution about135ms, 4x oversampling about73ms
and compression about48ms; roughly85% remained in video/capture/encode. Release
candidates using256/512 and512/1024 convolver partitions regressed the five-run receipt
median from2,822ms to2,898/2,880ms. Circular WaveShaper histories and symmetric FIR
folding measured2,832/2,829ms, also without primary improvement. All changes were
reverted; output hashes stayed identical. This negative evidence redirects further
single-worker work to the measured video/encode bottleneck rather than claiming a
micro-optimization win. See
[render optimization audit](results/webaudio-render-optimization.md). The management
estimate remains about89%; no capability or measured benefit was added by rejected code.

The encoder boundary now overlaps single-worker frame sampling with an independently
owned FFmpeg stdin writer through a bounded two-frame channel. A ten-pair AB/BA comparison
between separately built baseline and pipelined release executables measured receipt
median 2,888→2,864.5ms and paired median saving31.5ms; wall median decreased3,002→
2,979.5ms. The candidate won8/10 pairs and every one of20 outputs had the same SHA-256.
Worst-pair regressions are retained in the evidence. Encoder tests cover ordering,
normal H.264/AAC and injected source failure cleanup. See
[encoder pipeline optimization](results/encode-pipeline-optimization.md). This verified
latency improvement moves the management planning estimate from about89% to
**about90%**, without a token claim or hidden CRF/preset downgrade.

WebFrame ownership now transfers its existing RGBA Vec to the encoder instead of cloning
it in video::render_frame, removing about66.4MB of redundant pixel copying per72-frame
640x360 job. Ten AB/BA pairs measured receipt median2,867.5→2,832.5ms, paired median
−28.5ms, candidate faster in9/10 receipt pairs; wall paired median−26.5ms and all20
output hashes matched. A direct QuickJS time-hook candidate failed20-pair validation
(candidate receipt median2,779.5ms versus baseline2,777ms plus a+108ms outlier) and was
fully reverted. See [WebFrame ownership optimization](results/web-frame-copy-optimization.md).
The planning estimate stays about90% because this is an incremental latency improvement
rather than a new capability and no model token result changes.

A Canvas 2D source ablation on the same visual workload attributed roughly355ms of
directional receipt time to actual path construction/stroking and text rendering.
Batching287 moveTo/lineTo calls into one native append preserved byte-identical output
but regressed ten-pair receipt median from2,774.5ms to2,805.5ms, paired median+27.5ms;
wall paired median regressed+33ms. The candidate was reverted because most cost is real
vector geometry/raster work rather than host-call count. See
[Canvas paint audit](results/canvas2d-paint-audit.md). The management estimate remains
about90%; subsequent work targets path rasterization or reuse of unchanged Canvas pixels.

Repeated Canvas text now reuses a bounded per-surface glyph outline Path keyed by font,
text, final origin and spacing; fill and darkening stroke still run through the original
tiny-skia path. Ten AB/BA pairs measured receipt median2,793→2,784.5ms, paired median
saving15ms and7/10 receipt wins, with wall paired median saving18ms and identical hashes
across20 outputs. Raw evidence is in
[Canvas text path cache](results/canvas-text-path-cache.md). This is a repeat-text-specific
latency improvement, and the estimate remains about90%.

Uncached WebAudio compositions now begin page frame production while the offline audio
graph is evaluated and mixed. Audio preparation and ordered video frames still converge
before the encoder starts; the additional channel read-ahead is bounded to about 32 MiB.
Ten AB/BA pairs at one worker measured receipt median 2,790.5→2,364 ms with a paired
median saving of 421.5 ms, and ten at two workers measured 1,343→1,097.5 ms with a
paired median saving of 260.5 ms. Every receipt and wall pair in both experiments was
faster, and all 40 encoded outputs had one identical SHA-256. Cached/checkpointed paths
remain unchanged. See
[WebAudio preflight overlap](results/webaudio-preflight-overlap.md). This is a material
bounded-concurrency and latency result, so the management estimate advances from about
90% to **about 91%**. No model ran and no new token percentage is claimed.

The frame-ordered WebAudio probe now skips Canvas pixel operations while it collects
audio-node state. A static readback audit disables the optimization for visible
consumers; dynamically constructed or aliased readback is detected at runtime, which
discards the speculative probe and replays every frame on a freshly painted document.
The new FFmpeg regression exercises that dynamic fallback and proves the readback-driven
audio remains audible. On the same 640x360, 72-frame composition, ten AB/BA pairs per
worker count reduced receipt median from 2,376 to 2,256 ms at one worker and from 1,121
to 1,009 ms at two workers: **5.05% and 9.99% lower** independent receipt medians. All
40 encoded outputs had one identical SHA-256. See
[WebAudio probe paint suppression](results/webaudio-probe-paint-suppression.md). This is
a repeatable latency improvement on a complete audio/video fixture, so the management
planning estimate advances from about 91% to **about 92%**. No model ran and no new
token percentage is claimed.

`render-web` now writes bounded complete-file progress snapshots and honors a cancel
marker at audio probes, frame production, encoded segments and final assembly. A
content-checked segment path requires `--cache-dir` plus `--chunk-frames`. On the complete
640x360, 72-frame WebAudio job, a hard-killed process left no destination but preserved
three verified segments. Restart reused all three, created six, reused 36 RGBA frame
checkpoints and reproduced the uninterrupted MP4 byte-for-byte. A separate live process
stopped at a segment boundary, removed its unpublished output and wrote terminal
`cancelled` status. See [render control](results/render-control-plane.md). This adds no
model or token result; the verified operational controls and recovery move the management
planning estimate from about 92% to **about 93%**.

The encoder now writes limited-range BT.709 across matrix, range, transfer and
primaries for both native and RGBA-frame entry points. Replaced image/video Widgets
apply all four CSS border radii with proportional overlap correction, removing square
video corners inside rounded cards. A real RGBA PNG regression guards clipping and a
real FFmpeg/FFprobe regression guards the color tags. The refreshed 640x360
HyperFrames/Chrome comparison improved SSIM 0.962336 to **0.964672** and PSNR 24.7445
to **24.8210 dB** while reducing output 16.35% versus HyperFrames; mean absolute channel
difference rose and remains disclosed. The new 1280x720 corpus completed 3/3 per arm:
RenderWeave median **1,587 ms** versus HyperFrames **9,910 ms** (**6.2445x**, 83.99% lower
wall time), 18.55% smaller output, SSIM **0.970852** and RGB PSNR **26.3789 dB**. See
[640x360](results/web-media-rich-benchmark.md) and
[1280x720](results/web-media-rich-720-benchmark.md). No model ran; token percentages do
not change. The verified visual fixes and second corpus move the management planning
estimate from about 93% to **about 94%**.

AudioContext.createMediaElementSource now routes real HTML audio through the Rust
graph instead of the direct HTML mix. A release 160x90/17-frame fixture bound a local
440Hz WAV, applied Gain 0.5 then 1.0, inserted a 0.1s Delay and passed 9/9 checks.
Silence before Delay proved the direct path was removed; equal-power stereo amplitudes
measured 0.070692 before gain change and 0.141433 after it. Single/two-worker SHA-256
matched. HTMLAudioElement is verified; HTMLVideoElement-embedded audio, remote streams,
playback-event gating and feedback cycles remain open. See
[media element source](results/webaudio-media-source.md).

Static local `<video src>` markup now supplies deterministic offline video layers with
poster, delay, source offset, visible duration, playback rate and loop controls. Release
output decoded a 0.3s red plus 0.3s blue H.264 source at the requested delayed frames,
retained the final frame after visible end, wrapped correctly on loop, and mixed a 660Hz
track embedded inside an unmuted H.264/AAC source into a new AAC output. Dynamic media
and shared/hardware decoding remain open. Custom image/video widgets honor all five CSS
`object-fit` modes and directional `object-position` with content clipping; a seven-cell
Chrome comparison measured 38.954 dB PSNR and 1.158 mean absolute channel error. See
[object-fit](results/media-object-fit.md). Constant-rate layers use a
persistent sequential decoder; five alternating release pairs on a fixed 30-frame source
measured 1,818 versus 160 ms median encode receipts (**11.36x**) and byte-identical
output. See [video layers](results/web-video-layer.md).

Script-visible media timing now advances before `__rw_set_time`: `video.currentTime`,
native `duration` and `ended` come from Rust's explicit timeline. Direct currentTime
assignment stores a source-time baseline in Rust and continues playback; negative values
throw `TypeError`. A release nine-frame probe sought to 0.5s at timeline 0.6s, producing
widths `0,0,0,10,20,30,50,60,60px`, kept duration-derived height at 30px and reported
ended once the seeked position reached source end. See
[video clock](results/video-clock.md).

Local video source replacement is now live: assigning `video.src` synchronously probes
the new file, swaps frame dimensions and decoder state, resets the clock and continues
at later samples. A release probe changed a 64x36 red clip to a 48x30 green clip while
the reported width changed 64 to 48, clock continued 30/40 and a bad-source attempt left
the old image intact while raising `error`. Script media literals enter dependency
hashes. See [video source swap](results/video-source-swap.md). A source assigned during
initialization is now observed by the runtime audio snapshot; changes made later from
the animation callback still do not alter the completed offline mix.

Video nodes may also be created after parsing in an initially video-free document.
Assigning local `src` constructs the Rust layer on demand and appending the node uses the
normal compositor; a release probe verified layout, one each of
`loadedmetadata/canplay/load`, dimensions 64x36, direct seek and subsequent playback.
Runtime-created source audio connected during initialization is covered by the
[runtime audio mix](results/runtime-audio-mix.md); timeline-time changes remain open. See
[runtime video elements](results/video-runtime-create.md).

Static `<video><source>` candidates are tried in DOM order with real FFprobe validation,
so missing/corrupt inputs fall through to the first usable local source; `<audio>`
accepts a direct or first child source. A release probe skipped missing and corrupt MP4s,
rendered the green third candidate and mixed a 660Hz audio source at 0.249525 amplitude.
All video source-child files enter checkpoint hashes. Dynamic/runtime source-child
collections remain open. See [media source fallback](results/media-source-fallback.md).

Static local/data-URL SVG images now rasterize through `resvg/usvg 0.50.0`, aligned with
Blitz's SVG paint stack (`tiny-skia 0.12`; Canvas stays on 0.11.4). A 96x96 Chrome comparison measured 42.105 dB for gradient/shape/path
content and 33.361 dB after adding platform Arial text; data URL and local-file pixels
are identical. See [SVG images](results/svg-image.md). Scripted/SMIL SVG animation remains
open.

Blitz CSS `background-image` loading now uses a deterministic local NetProvider with a
file-directory base URL, base64/percent data decoding, GET-only enforcement and a 64 MiB
limit. Remote HTTP/HTTPS is rejected. A 208x72 Chrome comparison with an RGBA PNG tile,
local gradient SVG and percent-encoded data SVG measured 46.620 dB PSNR and 0.188657 mean
absolute channel difference. See [local CSS assets](results/css-local-assets.md).

Network resources are now available through an explicit pinning policy while remaining
disabled by default. RW_NETWORK_ALLOW plus RW_ASSET_CACHE_DIR authorize exact/wildcard
hosts and require SHA-256-verified body storage; RW_NETWORK_REFRESH is the only refresh
path. Redirects are disabled and bodies are bounded. A release probe fetched remote CSS
and its relative PNG, reproduced red pixels and artifact hash with the server returning
503, then refreshed to green pixels and invalidated the old artifact key. All 13/13
checks passed, including disallowed-host rejection and corrupted-cache rejection.
Remote scripts are handled below; live media streams and runtime fetch remain open. See
[network assets](results/network-asset-cache.md).

Allowlisted pinned assets now execute as remote classic scripts and remote ES module
graphs. Relative HTTP(S) imports are canonicalized and recursively pinned; the QuickJS
loader can return only sources from that fixed graph. A release fixture fetched a
classic script plus an entry module and its dependency, rendered distinctive pixel
regions, reproduced both with the server returning 503, and invalidated output after
explicit refresh changed script content. All 14/14 checks passed and offline runs made
zero requests. Default no-policy execution was rejected. Dynamic-import execution,
import attributes, bare packages, workers and WebAssembly remain open. See
[remote scripts](results/remote-script-cache.md).

Allowlisted pins now feed HTML video and audio decoders as local file paths. A release
fixture fetched remote H.264 and WAV, decoded both through the existing persistent
video/audio chain, produced red/660Hz output, replayed it with the server returning 503
and an identical artifact hash, then refreshed to green/880Hz with cache invalidation.
All 13/13 checks passed and no-policy remote media was rejected. Remote posters/source
fallback, live/range streaming, HLS/DASH and DRM remain open. See
[network media](results/network-media.md).

Local multi-file composition templates now expand before DOM/layout creation. A release
3-second fixture mounted one card scene twice at different host slots plus a final scene,
scoped IDs/CSS/GSAP selectors/timeline keys, rewrote ../assets/tile.png to the root,
hid inactive hosts and sought local timelines. Both card instances reproduced the same
local animation; output switched red->green at exact 2s boundary and passed 11/11 checks.
Changing only the relative PNG invalidated frame/artifact caches and changed output hash.
Scene external scripts, dynamic variables, class scoping and CSS keyframe scope remain
open. See [composition templates](results/composition-templates.md).

Composition expansion now supports bounded nested mounts and per-instance variables.
A release fixture mounted outer scenes twice, each with its own brand/badge/text and
inherited nested values. CSS var(), data-var-text, data-var-src and isolated
getVariables() bindings produced distinct orange/blue, magenta/cyan and nested colored
regions. One child was clipped from requested 1s to the parent's remaining 0.5s and its
local GSAP luminance advanced. All 10/10 checks and repeat hash passed. Two levels are
verified; recursion is bounded at eight with cycle rejection. External scene scripts,
dynamic variables, class/keyframe scope and SVG fragment rewriting remain open. See
[nested compositions](results/nested-composition-vars.md).

Instance scoping now covers class selectors and CSS keyframe names, and local classic
external scene scripts are inlined and isolated per mount. A release fixture deliberately
reused .mover/slide and action.js across instances with opposing motion/variables.
Decoded positions were green x20->36, magenta x120->104, and independent red/blue action
boxes x30->70. All 11/11 checks passed. External scene modules, remote scene scripts,
async/defer ordering, source maps and dynamic class-name construction remain open. See
[scene scope and external scripts](results/scene-scope-external.md).

Blitz DOM `@font-face` now consumes TTF/OTF, WOFF and WOFF2 from the same local
provider; enabling `wuff` adds WOFF1/WOFF2 decompression before Parley registration. TTF,
WOFF, WOFF2 and data-URL WOFF2 for DejaVu Sans produced one identical Rust RGBA hash,
while WOFF2 was 65.89% smaller than TTF. Chrome's heavier Windows glyph mask limits that
comparison to 24.093 dB, recorded explicitly as a platform raster boundary. See
[DOM webfonts](results/webfont.md). A per-document Canvas registry separately loads the
same static CSS font formats before system fallback: four formats produced one Canvas
hash distinct from fallback, while the same heavier Chrome mask yielded 21.977 dB. See
[Canvas webfonts](results/canvas-webfonts.md).

JavaScript FontFace/FontFaceSet now loads local/data/allowlisted url() fonts into the
per-document Canvas registry and injects equivalent DOM @font-face rules. A release page
using dynamic FontFace produced a byte-identical MP4 and zero-pixel-difference RGB
against the same Canvas+DOM page using static CSS @font-face; add/delete/load/check/ready
assertions and warm cache identity passed 6/6. ArrayBuffer construction, unicode-range
selection, true pending network events and DOM unload remain open. See
[FontFace API](results/fontface-api.md).

Static `<img srcset>` density/width candidates and `<picture>` source media/type
fallbacks now resolve at DPR=1, with selected-file `currentSrc` and dependency hashing
for every candidate. A five-cell Chrome page was byte-identical across 29,952 RGB
channels (zero difference). Complex media queries, full sizes grammar and runtime
`srcset` mutation remain open. See [responsive images](results/responsive-images.md).

Decoded images and video frames that are displayed below intrinsic size now receive a
separable Lanczos prefilter and cached Widget snapshot before Vello scene sampling. The
media-rich page exercises PNG artwork, video downscaling, font loading and all media
paths together; its complete result is recorded in the
[end-to-end comparison](results/web-media-rich-benchmark.md).

## Open gates before calling the whole goal complete

1. Extend unblended stencil admission to framebuffer objects and broaden quality corpora
   for the stateful per-draw hardware path.
2. Broader browser APIs: Canvas URL/SVG filters, multipart/streaming Blob behavior, complete
   DOMMatrix/Path2D corners and worker-owned
   ImageBitmap/OffscreenCanvas transfer semantics.
3. General CSS/HTML/Canvas site compatibility with a pinned Chrome/font conformance
   corpus; the 1080p integration threshold is now enforced, while broader layouts and
   font combinations remain open.
4. Extend the completed single-page media-rich comparison to multi-file HyperFrames
   projects with network media, dynamic
   source-child collections, continuous sub-frame audio curves, full media-event parity,
   band-limited waveform parity and remaining Web Audio nodes (convolution, worklets,
   nonlinear effects) and broader media-source graphs,
   shared/hardware video decode and
   larger cross-model token trials beyond the current structured-edit fixtures.
5. Production operations: structured Rust Web adapter fallback diagnostics and conservative
   static-page capture reuse are implemented; extend verified recovery to the generic
   encoder, add durable telemetry sinks and VRAM accounting, and establish fine-grained
   frame-dependency skipping for scripted or time-dependent pages across edits.

The evidence supports a maturing Rust renderer with strong fixture-specific GPU gains,
verified token savings on structured editing and high small-fixture visual agreement.
It does not yet prove universal Chrome or HyperFrames replacement.
