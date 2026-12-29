# Scene JSON Schema

`rweave scene-schema` exports the structural Draft 2020-12 JSON Schema derived from the
same Rust types used by serde. The checked-in result is `docs/scene.schema.json`.

```sh
rweave scene-schema > scene.schema.json
```

The schema is useful for editor completion, generated clients and rejecting unknown
fields before a patch is sent. It is intentionally structural; semantic rules enforced
by `Scene::validate` (unique IDs, frame resource limits, easing control domains, text and
animation range constraints) still require RenderWeave validation. Keeping both layers is
deliberate: the schema cannot safely encode every cross-field rule, while validation is
authoritative before hashing or rendering.

Any serialized Scene field change must update the Rust type, regenerate this artifact and
pass cross-platform CI. The `schema_version` field governs breaking format evolution.
