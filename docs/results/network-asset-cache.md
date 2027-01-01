# Pinned, allowlisted network assets

RenderWeave can now consume explicitly authorized HTTP(S) resources while retaining
offline reproducibility. Network access remains disabled by default. It activates only
when both RW_NETWORK_ALLOW and RW_ASSET_CACHE_DIR are set. RW_NETWORK_REFRESH=1 is a
separate per-process opt-in that fetches each allowlisted URL once and atomically
replaces its pinned cache entry.

The Blitz NetProvider and image load_reference path share the same cache. Every URL maps
to a content-independent cache key; the body is stored separately with its SHA-256
digest. Normal runs verify cached bytes and never contact the server. Requests are GET
only, redirects are disabled, the global timeout is 10 seconds, and response bodies are
limited to 64 MiB.

Before frame/artifact keys are finalized, explicit network references and CSS-relative
url() resources are recursively fetched, verified and included in the dependency hash.
Changing only remote bytes therefore changes frame/artifact identity even when the URL
is unchanged.

## Release probe

The fixture links a remote CSS file. That CSS contains a relative url('tile.png') load.
A local HTTP server provides version 1 red and version 2 green tiles.

| Run | Network | Result |
|---|---|---|
| cold v1 | online, refresh off, empty cache | fetched CSS + relative PNG; pixel **(220,39,39)** |
| warm v1 | **server returns 503** | artifact hit, identical SHA-256, pixel **(220,39,39)** |
| refresh v2 | online, refresh on | fetched both changed resources; pixel **(39,199,79)**, new hash |
| warm v2 | **server returns 503** | artifact hit, refreshed hash reproduced |

All **13/13** checks passed. The server saw exactly four requests: two for cold v1 and
two for refresh v2. Both offline runs made zero requests. Cache contents were two
verified .bin/.sha256 pairs.

The cold CLI receipt was 109 ms, offline artifact hit 5 ms, refresh 89 ms and refreshed
offline hit 4 ms. External process wall including startup was 203.2, 84.8, 183.2 and
87.8 ms respectively. These tiny startup-heavy samples prove the pinned/offline path
and invalidation behavior; they are not a general network speed claim.

## Failure policies

- A different disallowed authority fails before rendering with
  network resource host is not allowlisted.
- Flipping one cached body byte makes the next normal run fail with
  cached network resource failed SHA-256 verification; the corrupted body is not used.
- A remote content change is invisible to the normal warm path until explicit refresh.
  Once refreshed, downstream frame/artifact keys invalidate and the rendered pixels and
  MP4 hash change.
- Redirects are not followed, preventing an allowed authority from silently forwarding
  to an unapproved host.

The existing local CSS/background/image probe still measures 46.620 dB PSNR against
Chrome and passes with network disabled. Web Audio media-source and initialization-time
audio probes also pass after adding ureq native-tls.

## Configuration and boundary

RW_NETWORK_ALLOW accepts comma-separated exact host or host:port entries, plus a
*.domain suffix form. Wildcard entries match the base domain and subdomains; a port
suffix restricts the authority. RW_ASSET_CACHE_DIR is mandatory when network is
enabled. Do not put credentials or secret query tokens in cached URLs because the URL
digest is the cache filename and URLs participate in dependency metadata.

The verified slice is remote CSS plus a CSS-relative PNG through Blitz. The provider is
also used by other CSS image/font fetches and image references, but those are not
separately claimed here. The later
[remote script report](remote-script-cache.md) adds pinned classic and ES module
execution. The later [network media report](network-media.md) adds pinned HTML H.264/WAV
sources. HTTP redirects, live/segmented streams, service workers and dynamic runtime
fetch() are not supported by this stage. Compression negotiation
follows ureq's native-tls defaults; only the
decoded response body is pinned.

This stage adds no model call or token result. Raw receipts, hashes, pixels and errors
are in [network-asset-cache.json](network-asset-cache.json). Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/network_asset_cache_probe.py
~~~
