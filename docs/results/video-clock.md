# Script-visible video timeline state and seeking

`ScriptedWebDocument::sample_at_time` now prepares Rust media layers, invokes the page's
`__rw_set_time(seconds)` hook, and then renders the frame. `render-web`, the CLI/MCP
preview endpoints and frame workers use this one sampling order. JavaScript can therefore
read the video position produced by the explicit timeline rather than a stale wrapper
field.

## State contract

- `video.currentTime`: effective source time in seconds after `data-start`, playback
  rate, wrapping, duration and terminal clamping. Before a delayed start it reports the
  configured source offset.
- `video.duration`: native probed source duration in seconds.
- `video.ended`: false for active/looping layers; true for a non-looping layer when its
  visible duration or remaining source has completed.
- `video.videoWidth`, `video.videoHeight`, `readyState`, `play()` and `pause()` retain
  their existing wrapper behavior.
- Assigning a finite non-negative `video.currentTime` seeks the source immediately. The
  setter stores an absolute source-time baseline in Rust, invalidates the attached frame
  and resumes playback from that position using the configured rate and loop policy at
  subsequent samples.
- Negative or non-finite assignments throw `TypeError`. An unavailable video layer
  throws `NotSupportedError`.

The hook runs after media preparation and before paint. Writes to CSS and DOM made by the
hook are resolved at the same instant, so timing overlays, progress bars and other
scripted state can follow video time deterministically.

## Release evidence

`python scripts/video_clock_probe.py --cli target/release/rweave.exe` uses a 64x36
0.6-second H.264 source delayed to 0.2s. In `__rw_set_time`, a green box width is
`round(currentTime * 100)`, a blue box height is `round(duration * 50)`, and a red marker
shows `ended`. At timeline 0.6s the hook assigns `video.currentTime = 0.5` once, then
leaves playback to continue. Nine 160x80 frames at 10fps were decoded:

| Timeline time | Green currentTime width | Blue duration height | ended |
|---:|---:|---:|---|
| 0.0s | 0px | 30px | false |
| 0.1s | 0px | 30px | false |
| 0.2s | 0px | 30px | false |
| 0.3s | 10px | 30px | false |
| 0.4s | 20px | 30px | false |
| 0.5s | 30px | 30px | false |
| 0.6s | 50px after direct seek | 30px | false |
| 0.7s | 60px clamped at source end | 30px | true |
| 0.8s | 60px | 30px | true |

The output is 2,483 bytes and the release CLI receipt reports 157 ms for this single
small job. The page also attempts `video.currentTime = -1` and verifies that it throws
`TypeError`. Raw values are in [video-clock.json](video-clock.json). This is functional
and visual evidence, not a performance or model-token claim.
