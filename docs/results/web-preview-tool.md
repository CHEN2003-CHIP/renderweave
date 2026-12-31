# Scripted Web preview through CLI and MCP

The scripted Rust Web Runtime is now reachable through product entry points instead of
benchmark-only binaries. Both interfaces call `ScriptedWebDocument` and produce one PNG
frame plus a compact receipt.

## Interfaces

```powershell
rweave render-web-preview `
  --input page.html --output preview.png `
  --width 1280 --height 720 --time 0.2
```

The MCP server advertises `render_web_preview` with `input_path`, `output_path` and
optional `width`, `height`, `time`. Width defaults to 1280, height to 720 and time to
zero. Under `--root`, both input and output are checked against the workspace boundary.
The receipt is:

```json
{"bytes":4099,"elapsed_ms":1240,"height":90,"pixel_hash_fnv64":"7c178168a6a0b37f","time":0.2,"width":160}
```

GPU behavior continues to use the existing explicit environment controls. A process
started with `RW_GPU_FRAGMENTS=1` and `RW_GPU_DEFER_BLEND=1` admits native resident
blending; omitting them keeps the deterministic CPU path. The CLI does not mutate its
own process environment, which avoids unsafe environment writes in Rust 2024.

## Validation

- The release CLI integration test writes `fixtures/web/ordinary.html` at 160x100, parses
  a compact JSON receipt and decodes the output with the PNG image decoder.
- The release MCP stdio test initializes the real binary, sees seven advertised tools,
  calls `render_web_preview` over newline-delimited JSON-RPC and decodes the resulting
  160x100 PNG. Existing patch and native preview calls remain in the same session.
- A manual release GPU smoke converted the transparent PBR Three.js fixture into a
  scripted HTML page, invoked `rweave render-web-preview` with native deferred blending
  enabled and produced a 4,099-byte 160x90 PNG. Its FNV-1a pixel hash was
  `7c178168a6a0b37f` and elapsed time was 1,240 ms including runtime/module initialization,
  render and PNG encoding.

## Protocol payload tokens

The benchmark uses `tiktoken-rs` with `cl100k_base`. One complete JSON-RPC
`render_web_preview` request plus the compact receipt above is 292 bytes and **98 tokens**.
The count covers protocol payload only, excluding system prompts, model reasoning, tool
discovery and retries. This is a compact-tool measurement, not a new model trial or a claim
of savings against every alternative workflow. Existing real-model MCP edit trials remain
the cross-model token evidence.

Raw benchmark output is reproduced with:

```powershell
cargo run --release -q -p renderweave-bench
```

The `agent_payload` section reports `web_preview_tool_bytes=292` and
`web_preview_tool_tokens=98`.
