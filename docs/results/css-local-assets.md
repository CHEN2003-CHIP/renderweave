# Deterministic local CSS image resources

Blitz's native CSS image pipeline is now connected to a local-only `NetProvider`. The
document `base_url` points at the HTML input directory, so `background-image: url(...)`
relative paths, percent-encoded data URLs and base64 data URLs resolve without network
access. Blitz itself performs background sizing, repetition, positioning and compositing;
the provider only returns verified bytes.

Provider rules:

- only `GET` requests are accepted;
- `file:` URLs are converted to local paths and read as regular files;
- base64 and percent-encoded `data:` URLs are decoded locally;
- remote HTTP/HTTPS and unknown schemes fail explicitly;
- directories, missing files and resources over 64 MiB fail without partial bytes.

Blitz's `svg` features are enabled for both DOM and paint layers. Static local and
data-URL SVG backgrounds therefore use Blitz's SVG stack, while `<img src="*.svg">`
continues through the runtime's explicit resvg decoder and premultiplied image registry.

## Chrome comparison

`python scripts/css_asset_probe.py --cli target/release/rweave.exe` renders a 208x72 page
with three CSS assets:

1. A 16x16 RGBA PNG tiled 4x4, including half-transparent pixels.
2. A local 48x48 gradient/rounded/circle SVG background.
3. A percent-encoded `data:image/svg+xml` background with a red rounded rectangle and
   white circle.

Across 44,928 RGB channel samples, Rust versus Chrome measured **46.620 dB PSNR**, mean
absolute channel difference **0.188657**, maximum difference 40 and 65 channels above
sixteen levels. Sampled Rust pixels confirm the triplet: opaque orange at the tile
origin `[249,115,22]`, alpha-composited cyan at the half-transparent tile
`[41,132,175]`, local SVG yellow center `[250,204,21]`, and inline data SVG white center
`[255,255,255]`.

The release preview is a 2,723-byte PNG with pixel hash `6c731145ac2f2ea5`. Raw data is
in [css-local-assets.json](css-local-assets.json). This is visual conformance evidence
and adds no performance or model-token claim.
