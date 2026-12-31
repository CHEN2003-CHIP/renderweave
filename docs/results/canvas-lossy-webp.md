# Canvas lossy WebP quality and size

`CanvasRenderingContext2D.toDataURL`, `toBlob` and `OffscreenCanvas.convertToBlob` now
use the Canvas quality argument for `image/webp`. The encoder validates dimensions and
input length, clamps finite quality to `0..1`, treats non-finite/omitted quality as the
Canvas default `0.92`, keeps alpha lossless, and encodes RGB through libwebp's lossy VP8
path. It remains deterministic and returns the same RIFF/WEBP data to all three export
interfaces.

The headless regression suite verifies MIME prefixes, signatures, deterministic output,
quality-sensitive bytes, alpha retention and decoded pixels. A 160x90 procedural image
must produce strictly increasing sizes at quality 0.1, 0.5 and 0.9, and quality 0.9 must
have lower decoded RGB error than 0.1.

`python scripts/chrome_webp_quality_probe.py` reproduces the same canvas in installed
Chrome 159 headless. Its WebP data-URL lengths at quality 0.1, 0.5 and 0.9 are 1,443,
2,047 and 3,143 characters. This confirms that Chrome maps those quality settings to
different payloads; it is not a codec bitstream or browser-speed comparison. Raw output
is in [chrome-webp-quality-probe.json](chrome-webp-quality-probe.json).

## Release benchmark

`target/release/rw-web-webp-bench.exe docs/results/canvas-lossy-webp.json` encodes one
deterministic procedural 640x360 opaque RGBA image (921,600 raw bytes). It reports seven
encode runs per quality using the product encoding boundary. PSNR compares decoded RGB
against the source; the lossless row is exact by construction.

| Variant | Encoded bytes | Median encode | RGB PSNR |
|---|---:|---:|---:|
| WebP quality 20 | 2,970 | 9.851 ms | 37.444 dB |
| WebP quality 50 | 3,758 | 10.239 ms | 38.444 dB |
| WebP quality 80 | 5,600 | 11.403 ms | 38.960 dB |
| WebP quality 92 | 9,624 | 13.308 ms | 44.652 dB |
| WebP quality 100 | 19,762 | 15.890 ms | 46.190 dB |
| Previous lossless WebP | 86,286 | 106.439 ms | exact |
| PNG | 247,668 | not timed | exact |
| JPEG quality 92 | 28,706 | not timed | not measured |

At the Canvas default quality 0.92, the lossy WebP is **88.85% smaller** than the
previous lossless WebP, **96.11% smaller** than PNG and **66.47% smaller** than JPEG
quality 92 for this image. It is **95.8x smaller than raw RGBA**. Median encoding time
is **8.00x faster** than lossless WebP, with **87.50% lower latency** at the measured
boundary. These are size and encoder results for one fixed image, not universal ratios,
Chrome bitstream identity or a new model-token measurement. Canvas painting, base64 and
Blob transfer are outside the timed region.

Raw data is in [canvas-lossy-webp.json](canvas-lossy-webp.json).
