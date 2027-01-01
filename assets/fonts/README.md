# Bundled font assets

`Inter-400.woff2`, `Inter-700.woff2`, and `Inter-900.woff2` are the unmodified Latin
Inter faces embedded by HyperFrames 0.10.81's deterministic font mapper. They come from
`@fontsource/inter` and are redistributed under the SIL Open Font License 1.1 in
`LICENSE-Inter.txt`.

`Inter-600.woff2` is the pinned Google Fonts Inter v21 SemiBold TTF from
`fixtures/fonts/inter/Inter-SemiBold.ttf`, losslessly wrapped as WOFF2 for HyperFrames'
weight-600 supplemental face. It uses the same embedded Inter license.

`Outfit-400.woff2`, `Outfit-700.woff2`, and `Outfit-900.woff2` are the corresponding
unmodified `@fontsource/outfit` faces from the same HyperFrames font map. Their license is
in `LICENSE-Outfit.txt`.

RenderWeave embeds them only for composition documents that use HyperFrames' mapped
font families. This keeps the family fallback independent of fonts installed on the
render host. Ordinary HTML retains the browser's normal system-font resolution.

| File | SHA-256 |
|---|---|
| `Inter-400.woff2` | `8909904ab6c872eb994093482a88a28eca2cd95912d7b6fecd72103b0dc07edc` |
| `Inter-700.woff2` | `6f56409fd3d64bb85f7d70bce20749db2d66b6d63cec586cc22d1c761be2491` |
| `Inter-600.woff2` | `9afa1c4954c97584e2977b1dc4a50b4fd338566b7aa3253d8cbe5011dbcedd9c` |
| `Inter-900.woff2` | `d5c0ed7b8b5dde97d48b97947d740bbd8ad3ba9f2c5cc6b8280f16acba2d828e` |
| `Outfit-400.woff2` | `71f028fd2349990b3f8aa643abe767e82e0f596be407ae66f0004ff164121bdb` |
| `Outfit-700.woff2` | `5d5e3734089a74707292ce8a3e186def34cd63e33879f9ac3689a8d8da9d0706` |
| `Outfit-900.woff2` | `090bdae2e8f2fdc962732c8f918d57c5501737c6826be989bcd770860ec19f85` |
