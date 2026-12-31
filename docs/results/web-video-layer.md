# Local MP4 video layers in scripted Web video

Static local `<video src>` elements are now deterministic visual sources in the Rust
WebRuntime. The element is backed by the same premultiplied decoded-image widget used
by `<img>`, so CSS box sizing and compositing share the existing Blitz/Vello path.
Unmuted video containers are also discovered by the offline audio timeline, allowing
their embedded audio to be mixed with `<audio>` and external `--audio`.

## Authoring contract

- `src`: local MP4 or another format supported by the configured FFmpeg build. Remote,
  Blob and data URLs are rejected.
- `poster`: optional local image displayed before `data-start` when no video frame has
  been sampled yet.
- `data-start` / `data-start-ms`: timeline delay; default zero.
- `data-offset` / `data-offset-ms`: source seek offset; default zero.
- `data-duration` / `data-duration-ms`: visible timeline duration. The last sampled
  frame remains visible after this duration, matching normal ended-video behavior.
- `data-playback-rate`: positive playback multiplier; default one.
- `loop`: wraps source time using the probed container duration after applying offset,
  delay, rate and visible duration.

FFmpeg/FFprobe probe dimensions, duration and frame-rate metadata when the document is
created. Constant-frame-rate video keeps one persistent FFmpeg decoder per document and
layer, reads changed frame indices sequentially, and restarts on loop wrap or backward
seek. Variable-frame-rate media and `RW_VIDEO_DECODER=oneshot` use timestamp-accurate
one-shot input seeks. Decoded straight RGBA is premultiplied by the runtime image
registry and attached to the existing `<video>` widget; the previous video-owned image
allocation is released after replacement. Video source and poster content are included
in the frame-checkpoint dependency hash.

`render_web` passes its `ffmpeg` executable through to the video-layer decoder. Preview
and direct document entry points use `RW_FFMPEG` when set, otherwise `ffmpeg` from
`PATH`. The `HTMLVideoElement` wrapper exposes dimensions, ready state and play/pause
methods. Rust synchronizes `currentTime`, `duration` and `ended` state before each
`__rw_set_time(seconds)` callback. Direct `currentTime` assignment stores a seek baseline
in Rust and resumes the layer from that source position. See [video clock](video-clock.md).

This is an offline media layer, not a browser media engine. Runtime creation/insertion
of new video elements, network/Blob media, DRM/adaptive streaming, `<source>` selection, video tracks outside
HTML markup, indexed random-access seeking, shared decoding across workers and zero-copy
hardware decode remain open.

## Release evidence

`python scripts/video_layer_probe.py --cli target/release/rweave.exe` generates two
small H.264 clips with FFmpeg 9.1 and runs release `rweave render-web`.

The first source is 64x36 at 10fps: red for 0.3s followed by blue for 0.3s. The page
uses `data-start="0.2" data-duration="0.3" muted`. Across seven output frames, decoded
center colors were:

```text
t=0.0  0,0,0       transparent black
t=0.1  0,0,0       transparent black
t=0.2  236,65,66   red
t=0.3  236,65,66   red
t=0.4  236,65,66   red
t=0.5  34,96,233   blue
t=0.6  34,96,233   blue retained after visible duration
```

The release receipt reports 1,788 bytes, seven frames and 64x36 output. The second
page loops the same source for 0.9s. Ten decoded center-color classes were
`red×3, blue×3, red×3, blue×1`, proving repeat playback beyond the first source pass;
its receipt reports 1,901 bytes.

A third 64x36 source contains 0.6s of green H.264 plus a 660Hz AAC track. An unmuted
`<video>` produced a 7,550-byte MP4, and FFmpeg decoded 19,200 mono 48kHz samples (0.4s)
with 660Hz amplitude 0.124886. This verifies that a video container's audio enters the
same offline mix path as standalone `<audio>`.

## Persistent decoder benchmark

The same probe generates a 64x36, 10fps, three-second `testsrc2` H.264 source and renders
30 frames. It alternates five `oneshot` and five persistent runs, recording the CLI's
inside-encode elapsed time, external process wall time and MP4 SHA-256.

| Path | Median encode receipt | Median external wall | Output |
|---|---:|---:|---|
| One FFmpeg process per changed frame | 1,818 ms | 1,895.1 ms | 30 frames |
| Persistent sequential decoder | **160 ms** | **246.5 ms** | same 30 frames |

The inside-encode median is **11.36x faster**, reducing latency **91.20%**. End-to-end
CLI wall time is **7.69x faster**, reducing latency **86.99%**. All ten output files have
SHA-256 `773a6678a51b3c55...`; persistent and one-shot paths are byte-identical on this
workload. This is process-spawn-dominated small-video evidence on one machine, not a
claim about hardware decode or every codec/worker configuration.

Raw release output is in [web-video-layer.json](web-video-layer.json). Timings in that
file come from the stated fixed runs; this stage adds no model-token measurement.
