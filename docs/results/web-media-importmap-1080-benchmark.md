# Inline import map: 1080p media-rich project parity

The previous module fixture used explicit relative specifiers. This fixture uses the
browser import-map workflow common in bundled applications:

```html
<script type="importmap">
  {"imports":{"@app/":"./assets/"}}
</script>
<script type="module" src="assets/app.js"></script>
```

`assets/app.js` imports `@app/chart.js`; inside the mapped `chart.js`, any relative
imports continue to resolve relative to `chart.js` rather than the document root.

## Implementation

The document processor now collects inline `<script type="importmap">` declarations
before module execution. Local targets are normalized to absolute files. The module
resolver handles exact bare mappings and longest matching `/` prefix mappings while
preserving existing relative import behavior. Scoped mappings match the importing
module against normalized canonical scope paths; the most specific scope wins and only
its own mappings shadow global entries. Unmapped bare names continue to fail explicitly.

Runtime `import()` uses the same resolver and imported-module cache. Top-level `await
import('@app/math/answer.mjs')` completes before `DOMContentLoaded`; global, scoped and
prefix mappings all apply to dynamic imports. Virtual module names whose file does not
exist on disk retain scope identity by canonicalizing their existing parent directory,
so the evaluator API does not silently fall back from a scope to global mappings.

Local external maps are loaded from `<script type="importmap" src="...">`. Import and
scope addresses in an external map resolve relative to the map file's directory, not
the HTML document. The regression in `maps/external.map.json` imports a value through
`../module-packages/...` and verifies that base rule.

Top-level local `integrity` metadata is enforced in the module Loader before source
declaration. `sha256`, `sha384` and `sha512` SRI tokens are supported; when multiple
supported strengths are present, the strongest algorithm determines the result.
The integrity-map address resolves like other local map URLs. A correct SHA-384 digest
loads the module, while changing the digest rejects loading with an explicit
`module integrity check failed` diagnostic. Both imported modules and the entry module
itself are verified before declaration; tampering with entry source cannot bypass the
check.

The checked-in regressions also cover an exact mapped helper, a prefix-mapped module
that imports a relative child, and conflicting global/scoped mappings of the same bare
specifier. Modules execute before `DOMContentLoaded`, and the visual fixture paints the
expected frame.

## Result

Three alternating fresh-process pairs completed 3/3 per arm with the full 1920x1080,
24 fps, 36-frame media-rich workload.

| Metric | RenderWeave | HyperFrames 0.10.81 | Result |
|---|---:|---:|---|
| Complete video+audio renders | 3 / 3 | 3 / 3 | full decode passed |
| External wall median | **2,052 ms** | 9,336 ms | **4.5497x / 78.02% lower** |
| Wall range | 1,971-2,353 ms | 9,271-13,194 ms | every sample retained |
| Renderer receipt median | **1,944 ms** | n/a | includes delivery |
| Output bytes, every run | **582,328 B** | 691,575 B | **15.80% smaller** |
| Output SHA-256 | identical 3 / 3 | identical 3 / 3 | deterministic |

The import-map project produced the same complete-file hash as every earlier
organization for each product:

| Product | Inline / classic files / relative module / import map |
|---|---|
| RenderWeave | `c2c7dd181ad81c688c2f36af76fdacaec8223ecfb4f0dfb11a256570a780d3cf` |
| HyperFrames 0.10.81 | `209ab527a0f44b2852618717ea9f7254b404651ee782828449b84556b13b15be` |

Chrome-reference metrics therefore remain exactly SSIM **0.982101**, PSNR **29.4738 dB**,
mean absolute channel difference **2.746121**, 2.2196% channels above sixteen levels,
per-frame PSNR 28.9954-30.7455 dB and the same 440 Hz audio measurements. All release
gates passed.

Raw fixture hashes, commands and per-frame measurements are in
[the import-map JSON](web-media-importmap-1080-benchmark.json). The relative-module and
inline controls are [module project](web-media-modules-1080-benchmark.md) and
[inline project](web-media-rich-1080-benchmark.md).

## Scope

This maps inline and local external `imports`, `scopes` and `integrity`, including exact
and trailing-slash prefix forms with most-specific scope selection. Package maps and
remote mapped modules/maps remain outside this gate. The complete WebRuntime headless
suite passes **67 / 67**, the script boundary passes **10 / 10**, and
strict Clippy passes. The change is on
the feature branch after `v0.1.0-rc.7` and is not claimed to be in that published
prerelease. No language model ran, so token evidence does not change.
