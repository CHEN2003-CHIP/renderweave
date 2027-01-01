# Bundled font assets

`Inter-400.woff2`, `Inter-700.woff2`, and `Inter-900.woff2` are the unmodified Latin
Inter faces embedded by HyperFrames 0.10.81's deterministic font mapper. They come from
`@fontsource/inter` and are redistributed under the SIL Open Font License 1.1 in
`LICENSE-Inter.txt`.

RenderWeave embeds them only for composition documents that use HyperFrames' mapped
font families. This keeps the family fallback independent of fonts installed on the
render host. Ordinary HTML retains the browser's normal system-font resolution.

| File | SHA-256 |
|---|---|
| `Inter-400.woff2` | `8909904ab6c872eb994093482a88a28eca2cd95912d7b6fecd72103b0dc07edc` |
| `Inter-700.woff2` | `6f56409fd3d64bb85f7d70bce20749db2d66b6d63cec586cc22d1c761be2491` |
| `Inter-900.woff2` | `d5c0ed7b8b5dde97d48b97947d740bbd8ad3ba9f2c5cc6b8280f16acba2d828e` |
