# RenderWeave v0.1.0-rc.9 public prerelease

`v0.1.0-rc.9` is the current public RenderWeave prerelease. It packages external local
import maps, SHA-2 import-map integrity metadata and the scoped/dynamic module resolver
after three-platform verification. The tag points to
`a69e44b125175db324eaaf78999752ed5db4e022`; Release run
[53151137158](https://github.com/CHEN2003-CHIP/renderweave/actions/runs/53151137158)
completed successfully.

Public URL:
<https://github.com/CHEN2003-CHIP/renderweave/releases/tag/v0.1.0-rc.9>

## Published artifacts

| Artifact | Bytes | SHA-256 |
|---|---:|---|
| `renderweave-v0.1.0-rc.9-linux-x86_64.tar.gz` | 27,906,953 | `11321f61e7de0da0c727c4b2ebfcb07e2a328646458c0ba72636f46401f8aad0` |
| `renderweave-v0.1.0-rc.9-macos-aarch64.tar.gz` | 24,694,693 | `a9d113b097f182f3cb87b6388a384f43444debba26ab1a4f6db1814303c04f8e` |
| `renderweave-v0.1.0-rc.9-windows-x86_64.zip` | 28,250,627 | `9d3d75d4a794ddfe5d4e1d57edbd8bda8cf0c63a89a5aa9d54eb1e31ab281899` |

The three sidecar checksums and combined `SHA256SUMS` are also published. All three
downloaded archives matched the combined file exactly.

## Release checks

Linux x86_64, macOS aarch64 and Windows x86_64 each completed:

1. the complete locked workspace suite, including WebRuntime 67/67 and script boundary
   9/9;
2. release builds of `rweave` and `rweave-mcp`;
3. archive packaging, internal per-file manifests and archive checksums;
4. artifact upload before the publish job was allowed to start.

The downloaded and extracted Windows RC9 binary was then used unchanged to render
`module-integrity.html`. Its SHA-384 mapping passed verification and
`render-web-preview` emitted a 165-byte, 16x16 PNG with pixel hash
`51d88627df287325` in 14 ms. This verifies the published executable includes the
integrity-enabled Loader, not just a local debug build.

RC9 remains a prerelease for the declared supported scope. Package maps and remote
mapped modules/maps remain open, as do broader real external-project acceptance and
stable 1.0. No language model ran in the release pipeline and token evidence does not
change.
