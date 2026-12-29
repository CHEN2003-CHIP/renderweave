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

Implemented MCP methods are `initialize`, `notifications/initialized`, `ping`,
`tools/list` and `tools/call`. The adapter currently advertises two tools:

- `inspect_scene`: validates `scene_path` and returns compact revision, dimensions,
  frame/node counts and native animation capabilities.
- `patch_scene`: accepts `scene_path`, `output_path` and an inline `patch` object with
  stable ID plus `fill` and/or base `opacity`; it writes the next scene and returns the
  compact transactional receipt with revisions and dirty frames.

Protocol integration test starts the actual binary and verifies initialization, tool
discovery and a real patch call. The server currently runs with the user's local file
permissions and is intended for local trusted clients. Workspace-root enforcement,
render/encode tools, cancellation and authentication are later work; do not expose the
stdio process as a network service.
