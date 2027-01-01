# Render progress, cancellation and crash-safe segment resume

Long renders previously exposed progress only in the final JSON receipt. A caller could
stop a process, but the renderer had no cooperative cancellation boundary. The chunked
encoder already wrote independently encoded, SHA-256-verified segments, but hard-kill
recovery had not been exercised as a product contract and no live status artifact made
that recovery observable.

## Change

`render-web` now accepts two optional paths:

- `--progress-file PATH` writes a complete JSON snapshot before work starts, at phase
  changes, at most about ten times per second while frames advance, and at the terminal
  `completed`, `failed` or `cancelled` state. Updates use a temporary file and replace the
  requested snapshot only with complete JSON; a reader can treat a transient missing
  Windows replacement as stale and retry.
- `--cancel-file PATH` treats creation of the marker as a cooperative stop request. It is
  checked before the job and artifact-cache publication, for every audio-probe sample,
  before producing or loading a frame, before each independently encoded segment and
  before final assembly.

The snapshot schema is `renderweave.render-progress.v1`. It reports `state`, `phase`,
`frames_total`, `frames_ready`, `elapsed_ms`, the cancellation path and optional error.
Terminal success adds encoded bytes, frame-cache hits/misses, artifact-cache hit and
segment reuse counts. `frames_ready` counts produced frames that are ready for the
encoder, including verified checkpoints and frames prepared ahead in worker channels; it
is not an encoded-frame counter. Snapshots are coalesced, so it may lag actual progress
by up to the update interval. The last snapshot is always written on completion or
failure.

Progress and cancellation paths must differ from the output and from each other. Failure
to write the initial progress snapshot is reported before rendering begins. Later
telemetry failures do not alter encoded pixels or publication semantics.

Cancellation removes unpublished FFmpeg output and never publishes the destination. It
is cooperative at the boundaries above: an in-flight frame rasterization, audio-graph
sample evaluation or FFmpeg drain is allowed to reach its safe boundary. Audio mixing is
therefore not preempted mid-buffer.

Segment manifests now canonicalize every segment and write forward-slash paths before
handing the list to FFmpeg. This removes dependence on the child process working
directory and fixes chunked MCP renders that previously failed while the same path
succeeded through the CLI. The real stdio MCP protocol test covers the chunked path.

## Hard-kill recovery gate

The probe runs the complete 640x360, 24 fps, 72-frame WebAudio composition at medium H.264,
CRF 18, two workers and eight-frame independent segments. It first records an
uninterrupted reference. A second process is terminated as a tree after at least two
verified segments exist. The final destination is still absent after termination. The
same command then restarts against the same cache directory.

Final release binary SHA-256:
`9f13203eb064ca3c933f371734836f07e714479b7b4ed3e38383c12c6b32df1d`.

| Observation | Uninterrupted reference | After hard kill and restart |
|---|---:|---:|
| Process elapsed | 1,827 ms | 1,353 ms |
| Receipt encode elapsed | 1,708 ms | 1,247 ms |
| Frame-cache hits / misses | 0 / 72 | 36 / 36 |
| Segments reused / created | 0 / 9 | **3 / 6** |
| Output bytes | 365,538 | 365,538 |
| Output SHA-256 | `dd34d80d...54b3df` | `dd34d80d...54b3df` |

The live status observed 13 ready frames at 582 ms when termination began. Three verified
segments survived on disk, one hidden temporary file from the interrupted next segment
remained ignored by lookup, and the destination did not exist. The restart reused all
three verified segments and 36 RGBA checkpoints, created the remaining six segments and
reproduced the uninterrupted MP4 byte-for-byte. The elapsed
differences are one observed recovery scenario, not a paired performance claim.

## Live-cancellation gate

A separate fresh process received the same workload and cancellation path. Once at least
one segment was complete and the status file reported `running`, the probe created the
cancel marker. The process exited unsuccessfully with `render cancelled`, left no final
output and wrote this terminal snapshot at 629 ms:

```json
{
  "state": "cancelled",
  "phase": "cancelled",
  "frames_total": 72,
  "frames_ready": 14,
  "error": "render cancelled"
}
```

Progress before the marker reported 12 ready frames and phase `encoding` at 568 ms.
Both the automated real-FFmpeg CLI test and this live probe cover cancellation; the test
also rejects progress/output path collisions.

## Reproduction and boundary

After building `target/release/rweave.exe` and installing the repository FFmpeg and GSAP
dependencies:

```sh
node scripts/render_control_probe.mjs \
  --binary target/release/rweave.exe \
  --work-dir target/bench/render-control-final2 \
  --result target/bench/render-control-final2.json
```

The probe writes all receipts, snapshots, hashes, kill timing and five boolean checks to
[render-control-plane.json](render-control-plane.json). It is a Windows process-tree kill
on Windows and a direct child kill on Unix; the checked evidence is from Windows. The
segmented path requires `--cache-dir` plus `--chunk-frames`. A killed non-segmented job
can still reuse RGBA checkpoints but restarts the single FFmpeg encode. Cancellation is
not instantaneous preemption, and live progress is best-effort after its initial write.

No language model ran, so this stage adds no token percentage. The verified operational
controls and crash recovery advance the management planning estimate from about **92%
to about 93%**.
