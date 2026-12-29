# RenderWeave Foundation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the deterministic scene/timeline foundation and a native CPU reference renderer that can plan incremental work and emit dependency-free RGBA frames.

**Architecture:** `renderweave-ir` owns immutable scene data, integer time, easing, dependency-aware frame planning and canonical hashes. `renderweave-render` turns sampled scene state into RGBA pixels. `renderweave-cli` makes the engine observable through deterministic JSON. Later phases add HTML/CSS import, caching, FFmpeg encoding, agent commands and Chromium fallback without changing these boundaries.

**Tech Stack:** Rust 1.95 workspace, serde, serde_json, thiserror, sha2, clap.

---

### Task 1: Reproducible workspace and project contract

**Files:** `Cargo.toml`, `rust-toolchain.toml`, `LICENSE`, `.gitignore`, `deny.toml`, `README.md`, `docs/architecture.md`.

- [x] Record the original-system failure modes and explicit determinism boundary.
- [x] Add a reproducible Rust toolchain and workspace-wide lint policy.
- [x] Commit the stage as `docs: establish renderer architecture`.

### Task 2: Deterministic scene IR and timeline

**Files:** `crates/renderweave-ir/src/{lib.rs,scene.rs,timeline.rs,plan.rs,hash.rs}`.

- [x] Define stable node IDs, colours, rectangles, opacity and transform tracks.
- [x] Convert seconds to integer microseconds and reject non-finite or negative times.
- [x] Evaluate linear, quad-in/out, cubic-in/out and out-bounce easing using a frame-relative normalized clock.
- [x] Canonically serialize version 1 scenes and calculate SHA-256 revision IDs.
- [x] Track per-node animation intervals; report exact affected frame ranges for node edits, additions and removals.
- [x] Prove boundary behaviour and determinism with unit/property-style table tests.
- [ ] Commit the stage as `feat(ir): add deterministic scene and dirty-frame planning`.

### Task 3: Native CPU reference renderer

**Files:** `crates/renderweave-render/src/{lib.rs,canvas.rs,renderer.rs}`.

- [ ] Define tight RGBA8 frames with checked dimensions and stride.
- [ ] Clear the background in canonical sRGB RGBA bytes.
- [ ] Rasterize axis-aligned source-over rectangles with integer clipping and deterministic alpha rounding.
- [ ] Apply integer dimensions, fixed-point translation, opacity and z-order.
- [ ] Render the same revision twice and assert byte equality.
- [ ] Commit the stage as `feat(render): add deterministic CPU reference rasterizer`.

### Task 4: Executable inspection and rendering interface

**Files:** `crates/renderweave-cli/src/main.rs`, `fixtures/basic/scene.json`, `tests/cli.rs`.

- [ ] Provide `inspect` returning revision, frame count and native capabilities as JSON.
- [ ] Provide `plan-edit` returning affected frame ranges without rendering.
- [ ] Provide `render-raw` emitting a deterministic binary frame stream with a documented header.
- [ ] Test commands through the compiled binary on the checked-in fixture.
- [ ] Commit the stage as `feat(cli): expose inspection planning and raw rendering`.

### Task 5: Performance evidence

**Files:** `crates/renderweave-bench/src/main.rs`, `docs/results/0001-foundation.md`.

- [ ] Measure cold scene parse/hash, timeline planning and steady-state frame rasterization.
- [ ] Record machine, toolchain, fixture dimensions/frame count and exact commands.
- [ ] Add a reference Chromium/HyperFrames comparison harness in a later encoder phase; do not call raw RGBA production performance an MP4 comparison.
- [ ] Commit the stage as `bench: establish reference renderer baseline`.

### Later plans

- HTML/CSS/SVG import and capability diagnostics.
- Text shaping, font embedding and font-determinism tests.
- Content-addressed frame/GOP cache and edit-to-rerender benchmark.
- FFmpeg pipe encoding, audio mixing, streamed rendering and hardware encoders.
- Transactional agent API, CLI/MCP adapters, preview artifacts and token-usage evaluation.
- Parallel workers, crash recovery and deterministic resume.
- Chromium compatibility backend and conformance corpus.
