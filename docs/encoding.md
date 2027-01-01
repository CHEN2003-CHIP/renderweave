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
- Optional `--audio input.wav` is muxed as AAC and trimmed to the video duration.

Run `rweave doctor [--ffmpeg PATH]` for the machine-readable `renderweave.doctor.v1`
preflight report. It identifies the binary version and target platform, summarizes the
compiled rendering and module capabilities, lists known unsupported module boundaries,
and checks the FFmpeg version plus the `libx264` and `aac` encoder rows. Missing
dependencies are reported as JSON diagnostics with a successful doctor exit, suitable
for agent installation checks. The original `ffmpeg_available`, `ffmpeg_version`,
`libx264_available` and `ffmpeg` fields remain available; `aac_available` is additive.
These flags describe the installed dependency and declared Rust capability subset, not
arbitrary Chrome or HyperFrames compatibility.

```sh
rweave encode --scene poster.scene.json --output poster.mp4 \
  --preset medium --crf 18
```

For the native HTML subset, `render-html` performs import, capability validation,
rasterization and encoding in one command without writing an intermediate Scene:

```sh
rweave render-html --input poster.html --output poster.mp4 \
  --width 1920 --height 1080 --fps 30 --duration-us 5000000
```

The command reports frames, output bytes and wall-clock encode time. Starting failure,
frame-pipe failure, FFmpeg failure and publication failure are typed separately. Partial
temporary files are removed on failure.

The default output is video-only; optional external audio is currently muxed from a file,
not authored in the Scene graph. Scripted Web video separately supports offline local
HTML `<audio>` timelines; see [web audio mixing](results/web-audio-mix.md). Alpha is not preserved by `yuv420p`; live/native audio graphs,
offset/looping and hardware encoders are later adapters. Visual equality and compressed bitstream equality
are separate contracts: a fixed FFmpeg build and arguments should be recorded when
reproducing encoded bytes.

On 2026-12-29, a real FFmpeg 9.1 end-to-end verification imported
`fixtures/html/poster.html` (including its CSS keyframe animation) to a 160x100, 10 fps scene and produced a 10-frame H.264 MP4.
`ffprobe` confirmed `h264`, `160x100`, `10/1` and `nb_frames=10`; the CLI reported 2,519
bytes and 74 ms. This small fixture proves the pipeline and is not a speed comparison.
The unified `render-html` path on the same fixture produced 2,519 bytes and reported 68 ms
for the encoder phase.
