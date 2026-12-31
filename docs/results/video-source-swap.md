# Dynamic local video source replacement

Assigning `HTMLVideoElement.src` in page JavaScript now replaces the Rust video layer,
not only the DOM attribute. The setter resolves and probes the new local file
synchronously, swaps dimensions and metadata, discards the old decoder/frame cache,
resets `currentTime` to zero and attaches a new frame at the current explicit timeline
position. The next samples continue playing the new source from that baseline.

On success the wrapper updates `__imageId`, `videoWidth`, `videoHeight`, dispatches
`loadedmetadata`, `canplay` and `load` through a microtask, and immediately exposes the
new intrinsic dimensions to CSS/layout reads. A missing or invalid replacement emits an
`error` event. Rust validates the replacement before mutating the layer, so the existing
widget remains visible until a valid source is installed.

Media literal strings ending in `.mp4`, `.m4v`, `.mov`, `.webm` or `.mkv` are extracted
from the page source and included in recursive frame-checkpoint dependency hashes. This
covers direct script assignments such as `video.src = 'clip-b.mp4'`; dynamically
constructed paths still require explicit cache invalidation or a fresh cache directory.

This changes the visual layer. Offline HTML audio mixing is still planned from static
audio/video markup before scripts execute, so audio newly introduced by a dynamic source
assignment requires a separate static `<audio>` declaration or external `--audio` track.

## Release evidence

`python scripts/video_source_swap_probe.py --cli target/release/rweave.exe` generates two
H.264 clips: 64x36 red for 0.6s and 48x30 green for 0.4s. The 64x36 video starts at 0.1s.
At 0.2s the page assigns a missing source; at 0.4s it assigns `b.mp4`. The hook maps
`videoWidth` to a yellow bar, `currentTime * 100` to a blue bar and the seen error event
to a magenta indicator.

| Time | Video | Reported width | Clock bar | Error event seen |
|---:|---|---:|---:|---|
| 0.0s | black before delay | 64 | 0px | false |
| 0.1s | red | 64 | 0px | false |
| 0.2s | red | 64 | 10px | false |
| 0.3s | red retained after bad source | 64 | 20px | true |
| 0.4s | green after valid swap | **48** | **30px** | true |
| 0.5s | green | 48 | 40px | true |
| 0.6s | green clamped at new source end | 48 | 40px | true |

The 0.4s frame proves the new clip, dimensions and reset clock take effect together;
later frames prove the replacement source continues playback. The missing-source attempt
does not corrupt or hide the existing red video.

The release MP4 is 2,208 bytes and the CLI receipt reports 301 ms for this single small
job. Raw frames and wall time are in [video-source-swap.json](video-source-swap.json).
This is functional evidence and adds no performance or model-token claim.
