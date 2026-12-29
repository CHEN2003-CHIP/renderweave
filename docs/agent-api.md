# Transactional semantic patches

Agents should not rewrite an entire scene to change one property. `renderweave-agent`
accepts a small JSON patch containing a stable node ID and only changed properties:

```json
{"id":"accent","fill":[0,200,255,255]}
```

```sh
rweave patch --scene scene.json --patch patch.json --output next.scene.json
```

The operation clones and validates the input revision, applies the patch, validates the
result and computes semantic frame impact. The original scene is unchanged on every
error. The written scene is the complete next immutable revision; stdout is one compact
receipt containing before/after revisions, changed fields, dirty frames/ranges and
all-frame invalidation status.

On the checked-in 1,007-byte fixture, the patch request is 39 bytes and compact receipt
is 290 bytes. Rewriting old and new pretty scene JSON requires 2,337 bytes. This measured
payload round trip is 329 bytes, 85.9% less data, for this specific one-node colour edit.
It is a payload-size result, not yet a model token measurement or a general claim across
all edits. Exact tokenizer-based evaluation requires running both protocols through the
same models with repeated trials and counting input, output and hidden reasoning tokens.

Current patch fields are `fill` and base `opacity`. Geometry, timeline/keyframe edits,
transactions spanning multiple nodes, disk rollback and MCP transport are later layers.
