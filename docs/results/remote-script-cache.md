# Pinned remote classic scripts and ES module graphs

The network pinning policy now covers executable JavaScript. With RW_NETWORK_ALLOW and
RW_ASSET_CACHE_DIR configured, external classic scripts load only from verified pinned
bytes and execute through the existing QuickJS document-currentScript/load-event path.
Remote ES module entries are pinned recursively before QuickJS evaluation; a dedicated
resolver canonicalizes relative HTTP(S) specifiers and the loader can only return
sources already present in that pinned graph. Refresh, SHA-256 verification, redirect
rejection and size/time limits are shared with network CSS/image resources.

## Release fixture

The page loads two remote scripts from a local HTTP server:

- classic.js sets the left 40x40 box to red;
- entry.mjs imports color from the relative dep.mjs and sets the right box to green.

The module cannot execute until entry.mjs and dep.mjs are both present. The page has
no inline substitute, so rendered pixels prove actual execution.

| Run | Server | Result |
|---|---|---|
| cold v1 | online | three URLs fetched; classic pixel **(220,39,39)**; module/dependency pixel **(19,199,68)** |
| warm v1 | returns 503 | artifact hit; identical SHA-256; both pixels unchanged |
| refresh v2 | online with refresh | three URLs refetched; classic **(38,78,218)**; module **(229,139,28)** |
| warm v2 | returns 503 | refreshed artifact hit; refreshed hash and pixels reproduced |

All **14/14** checks passed. The server recorded exactly six requests: three for cold v1
and three for refresh v2. Neither offline run made a request.

The one-frame CLI receipts were 270 ms cold, 5 ms offline hit, 147 ms refresh and 5 ms
refreshed offline hit. External process wall times were 362.6, 97.1, 231.2 and 88.9 ms.
These short measurements validate the pinned path and cache identity; they are not a
general performance claim.

With network policy absent, the same page keeps the backward-compatible behavior: both
remote scripts are skipped with diagnostics and the two boxes remain base dark RGB
17,17,17. The inline page still renders. Only when policy is explicitly enabled do
fetch, authorization or verification failures abort. Refreshed classic and dependency
content change the dependency digest, frame/artifact key, rendered pixels and MP4
SHA-256.

## Module graph behavior

- Static import/export-from specifiers and literal dynamic import() specifiers are
  discovered recursively for pinning.
- Relative specifiers resolve against the importing module URL; absolute HTTP(S)
  specifiers remain canonical URLs.
- Bare package specifiers fail explicitly instead of being silently rewritten.
- Import attributes remain unsupported.
- The QuickJS loader cannot fetch or read arbitrary paths during evaluation; it receives
  only the pre-pinned canonical URL to source map.
- Existing local classic/module script paths remain unchanged.

The preceding remote CSS/PNG pinning probe, local CSS/Chrome oracle and Web Audio
media-source probe all pass unchanged. The local CSS oracle remains 46.620 dB PSNR.

## Boundary

The release proof covers a remote classic script and a remote ES module with one static
relative dependency. Dynamic import discovery exists but is not separately executed by
this probe. Import attributes, bare packages, workers, source maps, WebAssembly,
runtime fetch(), evaluator timeouts/interrupt budgets and remote streaming media remain
open. Network policy still requires a mandatory pin cache and no redirects are followed.

This stage adds no model call or token claim. Raw receipts, hashes, pixels and requests
are in [remote-script-cache.json](remote-script-cache.json). Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/remote_script_cache_probe.py
~~~
