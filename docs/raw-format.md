# RWFRAW01 frame stream

`rweave render-raw` emits a little-endian, uncompressed stream. It is intended for
conformance tests and pipes to encoders, not for persistent archival.

The fixed 32-byte header is:

| Offset | Size | Value |
|---:|---:|---|
| 0 | 8 | ASCII magic `RWFRAW01` |
| 8 | 4 | canvas width, `u32` |
| 12 | 4 | canvas height, `u32` |
| 16 | 4 | frame-rate numerator, `u32` |
| 20 | 4 | frame-rate denominator, `u32` |
| 24 | 4 | frame count, `u32` |
| 28 | 4 | pixel format; `1` means straight-alpha RGBA8 |

The header is followed by every frame in ascending index order. Each frame is
`width * height * 4` bytes, row-major from top to bottom, with four channels in
red, green, blue, alpha order. There is no padding or per-frame header.

Readers must reject unknown magic, format, dimensions or truncated payloads. Consumers
that need stable compressed output should record the RenderWeave version, scene revision
and render profile as well.
