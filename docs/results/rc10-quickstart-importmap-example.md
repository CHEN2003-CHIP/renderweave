# Packaged ES-module/import-map quickstart example

The binary distribution previously included only the native HTML poster example.
This stage adds a dependency-free Web Runtime example under `examples/web-importmap/`:

- `index.html` declares an inline import map mapping `@demo/draw` to `./draw.mjs`;
- a module script installs the explicit-time hook `globalThis.__rw_set_time`;
- `draw.mjs` renders a deterministic animated Canvas gradient, orbit and progress bar;
- no GSAP, network resource, font download or package dependency is required.

## Public RC10 binary smoke

The downloaded public RC10 Windows executable was used unchanged to render the example:

| Property | Result |
|---|---:|
| Frames / size / rate | 24 / 640x360 / 24 fps |
| Codec | h264 |
| Output bytes | 80,145 |
| Encoder receipt | 196 ms |
| FFprobe frames | 24 |

The published executable SHA-256 was
`31f33e163207dae98f4a244e9547917c03f4fe35e04b7f6841fd6c559109595a`.
This proves the example works with the current public module resolver.

## Packaging check

`scripts/package_release.py` now copies the complete `examples/web-importmap/` tree into
each archive. A local Windows packaging dry run produced a 28,489,996-byte ZIP containing
10 entries and a nine-file internal manifest, including `examples/poster.html`,
`examples/web-importmap/index.html` and `examples/web-importmap/draw.mjs`. Its dry-run
SHA-256 was `c2997ffcc38eb456420f1af0e62624cc65d48c2d6c71664bdba762c629e283b1`;
it is not a published asset and is recorded only as packaging evidence.

Published RC10 archives predate this example addition. The recursive example packaging
and updated `INSTALL.md` instructions will be included in the next release candidate.
No language model ran and token evidence is unchanged.
