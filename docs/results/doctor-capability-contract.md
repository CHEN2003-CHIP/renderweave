# Doctor v1 capability self-report

> Historical RC11/RC12 result: the published RC12 binary still reports `package_maps` as
> unsupported. After RC12, the source branch implemented local package imports and changed
> doctor to `capabilities.modules.package_import_maps=true` while retaining only
> `remote_mapped_bare_modules`. See the [package-import evidence](package-import-maps.md).
> The observations below are preserved for the shipped binary and are not rewritten as if
> the later change had been present in RC12.

> Current source extension: doctor now also reports `capabilities.network`
> (`disabled_by_default`, allowlisted HTTPS assets, pinned cache, `native-tls-platform-roots`
> and the three configuration variables) and
> `capabilities.rendering.svg_geometry_total_length=true`. The later SVG stylesheet work
> also reports `svg_stylesheet_presentation_properties=true` after the official NYT frame
> reached 33.8524 dB against HyperFrames; see the
> [official project acceptance](hyperframes-nyt-graph-acceptance.md).
> `tiled_gradient_backgrounds=true` was added after the official decision-tree project
> exercised 5,184 repeating radial-gradient tiles; see the
> [decision-tree acceptance](hyperframes-decision-tree-acceptance.md).

Date: 2027-01-01. Scope: source branch `feat/highres-chrome-conformance`, after
`v0.1.0-rc.11`; this report is not a claim that RC11 contains the change.

`rweave doctor` now emits the versioned `renderweave.doctor.v1` JSON contract. The report
keeps the four existing FFmpeg fields and adds `aac_available`. It identifies RenderWeave,
the `rweave` binary and its version; reports OS and architecture; summarizes compiled
rendering, offline media, module-resolution and output capabilities; and names two known
module boundaries: `package_maps` and `remote_mapped_bare_modules`.

The capability flags describe the declared Rust runtime subset. They are not a claim of
full browser API coverage. Dependency readiness is reported separately through the
top-level FFmpeg, `libx264` and AAC fields and through the corresponding output flags.
Missing FFmpeg remains a successful JSON diagnostic rather than a process failure.

## Observed checks

- A missing FFmpeg executable returned JSON with `ffmpeg_available: false`, null version,
  false `libx264`/AAC readiness, schema `renderweave.doctor.v1`, and the compiled capability
  and unsupported lists.
- Local FFmpeg 9.1 returned `ffmpeg_available: true`, `libx264_available: true` and
  `aac_available: true`. Its version row was the complete first line from `ffmpeg -version`.
- Encoder names are parsed from FFmpeg's encoder-name column. Two unit regressions cover
  positive rows and reject descriptions that merely mention an encoder name.
- `cargo test -p renderweave-cli` passes 2 binary unit tests and 15 CLI integration tests.
- `cargo clippy -p renderweave-cli --all-targets -- -D warnings` passes.
- Full-workspace `cargo clippy --workspace --all-targets -- -D warnings` currently stops
  on an unrelated existing line-count warning in
  `crates/renderweave-glsl/tests/gpu.rs:1332` (105/100 lines). This doctor change does not
  suppress or claim to fix that warning.

This improves installation diagnosis and machine-readable boundary disclosure. It does
not add rendering throughput, invoke a model or change token measurements. The planning
index therefore remains about 99%, and the existing supported-scope limitations and
rolling 4–8 week stable-release estimate remain in force. The next prerelease, rather
than RC11, is expected to ship this report.
