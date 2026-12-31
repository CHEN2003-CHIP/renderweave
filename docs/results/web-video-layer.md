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

FFmpeg/FFprobe probe dimensions and duration when the document is created. Each changed
sample time is decoded with an accurate input seek to straight RGBA, premultiplied by the
runtime image registry and attached to the existing `<video>` widget. The previous
video-owned image allocation is released after replacement. Video source and poster
content are included in the frame-checkpoint dependency hash.

`render_web` passes its `ffmpeg` executable through to the video-layer decoder. Preview
and direct document entry points use `RW_FFMPEG` when set, otherwise `ffmpeg` from
`PATH`. The `HTMLVideoElement` wrapper exposes dimensions, ready state and play/pause
methods. Its `currentTime` field is a JavaScript-side shim and does not advance
automatically; explicit offline sampling is driven by `__rw_set_time(seconds)`.

This is an offline media layer, not a browser media engine. Dynamic video insertion,
network/Blob media, DRM/adaptive streaming, `<source>` selection, video tracks outside
HTML markup, CSS `object-fit`/`object-position`, persistent high-performance decoding and
real-time `currentTime` synchronization remain open.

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

Raw release output is in [web-video-layer.json](web-video-layer.json). Timings in that
file are single small CLI runs, not a general speed claim; this stage adds no model-token
measurement.
