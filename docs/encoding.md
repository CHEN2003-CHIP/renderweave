# Streaming H.264 encoding

`renderweave-encode` connects the reusable native RGBA frame buffer directly to an
FFmpeg child process through stdin. Frames are never serialized as PNGs or temporary
image sequences. FFmpeg receives raw RGBA frames, converts to `yuv420p`, encodes H.264
with `libx264`, writes a fast-start MP4 to a unique temporary file, and only publishes
the destination after a successful exit.

Requirements:

- FFmpeg available as `ffmpeg`, through `--ffmpeg <path>`, or on `PATH`.
- Even canvas width and height because H.264 `yuv420p` requires even edges.
- CRF from 0 through 51; the default is 18 with the `medium` preset.

```sh
rweave encode --scene poster.scene.json --output poster.mp4 \
  --preset medium --crf 18
```

The command reports frames, output bytes and wall-clock encode time. Starting failure,
frame-pipe failure, FFmpeg failure and publication failure are typed separately. Partial
temporary files are removed on failure.

Current scope is a video-only MP4. Alpha is not preserved by `yuv420p`, audio muxing and
hardware encoders are later adapters. Visual equality and compressed bitstream equality
are separate contracts: a fixed FFmpeg build and arguments should be recorded when
reproducing encoded bytes.

On 2026-12-29, a real FFmpeg 9.1 end-to-end verification imported
`fixtures/html/poster.html` (including its CSS keyframe animation) to a 160x100, 10 fps scene and produced a 10-frame H.264 MP4.
`ffprobe` confirmed `h264`, `160x100`, `10/1` and `nb_frames=10`; the CLI reported 2,519
bytes and 74 ms. This small fixture proves the pipeline and is not a speed comparison.
