# RenderWeave v0.1.0-rc.11 public prerelease

`v0.1.0-rc.11` is the current public prerelease. It packages the dependency-free
ES-module/import-map quickstart example into all platform archives and includes all
module integrity and rendering work from RC10. The tag points to
`249e85ff3b901466320d7a88e10d684193150fcc`; Release run
[53158383145](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53158383145)
completed successfully on attempt 2.

Public URL:
<https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.11>

## Published artifacts

| Artifact | Bytes | SHA-256 |
|---|---:|---|
| `renderweave-v0.1.0-rc.11-linux-x86_64.tar.gz` | 27,907,561 | `5c1068b66c930f443fd022edeb2c65cc97c38fb9fb60c3b552de69eed2efd501` |
| `renderweave-v0.1.0-rc.11-macos-aarch64.tar.gz` | 24,696,425 | `6abdda7fc9833eb69b562c647b3490782eba1b744ef4d7834cff54caaa8b0677` |
| `renderweave-v0.1.0-rc.11-windows-x86_64.zip` | 28,252,707 | `bc81ea95ecbfb5f76e8da77a9772295755e22cf2ee9a2a797531f6c8b1e057c4` |

All three downloaded archives matched the published combined `SHA256SUMS`.

## Runner recovery

Attempt 1 completed Linux and Windows successfully. macOS again waited without a
hosted runner and was cancelled after 15 minutes before executing a step. Standard
`rerun-failed-jobs` attempt 2 reran only macOS and publish while preserving the
successful Linux/Windows artifacts. macOS acquired a runner after roughly five minutes,
passed the complete locked workspace suite, built both release binaries, packaged and
uploaded. Publish then completed successfully.

## Packaged quickstart smoke

The downloaded Windows archive was extracted. Its package contained:

- `examples/web-importmap/index.html`;
- `examples/web-importmap/draw.mjs`;
- the existing native poster example and all documentation/manifests.

The packaged `rweave.exe` was then run directly against the packaged `index.html`. The
inline import map resolved `@demo/draw` to the relative Canvas module, and the binary
completed 24 frames at 640x360 with an **80,145-byte** video-only H.264 output in
**191 ms** encoder receipt. FFprobe independently confirmed `h264`, 640x360 and
`nb_frames=24`.

This closes the packaging gap recorded in the quickstart report: the module example is
now available from the public download rather than only the source checkout. RC11
remains a prerelease for the declared supported scope. Package maps, remote mapped
modules/maps and broader external-project acceptance remain open. No language model
ran and token evidence does not change.
