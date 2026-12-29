# Contributing

RenderWeave is in an early, API-unstable phase. Keep changes small, deterministic and
inside one crate boundary unless an architecture decision requires otherwise.

Before opening a pull request run:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
```

When changing encoding, install FFmpeg and run the real integration test:

```sh
cargo test -p renderweave-encode --test encode -- --nocapture
```

The test prints a skip message only when FFmpeg is unavailable; CI's encode job installs
FFmpeg and must execute the real encode/decode path. It also uploads the rendered demo
MP4 as a short-lived workflow artifact for inspection.

New rendering features need a failing test first, deterministic image assertions where
possible and documentation of unsupported inputs. Performance changes must update a
reproducible benchmark and include the command, machine profile and raw result. Do not
compare an RGBA microbenchmark with another project's complete MP4 pipeline.

Use conventional commit subjects (`feat`, `fix`, `perf`, `docs`, `test`, `chore`). Avoid
committing generated frames, MP4 files, `target/`, credentials or local cache directories.
