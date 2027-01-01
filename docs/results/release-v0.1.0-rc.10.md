# RenderWeave v0.1.0-rc.10 public prerelease

`v0.1.0-rc.10` is the current public prerelease. It adds entry-module integrity
verification to the external import map and SHA-2 integrity capabilities already in
RC9. The tag points to `6fbc65ef205ee6a488daba2f796300a7505f4ba3`; Release run
[53153854508](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53153854508)
completed successfully on attempt 2.

Public URL:
<https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.10>

## Published artifacts

| Artifact | Bytes | SHA-256 |
|---|---:|---|
| `renderweave-v0.1.0-rc.10-linux-x86_64.tar.gz` | 27,905,598 | `7ebafafc006d6a93796dbaefad6dbdd4eb382e7902d338f5800ff497667df0aa` |
| `renderweave-v0.1.0-rc.10-macos-aarch64.tar.gz` | 24,695,323 | `cdb3eb1da993c53a0560f02b30fdfb245d92d3762da1fa0825a8dca7c89c2965` |
| `renderweave-v0.1.0-rc.10-windows-x86_64.zip` | 28,250,910 | `34ff6c057d91c55f3f6d7108d9a31036bb98c043a73c1b4dee792db21046bef2` |

All three downloaded archives matched the published combined `SHA256SUMS` exactly.

## Runner recovery

Attempt 1 completed Linux and Windows successfully. The macOS job never obtained a
hosted runner and was cancelled by GitHub after 15 minutes in queue; no test or build
step ran. Linux and Windows artifacts were retained. The standard GitHub
`rerun-failed-jobs` operation was used for attempt 2, which reran only macOS and the
blocked publish job. macOS then acquired a runner, passed the complete locked workspace
suite, built both release binaries, packaged and uploaded. Publish completed only after
all three platforms were successful.

## Published binary verification

The downloaded Windows archive was extracted and its executable reported
`rweave 0.1.0`. It then loaded `module-integrity.html`; the entry-module SRI check and
imported-module SHA-384 mapping passed. `render-web-preview` emitted the expected
165-byte, 16x16 PNG with pixel hash `51d88627df287325` in 19 ms.

Release jobs passed WebRuntime **67/67**, script boundary **10/10**, strict release
tests and packaging on all three operating systems. RC10 remains a prerelease for the
declared scope. Package maps, remote mapped modules/maps, broader production project
acceptance and stable 1.0 remain open. No language model ran and token evidence is
unchanged.

## Published MCP acceptance

The packaged `rweave-mcp.exe` was started in a fresh workspace restricted with `--root`.
Over real newline-delimited stdio JSON-RPC it completed:

1. `initialize`, reporting server `renderweave` version `0.1.0`;
2. `tools/list`, exposing all 8 tools;
3. atomic `patch_scene` changing only accent `fill`, with before/after revision and
   dirty frames 0-9;
4. `render_preview` to a 160x100, 743-byte PNG;
5. `render_scene` to a valid 160x100 H.264 MP4 with 10 frames, 4,852 bytes and 79 ms
   encoder receipt.

FFprobe independently confirmed `h264`, 160x100 and `nb_frames=10`. The structured
receipt, digest and probe output are in
[the RC10 MCP acceptance JSON](release-v0.1.0-rc.10-mcp-acceptance.json). No model ran.
