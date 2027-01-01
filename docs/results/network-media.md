# Pinned remote HTML video and audio

The explicit allowlist/pin policy now covers HTML media sources. A local or remote
video/audio/poster reference resolves to a local file path; HTTP(S) first flows through
the SHA-256-verified network cache and then returns the cached body path. FFprobe,
persistent video decoding, audio timeline compilation and FFmpeg mixing all consume that
local pinned file. Repeated frame sampling reuses the verified path rather than
downloading or re-reading the network body for every frame.

Pinned media bytes enter frame and artifact dependency hashes before cache lookup.
Normal warm renders use verified cache bytes and can complete with the remote server
offline. RW_NETWORK_REFRESH remains the only content refresh path.

## Release fixture

A local HTTP server supplies:

- version 1: red 160x90 10 fps H.264 clip plus 660 Hz WAV;
- version 2: green clip plus 880 Hz WAV.

The page has muted video src and audio src with 0.6 s visible duration; audio uses gain
0.5. Output is 160x90, 10 fps, six frames.

| Run | Server | Result |
|---|---|---|
| cold v1 | online | fetched clip+WAV; red pixel **(219,38,38)**; 660 Hz **0.141381** |
| warm v1 | returns 503 | artifact hit; identical hash, pixel and tone |
| refresh v2 | online with refresh | green pixel **(38,198,78)**; 880 Hz **0.141492**, old tone near zero |
| warm v2 | returns 503 | refreshed artifact hit; refreshed hash/pixel/tone reproduced |

The WAV is mono amplitude 0.4 with gain 0.5. FFmpeg equal-power upmix gives nominal
0.070711 per stereo channel; averaging decoded channels yields the full-power
0.141421 amplitude reported above.

All **13/13** checks passed. The server recorded exactly four requests: clip+WAV for
cold v1 and clip+WAV for refresh v2. Neither offline run made a request. A render with
no policy failed before media decoding with network resource fetching is disabled.

The one-worker CLI receipts were 363 ms cold, 176 ms offline hit, 379 ms refresh and
179 ms refreshed offline hit. External wall including process startup was 467.1, 258.3,
465.7 and 264.4 ms. Offline artifact reuse still verifies pinned dependency bodies, so
this tiny fixture is not a general cache-speed claim. Its important result is exact
offline reproduction and invalidation.

## Supported integration

- Static HTML video and audio HTTP(S) sources under the existing host allowlist/pin
  cache.
- Local pinned paths passed to FFprobe and persistent/one-shot FFmpeg decoders.
- Unmuted media audio entering the existing AAC mix; muted video remains visual only.
- Remote poster paths use the same resolver and are decoded from cached bytes.
- Script media URL literals that receive dependency hashing can pin remote H.264/WAV
  paths for dynamic source assignment.

## Boundary

The release proof covers remote H.264 video and WAV audio via static HTML tags. Remote
posters, source fallback ordering with network media, script-created non-literal URLs,
HTTP range/streaming behavior, HLS/DASH, encryption/DRM, live streams and
partial/abortable downloads are not claimed. Cache authentication tokens remain part
of the URL key; secrets should not be embedded in asset URLs.

The preceding network CSS/image, local video-layer and runtime-audio probes pass
unchanged. No model call or token result is added. Raw receipts, pixels, tones and
requests are in [network-media.json](network-media.json). Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/network_media_probe.py
~~~
