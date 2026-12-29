# RenderWeave

[![CI](https://github.com/CHEN2003-CHIP/renderweave/actions/workflows/ci.yml/badge.svg)](https://github.com/CHEN2003-CHIP/renderweave/actions/workflows/ci.yml)
[![MIT License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust 1.95+](https://img.shields.io/badge/rust-1.95%2B-orange.svg)](rust-toolchain.toml)

RenderWeave is an agent-native, deterministic HTML-to-video renderer written in Rust.
It compiles a supported HTML/CSS scene subset into a versioned scene graph, renders
frames without a browser process, and exposes semantic edit, inspection and rendering
operations to both humans and coding agents.

> Status: early implementation. The public API and scene format are not stable yet.

The native reference renderer includes deterministic rectangular painting, animated
translation/opacity and single-line text rasterized with embedded DejaVu Sans.

## Why another renderer?

Chromium-based pipelines provide excellent compatibility, but repurpose a very large
runtime for frame generation. RenderWeave keeps compatibility behind an explicit
capability boundary and builds the deterministic, incremental path as the native engine.

See [the architecture](docs/architecture.md), [the raw frame contract](docs/raw-format.md),
[the implementation plan](docs/plans/0001-foundation.md), and [the delivery roadmap](docs/roadmap.md).

## Workspace

- `renderweave-ir`: immutable scene model, deterministic timeline and content hashes.
- `renderweave-render`: reference rasterizer and frame-level change analysis.
- `renderweave-cache`: verified content-addressed frame reuse and self-repair.
- `renderweave-html`: HTML5 parsing and explicit inline-CSS subset compilation.
- `renderweave-encode`: reusable RGBA buffers streamed directly to FFmpeg.
- `renderweave-agent`: transactional node patches and compact edit receipts.
- `renderweave-mcp`: local stdio MCP adapter with inspection and semantic patching.
- `renderweave-cli`: JSON inspection and rendering entry point.

## Development

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

```sh
cargo run --release -q -p renderweave-cli -- inspect fixtures/basic/scene.json
cargo run --release -q -p renderweave-cli -- render-raw --scene fixtures/basic/scene.json --output frames.rgba
cargo run --release -q -p renderweave-cli -- render-cached --scene fixtures/basic/scene.json --cache-dir .renderweave-cache
cargo run --release -q -p renderweave-cli -- import-html --input fixtures/html/poster.html --output poster.scene.json --fps 10 --duration-us 1000000
cargo run --release -q -p renderweave-cli -- encode --scene poster.scene.json --output poster.mp4
cargo run --release -q -p renderweave-cli -- render-html --input fixtures/html/poster.html --output poster.mp4 --width 160 --height 100 --fps 10 --duration-us 1000000
cargo run --release -q -p renderweave-cli -- patch --scene fixtures/basic/scene.json --patch fixtures/basic/patch.json --output next.scene.json
cargo run --release -q -p renderweave-cli -- patch-batch --scene fixtures/basic/scene.json --patches batch.json --output next.scene.json
cargo run --release -q -p renderweave-mcp --bin rweave-mcp
cargo run --release -q -p renderweave-cli -- scene-schema > docs/scene.schema.json
cargo run --release -q -p renderweave-cli -- doctor
```

The checked-in [Scene JSON Schema](docs/scene.schema.json) describes the serialized IR.
Semantic constraints remain enforced by `Scene::validate` before hashing or rendering.

## License

MIT.
