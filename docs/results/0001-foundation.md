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
    "median_ns_per_plan": 3653
  },
  "environment": {
    "architecture": "x86_64",
    "logical_cpus": 16,
    "os": "windows",
    "profile": "release"
  },
  "parse_and_hash": {
    "iterations_per_sample": 2000,
    "median_ns_per_scene": 3587
  },
  "reference_raster": {
    "frames_per_sample": 30,
    "height": 1080,
    "median_ms_per_frame": 8.495666666666667,
    "median_ms_per_program": 254.86999999999998,
    "reused_target_ms_per_frame": 7.168853333333333,
    "reused_target_ms_per_program": 215.0656,
    "width": 1920
  },
  "content_addressed_cache": {
    "cold_misses": 30,
    "cold_ms": 478.5954,
    "filesystem_note": "Warm reads use the operating-system page cache; this is not a cold-disk benchmark.",
    "program_frames": 30,
    "single_node_edit_hits": 28,
    "single_node_edit_misses": 2,
    "single_node_edit_ms": 285.2897,
    "warm_hits": 30,
    "warm_ms": 268.8617
  },
  "html_import": {
    "fixture_nodes": 2,
    "iterations_per_sample": 2000,
    "median_ns_per_document_and_revision": 9781
  },
  "scope": "Native validation, timeline sampling, allocation and CPU rectangle rasterization. This is not an MP4 or Chromium comparison."
}
```

This is a deliberately honest baseline: the current path validates the scene for every
frame, allocates a complete RGBA frame, and composites 24 translucent rectangles on one
CPU. It does not yet measure a complete production renderer and must not be presented as
an MP4 speed-up over HyperFrames or Remotion. Those comparisons begin only after the
native encoder and Chromium compatibility harness exist.

The cache measurements show that semantic reuse is working: a one-node edit reused 28
of 30 frames and recomputed only two. They also show why reuse counts alone are not a
performance claim: reading, decompressing and checksumming uncompressed-resolution RGBA
frames currently costs nearly as much as recomputing these simple rectangles. Compression
reduces storage, but a cached warm render at 268.9 ms is currently slower than the
254.9 ms owning render path, and the incremental path at 285.3 ms is slower still.
Reusing one output allocation across the program takes 215.1 ms, 15.6% less than
allocating a frame each time. Tile reuse, avoiding
per-frame validation and passing frames directly to an encoder are required before
claiming an end-to-end speed-up.
