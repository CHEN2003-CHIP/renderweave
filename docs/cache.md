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

## In-process decoded frame layer

Each live `FrameCache` also owns a bounded decoded-frame map shared across clones. It is
limited to 256 MiB; new entries are skipped once that budget would be exceeded. A memory
hit avoids file reads, LZ4 decompression, checksum work and renderer validation while
still returning an owned `RgbaFrame`. Disk remains the cross-process source of truth, and
the corrupt-entry repair test reopens the cache to exercise that path.

On the 1080p/30-frame reference fixture, adding this layer reduced warm-cache rendering
from about 265 ms to 44.8 ms and a 28-hit/2-miss single-node edit from about 286 ms to
88.6 ms. These are in-process results for a long-lived worker/daemon; separate CLI
invocations only benefit after loading frames from disk.

The current store uses LZ4 to reduce disk traffic for flat UI graphics. Tile-level reuse,
native disk eviction and encoded GOP reuse are later layers; they must preserve the same
fingerprint and ABI rules. The checksum always covers the decompressed pixels, so it
detects both damaged compressed bytes and incorrect decompression.

## Generic RGBA checkpoints

`RgbaCache` exposes the same verified `.rwf` format to non-Scene producers such as the
scripted Web video renderer. Keys are caller-supplied 64-character hexadecimal SHA-256
values. The default cache retains at most 100,000 entries / 8 GiB of compressed files;
each cache shares a process-local LRU index across worker clones and evicts old files
after atomic writes. `open_with_limits` allows explicit budgets, with zero disabling one
limit. Completed encoded-video files use a separate sidecar-verified artifact cache with
its own default budget of 256 files / 32 GiB, pruning oldest modification times and
paired sidecars while protecting the active key.
