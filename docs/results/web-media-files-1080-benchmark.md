# Multi-file media-rich project: 1080p HyperFrames comparison

The earlier 1080p corpus placed its CSS and application JavaScript directly inside
`index.html`. This corpus preserves the same 320x180-layout units at scale three but
organizes the project as separate source and asset files:

- `index.html`: 2,297-byte composition markup and local script/style references;
- `assets/scene.css`: 2,260-byte stylesheet with font, background and layout rules;
- `assets/app.js`: 2,263-byte classic script driving GSAP, Canvas and frame-time hooks;
- local font, PNG, SVG, H.264 and WAV assets addressed relative to their consumers.

CSS asset URLs were rebased from document-relative `assets/...` to stylesheet-relative
paths. An initial misbased fixture control omitted fonts and backgrounds in both
products and was discarded. The checked-in fixture loads the complete visual content.

## Result

Three alternating fresh-process pairs used one CPU worker, medium libx264, CRF 18,
24 fps and 36 frames over 1.5 seconds. The pinned product reference was HyperFrames
0.10.81 with its cached Chrome headless shell.

| Metric | RenderWeave | HyperFrames 0.10.81 | Result |
|---|---:|---:|---|
| Complete video+audio renders | 3 / 3 | 3 / 3 | every output fully decoded |
| External wall median | **2,059 ms** | 9,434 ms | **4.5818x / 78.17% lower** |
| Wall range | 2,048-2,068 ms | 9,359-13,212 ms | all samples retained |
| Renderer receipt median | **1,940 ms** | n/a | includes delivery |
| Output bytes, every run | **582,328 B** | 691,575 B | **15.80% smaller** |
| Active 440 Hz RMS | 0.01082155 | 0.01082366 | requested tone preserved |
| 440 Hz purity | 0.99999874 | 0.99999980 | both above the 0.9 gate |

HyperFrames had a wide wall range in this batch. The observed cross-product ratio is
reported without treating it as a general speed guarantee.

## Inline organization equivalence

The multi-file project produced exactly the same complete-file SHA-256 as its inline
1080p counterpart for each product:

| Product | Inline SHA-256 | Multi-file SHA-256 | Equal |
|---|---|---|---|
| RenderWeave | `c2c7dd181ad81c688c2f36af76fdacaec8223ecfb4f0dfb11a256570a780d3cf` | same | **yes** |
| HyperFrames 0.10.81 | `209ab527a0f44b2852618717ea9f7254b404651ee782828449b84556b13b15be` | same | **yes** |

The result also preserves Chrome-reference agreement exactly: SSIM **0.982101**, RGB
PSNR **29.4738 dB**, mean absolute channel difference **2.746121**, 2.2196% of channels
above sixteen levels, and per-frame PSNR 28.9954-30.7455 dB. Release gates for complete
delivery, determinism, SSIM, PSNR, speed and size all passed.

Raw fixture hashes, external dependencies, commands, timing samples and frame metrics
are in [the multi-file JSON](web-media-files-1080-benchmark.json). The inline control is
[the inline report](web-media-rich-1080-benchmark.md).

## Scope

This verifies a modular directory with external classic JavaScript, linked CSS,
stylesheet-relative font and image URLs, responsive `<img>`, Canvas 2D, local H.264,
timeline WebAudio and stereo AAC. It does not yet prove ES-module component graphs,
nested HyperFrames compositions with include/import semantics, arbitrary media queries
or remote production assets. No language model ran, so no token claim changes.
