# Single-worker WebAudio render optimization audit

This audit used the fixed 640×360, 24 fps, 72-frame complete WebAudio composition from
the [pipeline benchmark](webaudio-pipeline-benchmark.md). Its production baseline was a
**2,822 ms median RenderWeave receipt** and **2,933 ms median process wall** across five
fresh single-worker runs. The goal was to lower single-worker latency without changing
decoded audio/video or relying on warm artifact caches.

## Directional ablation

Source variants were rendered once per row in fresh single-worker processes. These
single-run numbers attribute cost directionally and are not a substitute for the
five-run baseline.

| Variant | RenderWeave receipt | Change from full | Output bytes |
|---|---:|---:|---:|
| Full graph | 2,845 ms | — | 246,783 |
| No WebAudio initialization | 2,427 ms | **-418 ms** | 195,869 |
| WaveShaper oversample changed 4× → none | 2,772 ms | **-73 ms** | 246,860 |
| Convolver removed | 2,710 ms | **-135 ms** | 198,535 |
| Compressor removed | 2,797 ms | **-48 ms** | 246,842 |
| Convolver and compressor removed | 2,641 ms | **-204 ms** | 198,535 |

The complete audio contribution is about 418 ms, or 14.7% of the full single-worker
receipt. Video capture, DOM/Canvas/GSAP work, LUT/resampling/encoding and process setup
account for the remaining 85.3%. In the current full graph, convolver is the largest
isolated audio cost at about 135 ms, 4× oversampling costs about 73 ms relative to no
oversampling, and compression costs about 48 ms.

## Rejected candidates

Four production experiments were built as release binaries and each measured in five
fresh alternating runs with the same fixture, codec settings and output hash. A candidate
was retainable only if the **single-worker receipt median** improved.

| Candidate | Receipt median | Wall median | Baseline receipt / wall | Decision |
|---|---:|---:|---:|---|
| Convolver 256-sample blocks / 512 FFT | 2,898 ms | 3,004 ms | 2,822 / 2,933 ms | Revert: +76 / +71 ms |
| Convolver 512-sample blocks / 1024 FFT | 2,880 ms | 2,996 ms | 2,822 / 2,933 ms | Revert: +58 / +63 ms |
| WaveShaper circular history indexes | 2,832 ms | 2,949 ms | 2,822 / 2,933 ms | Revert: +10 / +16 ms |
| Circular history + symmetric downsample FIR | 2,829 ms | 2,947 ms | 2,822 / 2,933 ms | Revert: +7 / +14 ms |

All four candidates produced the exact baseline output SHA-256
`5dd9f72b300482f47fde0d606106335d16b1da8d78bca7a492716b51f23296c2`.
This confirms numerical equivalence while showing no primary latency benefit.

The convolver experiments exposed the expected tradeoff. Larger partitions reduce
frequency-domain complex multiplies but increase the direct time-domain head on every
sample. For a 9,600-sample IR and 3-second render, both larger partition choices were
slower than the existing 128/256 split. Circular history indexing removes `Vec` memory
moves, and symmetric FIR folding halves downsampler multiplications, but their savings
remain below repeatable end-to-end latency on a receipt dominated by video and encoder
work.

## Decision and next bottleneck

All experimental production changes were reverted. The final branch changes no renderer
code, preserves the prior correctness hashes, and adds only this audit plus self-contained
measurements in [webaudio-render-optimization.json](webaudio-render-optimization.json).
No universal speedup or warm-cache improvement is claimed.

The existing controlled result remains more valuable than these micro-optimizations:
two workers reduced the complete composition median from **2,933 to 1,493 ms** with
byte-identical output. Further single-worker work should profile and optimize video
sampling/LUT/encoder I/O, because WebAudio as a whole is only about 15% of the remaining
receipt. The measured audio components can guide bounded work, but eliminating every
audio operation would still leave roughly 2.4 seconds before encoder optimization.

This audit used no language model and adds no token percentage.
