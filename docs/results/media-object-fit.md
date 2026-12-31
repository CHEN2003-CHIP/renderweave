# CSS object-fit and object-position for image/video widgets

The decoded-image Widget used by HTML `<img>` and `<video>` now reads Blitz/Stylo's
computed `object-fit` and `object-position`. It no longer unconditionally stretches the
source to the element's content box.

Supported fit modes are `fill` (initial CSS value), `contain`, `cover`, `none` and
`scale-down`. Both horizontal and vertical position components are resolved against the
remaining content-box space. The resulting affine transform scales the decoded source and
translates it to the requested position. Every custom media scene is clipped to the
element's content box, so `cover` and oversized `none` content cannot paint outside it.

The same transform is applied to decoded Canvas/video frames and ordinary image sources;
video frame replacement therefore preserves stable CSS geometry. Canvas widgets retain
their own browser raster scaling behavior.

## Chrome comparison

`python scripts/media_object_fit_probe.py --cli target/release/rweave.exe` creates a
64x36 quadrant PNG, encodes it as H.264, and places six video elements plus one `<img>` in
60x60 content boxes:

| Cell | CSS | Painted bbox in 60x60 | Mean absolute difference vs Chrome |
|---|---|---|---:|
| fill | `object-fit:fill` | 0,0 to 59,59 | 1.282 |
| contain | `object-fit:contain` | 0,13 to 59,46 | 1.254 |
| cover left/top | `cover; object-position:left top` | 0,0 to 59,59 | 1.537 |
| cover right/bottom | `cover; object-position:right bottom` | 0,0 to 59,59 | 1.470 |
| none | `none; object-position:left top` | 0,0 to 59,35 | 0.771 |
| scale-down | `scale-down` | 0,13 to 59,46 | 1.254 |
| image contain | `<img>` + `contain` | 0,13 to 59,46 | 0.536 |

Corner-color classes verify that fill stretches all quadrants, contain and scale-down
letterbox a 60x34 image in the middle, none clips 64x36 content at the right/bottom
without scaling, and changing cover position from left/top to right/bottom changes the
visible horizontal crop at the same scene coordinates.

Across 75,600 RGB channel samples the complete Rust render measured **38.954 dB PSNR**,
mean absolute channel difference **1.157897**, maximum difference 32. Chrome and Rust both
decoded and composited the same H.264 source; the remaining error is dominated by color
conversion and resampling around high-contrast quadrant edges. The uncompressed image
contain cell measured 0.536 mean absolute difference.

Release receipt: a 1,537-byte 420x60 PNG, pixel hash `d94cb61b98900c29`, at explicit
time 0.2s. Raw data is in [media-object-fit.json](media-object-fit.json). This is visual
semantics evidence and adds no performance or model-token claim.
