# Foundation benchmark

Measured on 2026-12-29 with:

- OS: Windows, x86-64
- Logical CPUs visible to the process: 16
- Rust: 1.95.0
- Profile: release, thin LTO, one codegen unit
- Command: `cargo run --release -q -p renderweave-bench`

```json
{
  "benchmark": "reference-path-v1",
  "dirty_plan": {
    "fixture_frames": 10,
    "iterations_per_sample": 2000,
    "median_ns_per_plan": 3521
  },
  "environment": {
    "architecture": "x86_64",
    "logical_cpus": 16,
    "os": "windows",
    "profile": "release"
  },
  "parse_and_hash": {
    "iterations_per_sample": 2000,
    "median_ns_per_scene": 3942
  },
  "reference_raster": {
    "frames_per_sample": 30,
    "height": 1080,
    "median_ms_per_frame": 8.725873333333334,
    "median_ms_per_program": 261.7762,
    "reused_target_ms_per_frame": 7.10448,
    "reused_target_ms_per_program": 213.1344,
    "width": 1920
  },
  "content_addressed_cache": {
    "cold_misses": 30,
    "cold_ms": 491.9822,
    "filesystem_note": "Warm reads use the operating-system page cache; this is not a cold-disk benchmark.",
    "program_frames": 30,
    "single_node_edit_hits": 28,
    "single_node_edit_misses": 2,
    "single_node_edit_ms": 284.1386,
    "warm_hits": 30,
    "warm_ms": 271.97110000000004
  },
  "html_import": {
    "fixture_nodes": 2,
    "iterations_per_sample": 2000,
    "median_ns_per_document_and_revision": 13688
  },
  "scope": "Native validation, timeline sampling, allocation and CPU rectangle rasterization. This is not an MP4 or Chromium comparison."
}
```

The same benchmark now measures one real semantic edit with `tiktoken-rs 0.12.1` and
`cl100k_base`: full-scene rewrite uses 888 payload tokens (2,336 bytes); semantic patch
plus receipt uses 142 tokens (326 bytes), an 84.0% reduction. This counts serialized
protocol payloads only, not hidden model reasoning or tool-call wrappers.

A separate 1080p, 30-frame, 48 px mixed-text run measured 297.11 ms when populating the
glyph cache and a median 267.38 ms with a warm cache (8.91 ms/frame). The warm run also
paints the 24 translucent benchmark rectangles, so this is an end-to-end text-path
measurement rather than an isolated glyph benchmark. It is not an MP4 comparison.

This is a deliberately honest baseline: the current path validates the scene for every
frame, allocates a complete RGBA frame, and composites 24 translucent rectangles on one
CPU. It does not yet measure a complete production renderer and must not be presented as
an MP4 speed-up over HyperFrames or Remotion. Those comparisons begin only after the
native encoder and Chromium compatibility harness exist.

The cache measurements show that semantic reuse is working: a one-node edit reused 28
of 30 frames and recomputed only two. Before the live decoded-frame layer, reading,
decompressing and checksumming full RGBA frames made the warm path slower than these
simple rectangle renders. Compression reduced storage, but cross-process disk reads at
roughly 272 ms were not a speed-up by themselves. The in-process layer below addresses
that bottleneck; tile reuse and passing frames directly to an encoder remain later work.

## In-process cache follow-up

After adding the bounded live decoded-frame layer, the same release benchmark measured:

| 1080p, 30 frames | ms/program |
|---|---:|
| Raw owning render | 304.80 |
| Reused output buffer | 260.54 |
| Live cache, 30/30 hits | **44.80** |
| Live cache, 28 hits + 2 rerendered | **88.63** |

The warm live-cache path is about 5.8x faster than the reused-buffer render and the
incremental edit path about 2.9x faster on this fixture. Cold population is slower at
567.22 ms because it renders, compresses, hashes and writes every frame. Cross-process
CLI invocations do not share this memory layer.

See [the initial same-fixture HyperFrames measurement](hyperframes-baseline.md). It is a small-task wall-time comparison with explicit quality and authoring differences, not a general quality-normalized speed-up claim.
