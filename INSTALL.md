# Install a RenderWeave binary package

Release archives contain the `rweave` command and the `rweave-mcp` stdio server, their
licences and notices, a short HTML example, and `release-manifest.json`. The archive
name declares its platform and CPU architecture.

RenderWeave invokes FFmpeg for final H.264/AAC delivery. Install FFmpeg and FFprobe with
`libx264` and AAC support, or pass an explicit executable path to `rweave`. The binary
does not bundle FFmpeg.

## Verify and extract

Download the archive and its adjacent `.sha256` file from the same release.
Replace `X.Y.Z` in the following examples with that release version.

Linux:

```sh
sha256sum -c renderweave-vX.Y.Z-linux-x86_64.tar.gz.sha256
tar -xzf renderweave-vX.Y.Z-linux-x86_64.tar.gz
```

macOS:

```sh
ARCH=aarch64 # use x86_64 on an Intel Mac
shasum -a 256 -c "renderweave-vX.Y.Z-macos-$ARCH.tar.gz.sha256"
tar -xzf "renderweave-vX.Y.Z-macos-$ARCH.tar.gz"
```

The actual filename states the runner architecture, `x86_64` or `aarch64` for tar.gz
packages and `x86_64` for the current Windows package.

Windows PowerShell:

```powershell
$archive = "renderweave-vX.Y.Z-windows-x86_64.zip"
$expected = (Get-Content "$archive.sha256").Split(" ")[0]
$actual = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actual -ne $expected) { throw "RenderWeave archive checksum mismatch" }
Expand-Archive $archive
```

The release job also publishes one combined `SHA256SUMS` file. Each archive contains
`release-manifest.json` with the SHA-256 and byte size of every packaged file.

## Run the first render

From the extracted directory, confirm encoder discovery and render the included
example:

```sh
./bin/rweave doctor
./bin/rweave render-html \
  --input examples/poster.html \
  --output poster.mp4 \
  --width 640 --height 360 --fps 24 --duration-us 1000000
```

`rweave doctor` emits `renderweave.doctor.v1` JSON. Besides FFmpeg, `libx264` and AAC
availability, it reports the binary's version, target OS/architecture, compiled rendering
and module capabilities, and known unsupported boundaries. Missing FFmpeg is a normal
preflight result with a successful exit, so installers and agents can present a concrete
remediation instead of parsing stderr.

On Windows use `bin\rweave.exe`; on a missing FFmpeg dependency, pass
`--ffmpeg C:\path\to\ffmpeg.exe`. The command prints a JSON receipt only after the
complete output has been published.

Remote assets stay disabled unless `RW_NETWORK_ALLOW` names permitted hosts and
`RW_ASSET_CACHE_DIR` provides a verified content cache. HTTPS uses operating-system trust
roots. See the packaged [network policy](docs/network.md); allowing a host does not claim
arbitrary website compatibility.

The package also includes a dependency-free ES-module/import-map Canvas example:

```sh
./bin/rweave render-web \
  --input examples/web-importmap/index.html \
  --output module-demo.mp4 \
  --width 640 --height 360 --fps 24 --frames 24 \
  --ffmpeg /path/to/ffmpeg
```

`index.html` maps the bare specifier `@demo/draw` to `./draw.mjs` with an inline
import map; the module draws a deterministic animated Canvas frame through
`globalThis.__rw_set_time`. This produces a 24-frame, video-only H.264 MP4 and is a
direct smoke test of the packaged module runtime.

The verified rendering scope is broader than this small native-HTML example. See the
packaged README for scripted web video, Canvas 2D, WebGL, audio, caching, resumable
rendering and measured evidence. Unsupported pages return typed errors; this binary is
not a general Chrome replacement.

## Configure MCP

Point an MCP client at `bin/rweave-mcp` (or `bin\rweave-mcp.exe`) and restrict file
operations to a project with `--root`:

```json
{
  "mcpServers": {
    "renderweave": {
      "command": "/absolute/path/to/renderweave/bin/rweave-mcp",
      "args": ["--root", "/absolute/path/to/project"]
    }
  }
}
```

The server uses newline-delimited JSON-RPC over standard input and output. It supports
compact scene edits, inspection, preview and MP4 rendering without asking the model to
rewrite the complete scene.
