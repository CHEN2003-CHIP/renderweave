# Local MCP server

`rweave-mcp` is a newline-delimited JSON-RPC MCP server over stdio. It is intentionally
thin: tools call the same validated scene operations as the CLI, and tool execution
failures return MCP `isError: true` content without crashing the server session.

Install/build the binary:

```sh
cargo build --release -p renderweave-mcp
```

Example client configuration when `rweave-mcp` is on `PATH`:

```json
{
  "mcpServers": {
    "renderweave": {
      "command": "rweave-mcp",
      "args": []
    }
  }
}
```

Pass `--root /absolute/workspace` to confine scene or HTML inputs, patch outputs,
render outputs and external audio inputs. Paths are canonicalized and paths outside the root are rejected
with MCP tool error content. Without `--root`, the adapter retains the original local
single-user behaviour for backward compatibility.

Implemented MCP methods are `initialize`, `notifications/initialized`, `ping`,
`tools/list` and `tools/call`. The adapter currently advertises six tools:

- `inspect_scene`: validates `scene_path` and returns compact revision, dimensions,
  frame/node counts and native animation capabilities.
- `patch_scene`: accepts `scene_path`, `output_path` and an inline `patch` object with
  stable ID plus `fill`, base `opacity`, `x`, `y`, `width`, `height`, `translate` and/or
  `opacity_track`, `text`, `clear_text`, `clear_translate` or `clear_opacity_track`; it writes the next scene and returns the
  compact transactional receipt with revisions and dirty frames.
- `patch_nodes`: accepts an atomic `patches` array and returns a batch receipt with
  per-node fields and combined dirty frames; one failure discards the whole edit.
- `render_scene`: accepts `scene_path`, `output_path` and optional `ffmpeg`, `preset`
  and `crf`; it streams native frames to FFmpeg and returns frame count, output bytes
  and elapsed encode milliseconds.
- `render_preview`: accepts `scene_path`, `output_path` and optional `frame`; it renders
  one scheduled frame with the deterministic Rust rasterizer, writes a PNG and returns
  frame, dimensions, revision, file bytes and elapsed milliseconds without FFmpeg.
- `render_html`: accepts `input_path`, `output_path` and optional dimensions, frame
  rate, duration, FFmpeg, preset, CRF and audio; supported HTML is compiled and encoded
  in one tool call without writing an intermediate scene.

Protocol integration test starts the actual binary and verifies initialization, tool
discovery and a real patch call. A manual stdio smoke test called `render_scene` on the
animated HTML fixture with FFmpeg 9.1; it returned `{"bytes":2519,"elapsed_ms":73,"frames":10}`
and `ffprobe` confirmed `h264,160,100,10`. The server is intended for local stdio clients;
cancellation, request deadlines and authentication are later work. Do not expose the
stdio process as a network service.
