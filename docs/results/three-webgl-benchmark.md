# Three.js textured page: Rust interpreter vs Chrome SwiftShader

Measured on the shared Windows x86-64 workstation. This probe deliberately compares a
small, same-workload Three.js page to expose the cost of the new general GLSL interpreter.
It is a negative throughput result for the Rust interpreter, with clear startup and memory
wins. It is not a HyperFrames CLI or GPU-backed Chrome comparison.

## Shared workload

- `fixtures/web/three-bench.js`: one textured triangle, generated 64x64 RGBA checker
  `DataTexture`, `MeshBasicMaterial({ map })`, perspective camera and deterministic
  time-based rotation/translation.
- 160x90 output, 30 frames at 10 fps (3 seconds).
- Pinned Three.js 0.160.0 module with SHA-256
  `76dea8151bc9352aef3528b4262e249b2604f62543828328db978d060d61a495`.
- Rust: release `rw-web-three-bench`, Naga 31 typed IR, scalar Rust interpreter, per-pixel
  fragment evaluation, RGBA8 sampler and Vello/Blit canvas composition.
- Chrome: installed Chrome 159, `--headless=new`, ANGLE SwiftShader software WebGL, fresh
  profile. Each frame executes the same JS function and forces WebGL completion with a
  synchronous `gl.readPixels` of one pixel. No PNG encoding or CDP screenshot is in the
  timing boundary.

The Chrome boundary is intentionally closer to Rust's in-memory RGBA path than the older
GSAP benchmark's PNG capture boundary. Shader compilation occurs in the first timed frame
in both implementations; page/renderer initialization is outside the frame loop.

## Baseline before optimization (`c2caaf0`)

| Implementation | Trial | Init | 30 frames | Init + frames | Peak working set |
|---|---:|---:|---:|---:|---:|
| Rust IR + per-pixel CPU raster | 1 | 49.37 ms | 1266.95 ms | 1316.33 ms | 24.36 MB |
| Rust IR + per-pixel CPU raster | 2 | 48.69 ms | 1277.72 ms | 1326.40 ms | 24.48 MB |
| Rust IR + per-pixel CPU raster | 3 | 50.60 ms | 1262.84 ms | 1313.43 ms | 24.53 MB |
| Chrome 159 + SwiftShader | 1 | 401.09 ms | 86.48 ms | 487.57 ms | 597.93 MB |
| Chrome 159 + SwiftShader | 2 | 421.36 ms | 86.68 ms | 508.05 ms | 626.60 MB |
| Chrome 159 + SwiftShader | 3 | 401.35 ms | 83.83 ms | 485.18 ms | 654.47 MB |

| Median comparison | Rust | Chrome | Result |
|---|---:|---:|---|
| Initialization | 49.37 ms | 401.35 ms | **8.13x faster** |
| 30 textured frames | 1266.95 ms | 86.48 ms | Rust **14.65x slower** |
| Init + 30 frames | 1316.33 ms | 487.57 ms | Rust **2.70x slower** |
| Peak working set | 24.48 MB | 626.60 MB | **25.60x lower** |

All three Rust trials produced 30 distinct frames and the same final FNV-1a hash
`15bc5f018ee50dee`. Rust working set is the single process `PeakWorkingSet64` while it
holds after rendering. Chrome is the sampled peak sum of its reachable process tree; the
accounting boundaries differ, so treat memory as an order-of-magnitude workflow result.

## After inline values and reusable fragment sessions (`eb24e12`)

Two hot-path changes were applied without changing shader semantics:

- GLSL vectors now use an inline four-element `SmallVec` and matrices an inline
  sixteen-element `SmallVec`; ordinary vector/matrix evaluation no longer allocates heap
  vectors per expression.
- `FragmentExecutor` reuses uniform globals, nested function call frames and expression
  cache storage across all pixels of a draw, rather than constructing an interpreter
  runtime for every fragment.

The identical release benchmark, input hash, frame count and pixel-hash check then gave:

| Rust trial | Init | 30 frames | Init + frames | Peak working set | Final pixel hash |
|---:|---:|---:|---:|---:|---|
| 1 | 58.08 ms | 944.68 ms | 1002.76 ms | 24.23 MB | `15bc5f018ee50dee` |
| 2 | 67.91 ms | 962.85 ms | 1030.76 ms | 24.35 MB | `15bc5f018ee50dee` |
| 3 | 49.59 ms | 933.12 ms | 982.71 ms | 24.59 MB | `15bc5f018ee50dee` |

| Median comparison after optimization | Rust | Chrome SwiftShader | Result |
|---|---:|---:|---|
| Initialization | 58.08 ms | 401.35 ms | Rust **6.91x faster** |
| 30 textured frames | 944.68 ms | 86.48 ms | Rust **10.92x slower** |
| Init + 30 frames | 1002.76 ms | 487.57 ms | Rust **2.06x slower** |
| Peak working set | 24.35 MB | 626.60 MB | **25.73x lower** |

The optimization reduced Rust's same-workload 30-frame median from 1266.95 ms to
944.68 ms, a **25.4% reduction (1.34x faster render loop)**, with identical final pixels
and essentially unchanged peak memory. Warm Rust frames are now about 30 ms instead of
41 ms; warm Chrome SwiftShader frames remain roughly 1-2 ms after its first
shader-compiling frame. Rust's shorter startup is now overtaken after roughly twelve
frames. The remaining gap is scalar IR dispatch, not allocation of vector storage or
per-draw interpreter state; increasing resolution still increases the gap with covered
pixels.

## Interpretation

The general Rust IR path is valuable for deterministic execution, low memory and
compatibility bring-up. It is not yet a performance replacement for a compiled shader
GPU path. The reusable session removed whole-runtime allocation and inline values removed
small vector/matrix allocation, but every pixel still walks typed IR one expression at a
time. The next performance work is therefore explicit:

1. lower generated shader programs to a compact bytecode/register form with tight numeric
   registers, so dispatch does not match full `Value` trees on every expression;
2. evaluate constant/helper subgraphs once per draw where their inputs are invariant;
3. move coverage, interpolation and fragments to a reusable GPU backend over the same
   validated shader IR, retaining the CPU path as the deterministic fallback;
4. rerun this exact 160x90 gate and then a 1280x720 gate before publishing a general
   Three.js speed claim.

The existing verified speed claims remain the native scene cache/edit path and the GSAP
page report, each with its own workload boundary. Token accounting is unchanged: the
native Scene edit protocol measured an 84.0% serialized-payload reduction; this
arbitrary-HTML/Three.js runtime has no end-to-end token advantage proven yet.

## Reproduce

```powershell
cargo build -j 1 --release -p renderweave-web --bin rw-web-three-bench
target/release/rw-web-three-bench.exe `
  target/e2e/three/package/build/three.module.js fixtures/web/three-bench.js `
  160 90 30 10 -

node scripts/chrome-three-bench.mjs `
  --chrome "C:\Program Files\Google\Chrome\Application\chrome.exe" `
  --three target/e2e/three/package/build/three.module.js `
  --fixture fixtures/web/three-bench.js `
  --width 160 --height 90 --frames 30 --fps 10 `
  --out-dir target/bench/chrome-three
```
