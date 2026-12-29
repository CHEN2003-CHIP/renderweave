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
of 30 frames and recomputed only two. They also show why reuse counts alone are not a
performance claim: reading, decompressing and checksumming uncompressed-resolution RGBA
frames currently costs nearly as much as recomputing these simple rectangles. Compression
reduces storage, but a cached warm render at 272.0 ms is currently slower than the
261.8 ms owning render path, and the incremental path at 284.1 ms is slower still.
Reusing one output allocation across the program takes 213.1 ms, 18.6% less than
allocating a frame each time. Tile reuse, avoiding
per-frame validation and passing frames directly to an encoder are required before
claiming an end-to-end speed-up.

See [the initial same-fixture HyperFrames measurement](hyperframes-baseline.md). It is a small-task wall-time comparison with explicit quality and authoring differences, not a general quality-normalized speed-up claim.
