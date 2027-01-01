# RenderWeave v0.1.0-rc.7 cross-platform prerelease

`v0.1.0-rc.7` is the first published RenderWeave binary prerelease. It was created from
commit `a1a0bcbf3d88637243d4ffef64ef272e69dc9b93` by
[Release run 53142884865](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53142884865),
which completed successfully on all four jobs:

| Job | Conclusion | Duration boundary |
|---|---|---|
| Package Linux | success | 13:08:33-13:18:13 UTC |
| Package macOS | success | 13:08:35-13:21:28 UTC |
| Package Windows | success | 13:08:34-13:24:19 UTC |
| Publish GitHub release | success | 13:24:22-13:24:35 UTC |

Each package job ran `cargo test --workspace --locked`, built both product binaries in
release mode, packaged them, generated checksums and uploaded the artifacts. The
publish job was blocked until all three platforms succeeded.

The public prerelease is at
<https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.7>.

## Published artifacts

| Artifact | Bytes | SHA-256 |
|---|---:|---|
| `renderweave-v0.1.0-rc.7-linux-x86_64.tar.gz` | 27,858,897 | `c8bdf154f8cb68ac482e6265a4484290135c739ff26bc3fc75bcaffdf68404b2` |
| `renderweave-v0.1.0-rc.7-macos-aarch64.tar.gz` | 24,652,515 | `49f6b08a786197527a42cc9d5825755569c1e3d391faeda6f39553da346c49f1` |
| `renderweave-v0.1.0-rc.7-windows-x86_64.zip` | 28,198,780 | `3e008eefbfe1f1ba2d183323cc8b832183a6d44a921edaadf0d7d39f1439f242` |

The release also contains the three sidecar `.sha256` files and the combined
`SHA256SUMS`. Downloaded copies of all three archives matched `SHA256SUMS` exactly.
The published Windows archive was extracted and its binary ran `rweave 0.1.0` and
`rweave doctor`; doctor found FFmpeg 9.1 and libx264. Its internal manifest reported
version `v0.1.0-rc.7`, platform `windows`, architecture `x86_64`, and seven verified
files.

## Cross-platform failures found and fixed

The first six candidate tags were never published. Their failed workflows uncovered
real portability requirements rather than being hidden:

1. The Linux builder required `fontconfig.pc`; release and normal CI now install
   `pkg-config` and `libfontconfig1-dev`.
2. The minimal Linux runner lacked fonts; CI now installs `fonts-dejavu-core`.
3. Canvas requests for an unavailable named family could still fail after generic
   lookup. Product resolution now falls back from the requested family to known broad
   fonts (`DejaVu Sans`, `Noto Sans`, `Liberation Sans`), then generic sans-serif, then
   any installed face. Existing target fonts keep their original resolution path.
4. The Arabic shaping regression had encoded Arial-specific advance and ascent numbers.
   It now checks font-independent invariants: connected advance does not increase,
   glyphs paint in the expected em-box band, and contextual text drawing differs from
   separately drawn isolated characters.

Only `v0.1.0-rc.7` remains as the published candidate. Earlier failed candidate tags
were removed; the normal CI workflow received the same Linux system dependencies.

## Boundary

This prerelease provides downloadable Linux x86_64, macOS aarch64 and Windows x86_64
packages for the repository's declared supported scope. It is marked GitHub
prerelease and is not a stable 1.0 compatibility claim. Nested component graphs,
import maps, dynamic modules, remote production assets, broader browser conformance
and larger cross-model token/TCO trials remain future gates. No language model ran in
the release pipeline, so token evidence does not change.
