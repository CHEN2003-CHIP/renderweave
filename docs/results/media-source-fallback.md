# Static video/audio source-child fallback

Static `<video>` and `<audio>` elements can now declare local `<source src>` children.
For a video without a usable direct `src`, Rust evaluates the direct source first (when
present) and then child sources in DOM order. Each candidate is resolved locally and
actually probed with FFprobe; missing, unreadable or unsupported candidates are skipped
until one succeeds. The declared `type` is descriptive because the configured FFmpeg
support is the authority. If every candidate fails, the last resolution/probe error is
returned.

Audio timelines accept the direct `src` or the first non-empty local child `source`.
Audio does not attempt multiple fallback tracks: FFmpeg receives the selected file, and
an invalid selection fails the mix explicitly. A muted video is omitted from audio
planning while its visual source fallback still runs independently.

All static `video source[src]` files are added to recursive frame-checkpoint dependency
hashes, including candidates that were not selected. This ensures changes to a fallback
media set invalidate checkpoints even when execution chooses a different candidate.

Runtime-created `<source>` collections and dynamic source switching among child nodes
remain open; runtime elements can assign a direct local `video.src` today.

## Release evidence

`python scripts/media_source_fallback_probe.py --cli target/release/rweave.exe` builds a
muted video with this ordered candidate list:

1. `missing.mp4`, which does not exist.
2. `bad.mp4`, containing invalid bytes.
3. `good.mp4`, a 48x30 green H.264 clip for 0.4s.

A separate `<audio><source src="tone.wav" type="audio/wav">` supplies a 0.4-second mono
660Hz sine at amplitude 0.25.

The release command produced a 6,399-byte MP4 with four green center pixels
`[32,195,92]`, proving that the two invalid candidates were skipped. FFmpeg decoded
19,200 mono 48kHz samples (0.4s) with 660Hz amplitude **0.249525**, proving the audio
source child entered the offline mix. The single CLI receipt reports 308 ms.

Raw data is in [media-source-fallback.json](media-source-fallback.json). This is
functional evidence and adds no performance or model-token claim.
