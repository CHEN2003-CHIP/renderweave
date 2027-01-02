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
`tools/list` and `tools/call`. The adapter currently advertises eight tools:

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
- `render_web_preview`: accepts `input_path`, `output_path` and optional `width`, `height`
  and `time`; it executes scripted HTML/Three.js in the Rust Web Runtime and returns a
  compact PNG receipt. GPU admission remains controlled by the server process's
  `RW_GPU_FRAGMENTS` / `RW_GPU_DEFER_BLEND` environment. When runtime findings or linked
  WebGL draws exist, the receipt includes `diagnostics` and
  `renderweave.web-diagnostics.v1`; ordinary clean receipts omit both to preserve their
  compact payload. One complete JSON-RPC request
  plus receipt is 292 bytes / 98 `cl100k_base` tokens; see
  [`results/web-preview-tool.md`](results/web-preview-tool.md).
- `render_web`: accepts `input_path`, `output_path`, optional dimensions, `fps`, `frames`,
  `workers`, `ffmpeg`, preset, CRF, audio and `cache_dir`; it streams scripted Web/Three.js frames to a H.264 MP4.
  Static local `<audio src>` elements with `data-start`, `data-offset`, `data-duration`,
  `data-volume` and `loop` are mixed offline with the optional external audio input.
  Static local `<video src>` elements render as delayed/offset/looped video layers using
  the same `ffmpeg` executable and mix their audio unless `muted`.
  Scripts may replace an existing local video source; visual decoding and dimensions
  update immediately, while audio for dynamically assigned sources is not remixed.
  Script-created and appended local video nodes use the same visual pipeline.
  Static video candidates may be supplied as ordered local `<source src>` children;
  audio accepts a direct or first local source child.
  Pages may expose `__rw_set_time(seconds)` to update scene state before each explicit
  Rust timestamp sample. Before that hook, local video layers expose synchronized
  `currentTime`, `duration` and `ended` values; assigning `currentTime` seeks the layer.
  Diagnostic fields follow the same conditional rule as preview; ordinary clean receipts
  remain compact. One request plus receipt is 374 bytes / 119 `cl100k_base` tokens;
  see [`results/web-video-tool.md`](results/web-video-tool.md).

Protocol integration test starts the actual binary and verifies initialization, tool
discovery and a real patch call. A manual stdio smoke test called `render_scene` on the
animated HTML fixture with FFmpeg 9.1; it returned `{"bytes":2519,"elapsed_ms":73,"frames":10}`
and `ffprobe` confirmed `h264,160,100,10`. The server is intended for local stdio clients;
cancellation, request deadlines and authentication are later work. Do not expose the
stdio process as a network service.
