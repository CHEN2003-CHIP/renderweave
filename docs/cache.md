# Content-addressed frame cache

The frame cache is keyed by the SHA-256 of the exact visual inputs consumed by the
reference rasterizer: canvas geometry and background plus every sampled node in paint
order. It deliberately excludes the scene revision and frame number, allowing frames
with identical sampled state to share an entry even when their timestamps differ.

Entries live under `<cache>/<renderer-abi>/<fingerprint-prefix>/<fingerprint>.rwf`.
The renderer ABI partitions entries because a rasterization change may alter pixels for
an otherwise identical fingerprint. Profiles with different pixel semantics must bump
that ABI or provide a distinct cache namespace.

Each `.rwf` file contains:

1. ASCII magic `RWFRAME2` (8 bytes).
2. Width and height as little-endian `u32` values (8 bytes).
3. SHA-256 of the raw pixel payload (32 bytes).
4. Uncompressed payload size as a little-endian `u32` (4 bytes).
5. An LZ4 block containing tight row-major straight-alpha RGBA8 pixels.

Cache reads verify structure, dimensions, payload length and checksum. Invalid entries
are misses and are replaced after successful rendering. Writes go to a unique temporary
file and are published by rename.

`render-cached` reports `total`, `hits` and `misses`. These are per scheduled frame:
within one program, later frames with the same fingerprint as an earlier frame are
counted as hits. A static ten-frame title can therefore report one miss and nine hits
without any pre-existing disk entry.

The current store uses LZ4 to reduce disk traffic for flat UI graphics. Tile-level reuse,
encoded GOP reuse and bounded eviction are later layers; they must preserve the same
fingerprint and ABI rules. The checksum always covers the decompressed pixels, so it
detects both damaged compressed bytes and incorrect decompression.
