# Scripted Web videos through CLI and MCP

The scripted Rust Web Runtime now has a complete single-frame-to-video product path.
`rweave render-web` and MCP `render_web` sample a page at explicit integer frame times,
stream tight RGBA8 frames into FFmpeg and atomically publish an H.264 MP4.

## Interface

```powershell
rweave render-web `
  --input page.html --output video.mp4 `
  --width 1280 --height 720 --fps 30 --frames 30 `
  --preset medium --crf 18
```

MCP `render_web` accepts the same fields plus optional `ffmpeg`, external `audio` and
`cache_dir`.
Page time hook convention:

```js
globalThis.__rw_set_time = seconds => { /* update scene objects */ };
```

Before every frame, the host calls the hook when present, then calls Rust
`render_at_time(index / fps)` with the identical timestamp. Static/CSS pages need no hook.
The CLI and MCP do not modify their own process environment; native GPU admission remains
controlled by the server/process `RW_GPU_FRAGMENTS`, `RW_GPU_DEFER_BLEND` settings.

The encoder boundary is shared rather than duplicated in the two adapters.
`renderweave_encode::encode_rgba_frames` validates even dimensions, positive frame count
and frame rate, tight RGBA byte length, creates one FFmpeg process, writes frames in order,
checks the encoder exit status and atomically replaces the final MP4 only after success.
Temporary files are removed on source, pipe, encoder or publish failure.

## Actual GPU render result

A scripted transparent-PBR Three.js page was rendered by the release CLI with
`RW_GPU_FRAGMENTS=1` and `RW_GPU_DEFER_BLEND=1`:

```json
{"artifact_cache_hit":false,"bytes":4776,"cache_hits":0,"cache_misses":0,"elapsed_ms":830,"fps":10,"frames":4,"height":90,"width":160,"workers":2}
```

`ffprobe -count_frames` decoded the artifact as:

```json
{"codec_name":"h264","width":160,"height":90,"r_frame_rate":"10/1","nb_read_frames":"4"}
```

This is an end-to-end smoke spanning scripted module loading, Rust WebGL/Three.js,
resident native blending, per-frame page updates, complete RGBA output, FFmpeg piping and
MP4 publication. It is not a HyperFrames TCO benchmark and does not claim the Rust runtime
is the default video backend.

The four-frame artifact had SHA-256
`48f294343368ea1e4f7fa3f79a436089165fd408469f3853dfb6cd117720a02a`. Encoding the same
page with one or two workers produced identical MP4 bytes.

## Ordered parallel page workers

`workers > 1` constructs independent Rust Web documents in scoped threads. Each worker
samples its assigned absolute timestamps; a bounded channel limits read-ahead and the
encoder callback reorders frames by index before writing. No mutable document is shared.
On `fixtures/web/parallel-test.html`, whose hook computes positions solely from absolute
seconds, 60-frame/160x100/10 fps CLI trials measured 119, 76, 78 ms with one worker and
64, 65, 67 ms with four workers: median **78 versus 65 ms (1.20x)**. Every MP4 was 3,934
bytes and decoded to 60 H.264 frames; one- and four-worker SHA-256 were both
`9c2d3cd4cb64ce169b64c0ef2bfd6215975592d09f420d0b922ae4779b439883`. This light page is
startup dominated, so the modest gain is reported without extrapolating linear scaling.
Raw samples are in [web-video-workers.json](web-video-workers.json).

## Verified resumable frame checkpoints

Supplying `--cache-dir` / MCP `cache_dir` enables LZ4-compressed RGBA8 checkpoints. Each
key is SHA-256 over page source, dimensions, FPS, frame index, cache format version and the
three GPU environment controls. A frame is written atomically only after rendering returns
the exact RGBA byte count. Reads verify magic, dimensions, decompressed length and SHA-256
of raw pixels; a corrupt entry is a miss and is repaired. Workers check the cache before
constructing a document, so fully cached assignments avoid both document initialization
and rendering. Encoder output remains ordered.

`RgbaCache` defaults to 100,000 entries / 8 GiB of compressed frame files and shares a
cross-worker LRU index; writes evict least-recently-used files. Callers can supply custom
limits through `RgbaCache::open_with_limits`.

Three cold/warm pairs on the 60-frame light page measured cold `92, 88, 89 ms` and warm
`71, 70, 71 ms`: median **89 -> 71 ms (1.25x)**. Every warm run reported **60 hits, 0
misses**, and each cold/warm pair had the same MP4 SHA-256. The checkpoint directory held
60 files totaling 19,475 bytes. FFmpeg encoding limits this light render's gain.

For the scripted GPU transparent-PBR page at 160x90/4 frames, cold took **914 ms** with
4 misses, while the restart took **81 ms** with 4 hits and no misses, an **11.28x**
end-to-end improvement. Both MP4s had SHA-256
`48f294343368ea1e4f7fa3f79a436089165fd408469f3853dfb6cd117720a02a`; four checkpoints used
23,988 bytes. The restart skips Three module execution, GPU pipeline construction and all
four frame renders, then streams cached frames through FFmpeg. Raw measurements are in
[web-video-checkpoints.json](web-video-checkpoints.json).

Frame checkpoints alone resume rendering, not a terminated single FFmpeg encode. With
`--chunk-frames`, independently encoded segments add a second recovery boundary; the
later [render control probe](render-control-plane.md) hard-kills a job and verifies reuse
of its published segments with byte-identical output. Page source changes invalidate the full video;
local `<script src>` files, literal static/dynamic module imports and local `<img src>`
files are recursively fingerprinted relative to the HTML input directory. Remote/data
dependencies retain the runtime's existing unsupported/diagnostic behaviour. Missing
local files add a distinct marker, so deleting or adding a dependency cannot reuse an
older artifact.

### Completed encoded-artifact cache

The same cache directory also stores fully completed MP4 artifacts and a SHA-256 sidecar.
The artifact key includes the page/frame cache base, preset, CRF, audio contents and the
FFmpeg executable path, file length and modification timestamp. On lookup, both files and
the complete MP4 checksum plus `ftyp` must validate before the cached artifact is copied
atomically to the requested output. Artifact hashing and publishing use 64 KiB streaming
buffers, so memory use is independent of video size. Missing, corrupt or configuration-mismatched artifacts
fall back to normal frame/FFmpeg processing and replace the entry only after success.

Three cold/warm pairs on the 60-frame light page measured cold `89, 91, 106 ms` and warm
`2, 2, 2 ms`: median **91 -> 2 ms (45.5x)**. Every warm receipt reported
`artifact_cache_hit=true`; cold and warm MP4 SHA-256 matched. The GPU transparent-PBR
four-frame job fell from **935 ms to 2 ms (467.5x)** with the identical
`48f294...a02a` artifact. These warm timings measure verified cache copy time and do not
include any render or FFmpeg work. Raw records are in
[web-video-artifact-cache.json](web-video-artifact-cache.json).

Frame checkpoints and completed artifacts are distinct: a mid-render or encoder failure
can reuse verified RGBA checkpoints; a successful unchanged job can reuse the verified
encoded MP4 directly. Changes to any keyed input correctly require recomputation.
The generic frame cache uses an LRU budget. Encoded MP4 artifacts use a separate bounded
policy: at most 256 completed artifacts / 32 GiB, oldest modification time pruned first
with paired SHA-256 sidecars. The currently written/reused key is protected from that
pruning pass.

## Validation and payload

- CLI release tests pass 12/12; `render_web_streams_scripted_frames_to_mp4` invokes the
  real binary with repository FFmpeg 9.1, checks `ftyp`, then succeeds a full FFmpeg decode.
- MCP release protocol tests start the real stdio server, discover eight tools and execute
  `render_web` with two workers inside the same session; the returned MP4 is read and checked for `ftyp`.
- One complete JSON-RPC `render_web` request plus the compact receipt above is 374 bytes
  and **119 `cl100k_base` tokens**. This is deterministic protocol payload accounting only;
  it does not include model prompts/reasoning or constitute a new model trial.
- `cargo run --release -q -p renderweave-bench` reports
  `web_render_tool_bytes=374` and `web_render_tool_tokens=119` under `agent_payload`.

The generic non-segmented encoder still restarts its single FFmpeg process after a kill.
The scripted Web path provides killed-process recovery when `--cache-dir` and
`--chunk-frames` are both supplied, as well as the `--progress-file` and `--cancel-file`
controls documented in [render control](render-control-plane.md). Frame-cache reuse across
arbitrary source edits remains invalidated by content keys. Existing semantic-patch/MCP
model token results are unchanged.
