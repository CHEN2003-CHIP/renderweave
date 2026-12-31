# Runtime-created video elements

An initially video-free document can now create a video layer from JavaScript. When
`document.createElement('video').src` is assigned a local file, WebDocument creates and
stores a `VideoLayer`, probes the source with FFprobe, registers the first RGB frame and
attaches the normal decoded-media widget to the video node. Appending that node to the
DOM then lays it out and paints through the same Vello, persistent decode, media clock,
seek and `object-fit` paths as static `<video>` markup.

This works even though no video layer existed during HTML initialization: video tool
paths and the document base directory are retained for later creation. Runtime-created
layers start with the normal defaults: delay/offset zero, native duration, rate one, no
loop and no poster. Static timing attributes are parsed for markup-created layers;
replacement of an existing markup layer preserves its configured timing.

The same successful `src` setter updates `videoWidth`/`videoHeight` immediately and
dispatches `loadedmetadata`, `canplay` and `load` through a microtask. Bad sources emit
`error`. A runtime-created video can be seeked through `video.currentTime`, read by
`__rw_set_time`, styled with CSS and decoded persistently.

Runtime creation currently applies to the visual video layer. Audio tracks in newly
created or dynamically assigned video elements are not inserted into the offline audio
mix, which is planned from static markup before scripts execute.

## Release evidence

`python scripts/video_runtime_create_probe.py --cli target/release/rweave.exe` uses an
HTML page containing no `<video>` markup. Its classic script:

1. Creates a video element and attaches metadata/canplay/load listeners.
2. Assigns the local 64x36 red H.264 source.
3. Sets absolute position/size and appends it to `document.body`.
4. Requires all three events exactly once and `videoWidth === 64`.
5. At timeline 0.2s sets `video.currentTime = 0.4`.

Five 80x70 frames at 10fps decoded from the release MP4 were:

| Time | Red video center | Script-visible clock | Reported videoWidth |
|---:|---|---:|---:|
| 0.0s | yes | 0px | 64 |
| 0.1s | yes | 10px | 64 |
| 0.2s | yes | 40px after seek | 64 |
| 0.3s | yes | 50px | 64 |
| 0.4s | yes | 60px | 64 |

The release output is 2,061 bytes and the CLI receipt reports 222 ms for this single
small job. Raw results are in [video-runtime-create.json](video-runtime-create.json).
This is functional evidence and adds no performance or model-token claim.
