# RenderWeave architecture

## Problem statement

Current agent-oriented HTML video tools solve compatibility by driving Chromium and
encoding its screenshots. That is the correct first product, but it leaves four costs:

1. Frame capture has multiple paths. Chrome `BeginFrame` is gated by platform, headless
   shell and GPU mode; screenshot capture is the fallback. The renderer must optimize
   and test several materially different paths.
2. Screenshot data is transported, encoded, decoded and encoded again. Pixels cross
   process and image-codec boundaries before reaching the video encoder.
3. A browser can report damaged paint regions, but it does not know which frames and
   media depend on an edited heading, colour token or animation track. Re-rendering
   is therefore wider than the semantic change.
4. Agents often manipulate low-level tools and inspect images. A small typed command
   surface over a queryable scene returns cheaper, more reliable evidence.

RenderWeave does not translate Chromium into Rust. It defines a native, deterministic
subset and reports unsupported features. Chromium remains the compatibility backend.

## Invariants

- A frame is a pure function of `(scene revision, frame index, render profile)`.
- Time is represented by integer microseconds and quantized to integer frame numbers.
- Scene revisions are immutable once published and addressed by a canonical hash.
- Every cache key contains the renderer ABI version, content hash and relevant profile.
- Unsupported input is a typed diagnostic. Silent approximation is forbidden.
- A render plan exposes the frames that may change before rendering starts.

## Logical pipeline

```text
HTML/CSS -> imported Scene -> validated Scene -> resolved timeline
                                             |
                         frame dependency graph + dirty-frame planner
                                             |
                                  display list -> pixels
                                             |
                                encoder-neutral frame stream
```

The first implementation is a CPU reference path. GPU rasterization and direct encoder
consumption are optimizations; conformance tests compare them with this reference.

## Crate boundaries

| Crate | Owns | Must not know about |
|---|---|---|
| `renderweave-ir` | IDs, immutable scene values, easing, frame planning, hashing | drawing APIs, files, encoders |
| `renderweave-render` | pixel format, display lists, CPU rasterization, PNG output | HTML parsing, process spawning |
| `renderweave-chrome` | persistent browser lifecycle, controlled seek/capture, bounded PNG spooling | scene planning, final publication policy |
| `renderweave-encode` | RGBA/PNG frame streams, FFmpeg process and atomic H.264 publication | HTML parsing, browser lifecycle |
| `renderweave-cli` | file input/output, commands, serialization | rasterization internals |

This separation makes deterministic planning testable without a GPU or encoder.

## Determinism boundary

The logical scene and frame schedule are deterministic on every platform. CPU pixels are
deterministic for a fixed RenderWeave build and profile. GPU pixels may vary between
drivers; a GPU result is reproducible only for the recorded adapter/driver profile.
Compressed bitstreams additionally depend on encoder settings, so visual equality and
bitstream equality are distinct compatibility contracts.

## Agent interface

The native command layer is intentionally small: inspect, apply a checked patch,
preview, render and verify. CLI and MCP are adapters. Results contain stable IDs,
diagnostics, dependency information, predicted dirty frames and artifact hashes.

## Compatibility strategy

Capabilities are explicit, versioned and testable. A document is classified as
`native`, `fallback-required` or `unsupported`. Native and Chromium frames are never
mixed silently in one scene. The browser backend is selected explicitly today and its
receipt records browser identity, capture protocol, timing and diagnostics. It keeps a
page resident, acknowledges `hf-seek` work before capture, spools one PNG at a time and
releases Chrome before the separate encoder phase. Versioned progress, cooperative
cancellation, digest-checked PNG checkpoints, resume and a bounded worker pool are
implemented. Screenshot workers may share one browser process through independent
targets/sessions; begin-frame stays process-isolated because it drives a browser-level
compositor clock. The main thread owns shared-browser lifetime, aggregates events and a
single encoder preserves frame order. `doctor` reports the browser version, expected
capture protocol and separate shared-screenshot/shared-begin-frame capabilities.
OS file leases protect same-key capture/checkpoint/eviction while allowing independent
encoders after unlock; explicit byte budgets evict inactive old keys through a Windows-
safe quarantine rename. Resource-aware worker/protocol calibration is implemented with a
startup available-RAM snapshot, explicit memory budget and observed process-tree RSS
downshifting/upshifting. Encoded cache invalidation uses content-addressed H.264 segments,
concurrent segment encoding and optional capture/encode overlap. PNG capture still uses
whole-tree checkpoint keys across edits; within a run, a conservatively classified static
document captures once and reuses that PNG for every missing frame, while scripted or
time-dependent pages remain frame-by-frame. Browser provisioning is implemented. Arbitrary
pixel-dependency capture skipping across edits, background maintenance, durable telemetry
sinks and VRAM measurement remain open; passing one WebGL corpus does not make automatic
routing safe.

The Rust Web Runtime uses versioned `renderweave.web-diagnostics.v1` receipts alongside its
legacy diagnostic strings. Known skipped script/media behaviors carry stable codes and an
explicit browser-fallback flag. WebGL accounting distinguishes completed GPU, deferred GPU,
CPU reference fallback and unclassified linked draws. These reports describe observed
compatibility gaps and path usage; they do not claim general Chrome equivalence.
