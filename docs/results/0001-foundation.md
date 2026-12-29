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
    "median_ns_per_plan": 3790
  },
  "environment": {
    "architecture": "x86_64",
    "logical_cpus": 16,
    "os": "windows",
    "profile": "release"
  },
  "parse_and_hash": {
    "iterations_per_sample": 2000,
    "median_ns_per_scene": 3595
  },
  "reference_raster": {
    "frames_per_sample": 30,
    "height": 1080,
    "median_ms_per_frame": 9.485286666666667,
    "median_ms_per_program": 284.5586,
    "width": 1920
  },
  "scope": "Native validation, timeline sampling, allocation and CPU rectangle rasterization. This is not an MP4 or Chromium comparison."
}
```

This is a deliberately honest baseline: the current path validates the scene for every
frame, allocates a complete RGBA frame, and composites 24 translucent rectangles on one
CPU. It does not yet measure a complete production renderer and must not be presented as
an MP4 speed-up over HyperFrames or Remotion. Those comparisons begin only after the
native encoder and Chromium compatibility harness exist.
