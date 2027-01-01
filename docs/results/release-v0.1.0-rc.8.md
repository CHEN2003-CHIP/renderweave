# RenderWeave v0.1.0-rc.8 public prerelease

`v0.1.0-rc.8` is the second public RenderWeave beta and the first distribution that
includes inline, scoped and dynamic ES-module import-map resolution. It was created
from commit `b131253331144b3f8360086a08fcd467bb55661d` by
[Release run 53147736759](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53147736759).

All four jobs completed successfully: Linux x86_64, macOS aarch64 and Windows x86_64
each passed the complete workspace suite, built both product binaries in release mode,
packaged, generated checksums and uploaded artifacts; only then did the publish job
create the GitHub prerelease.

Public URL:
<https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.8>

## Published artifacts

| Artifact | Bytes | SHA-256 |
|---|---:|---|
| `renderweave-v0.1.0-rc.8-linux-x86_64.tar.gz` | 27,878,260 | `2f4f08842a140f52c706a17b3507b96bb931d4542aec50dad7746d0c5f294722` |
| `renderweave-v0.1.0-rc.8-macos-aarch64.tar.gz` | 24,673,504 | `5f5973506ab93e051bbe5458f940a458e505d18c6109e99b5ddbc46712609e7f` |
| `renderweave-v0.1.0-rc.8-windows-x86_64.zip` | 28,217,340 | `064e1765f8e8d69c430e7ec3122a0d27aca7a5347a1efe2459705966da591458` |

The release also publishes three sidecar `.sha256` files and combined `SHA256SUMS`.
All three downloaded archives matched the combined checksums.

## Published binary smoke

The Windows archive was extracted and its `rweave.exe` was used unchanged to render
the 1920x1080 import-map project. The project's `assets/app.js` imports
`@app/chart.js` through `@app/ -> ./assets/`, executes top-level dynamic `await
import('@app/math/answer.mjs')` and preserves the full DOM/GSAP/Canvas/font/image/video/
audio workload.

The published binary completed 36 frames in 2,638 ms on this single warm-host smoke run
and wrote 582,328 bytes. Its complete-file SHA-256 was
`c2c7dd181ad81c688c2f36af76fdacaec8223ecfb4f0dfb11a256570a780d3cf`,
identical to the checked-in inline, classic multi-file, relative-module and import-map
controls. This proves the released executable, not only the local build, contains the
new module resolver behavior.

RC8 includes the published RC7 rendering fixes plus inline/scoped/dynamic import-map
resolution, robust Canvas missing-font fallback, Linux font package configuration and
font-independent Arabic shaping verification. The complete WebRuntime suite passed
65/65 and script boundary tests 9/9 in the release jobs.

RC8 remains a prerelease for the declared supported scope, not a stable 1.0 universal
browser claim. External import-map files, integrity metadata, package maps, remote
mapped modules and broader external-project acceptance remain open. No language model
ran in the release pipeline and token evidence does not change.
