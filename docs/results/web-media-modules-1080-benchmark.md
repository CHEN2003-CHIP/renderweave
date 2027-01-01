# ES-module media-rich project: 1080p HyperFrames comparison

The directory-oriented fixture already used linked CSS and a classic external script.
This corpus turns the animation entry into a native ES module and splits Canvas chart
rendering into a second module:

- `index.html`: loads `assets/app.js` with `type="module"`;
- `assets/app.js`: imports `drawChart` from `./chart.js`, controls GSAP and frame time;
- `assets/chart.js`: exports the Canvas 2D chart function;
- `assets/scene.css`: stylesheet-relative fonts, PNG and SVG assets;
- local H.264 and WAV timeline media.

The module applies no fixture-specific rendering branch. It is the same 1920x1080,
24 fps, 36-frame workload used by the inline and multi-file controls.

## Result

Three alternating fresh-process pairs completed 3/3 per arm with one CPU worker,
medium libx264, CRF 18 and stereo AAC.

| Metric | RenderWeave | HyperFrames 0.10.81 | Result |
|---|---:|---:|---|
| Complete video+audio renders | 3 / 3 | 3 / 3 | full decode passed |
| External wall median | **2,017 ms** | 9,403 ms | **4.6619x / 78.55% lower** |
| Wall range | 1,990-2,042 ms | 9,346-9,405 ms | all samples retained |
| Renderer receipt median | **1,908 ms** | n/a | includes delivery |
| Output bytes, every run | **582,328 B** | 691,575 B | **15.80% smaller** |
| Active 440 Hz RMS | 0.01082155 | 0.01082366 | preserved |
| 440 Hz purity | 0.99999874 | 0.99999980 | both above 0.9 gate |

## Exact equivalence to inline media

Both products produced exactly the same complete-file SHA-256 under inline, linked
classic script and linked ES-module organization:

| Product | Inline / multi-file / module SHA-256 | Equal |
|---|---|---|
| RenderWeave | `c2c7dd181ad81c688c2f36af76fdacaec8223ecfb4f0dfb11a256570a780d3cf` | **yes** |
| HyperFrames 0.10.81 | `209ab527a0f44b2852618717ea9f7254b404651ee782828449b84556b13b15be` | **yes** |

The complete visual and audio metrics therefore remain identical: SSIM **0.982101**,
RGB PSNR **29.4738 dB**, mean absolute difference **2.746121**, 2.2196% channels above
sixteen levels, per-frame PSNR 28.9954-30.7455 dB, and the same measured 440 Hz signal.
Completion, determinism, SSIM, PSNR, speed and size gates all passed.

Raw module hashes, resolved fixture files, commands, timings and per-frame metrics are
in [the module JSON](web-media-modules-1080-benchmark.json). Controls are the
[inline run](web-media-rich-1080-benchmark.md) and
[classic multi-file run](web-media-files-1080-benchmark.md).

## Scope

This covers a static relative ES import graph, exported module functions, deferred
module initialization before frame zero, global GSAP interoperability, linked CSS,
stylesheet-relative media, Canvas 2D, responsive images, local video and timeline audio.
Import maps, dynamic `import()`, circular modules, arbitrary module workers, nested
HyperFrames component schemas and remote production modules remain separate gates. No
language model ran in this benchmark and no token claim changes.
