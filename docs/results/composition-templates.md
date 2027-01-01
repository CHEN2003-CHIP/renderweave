# Scoped local composition templates

RenderWeave now expands local HyperFrames-style composition hosts before creating the
Blitz DOM or QuickJS runtime. A host with data-composition-src loads a local scene file,
extracts its template, rewrites IDs and selector references for that instance, and
injects the scene into the host. Each mount receives its own timeline key and local
clock derived from data-start/data-duration.

The same scene file can be mounted repeatedly. Each instance rewrites its root/title IDs
to distinct names, scopes CSS and inline classic script selector strings, wraps scene
scripts in an isolated function, and redirects window.__timelines assignments into a
per-instance map. The generated frame driver seeks the root main timeline and the active
scene timeline, while hiding inactive hosts.

Relative local resources in scene markup/CSS are resolved from the scene file directory
to the root project directory. The expanded composition and its dependencies participate
in frame and artifact cache hashes, so editing a scene or an asset under its relative
path invalidates downstream caches.

## Release fixture

One 160x90, 5 fps, 15-frame, 3-second page mounts:

| Host | Source | Local slot |
|---|---|---|
| first | compositions/card.html | 0–1 s |
| second | the same compositions/card.html | 1–2 s |
| last | compositions/final.html | 2–3 s |

card.html uses ../assets/tile.png as its background and a GSAP timeline to move/fade its
scoped #title during the first 0.4 local seconds. final.html has a different green
background and its own label timeline.

All **11/11** checks passed:

- decoded background is red RGB (220,39,39) for frames 0–9, covering both independent
  card mounts, then green RGB (30,199,79) for frames 10–14;
- title bright-pixel count is zero at local time 0 and about 221 at local 0.4 s for both
  reuses of card.html;
- the decoded image difference between first and second instance at equal local time is
  only **0.2129 mean absolute channel levels**, attributable to H.264 context;
- relative ../assets/tile.png was correctly relocated to assets/tile.png and rendered;
- changing only tile.png from red to yellow invalidated the completed artifact:
  background changed to RGB (238,189,28), cache miss was reported and the MP4 hash
  changed;
- the unchanged warm run was a verified artifact hit with byte-identical output.

The cold CLI receipt was 136 ms, warm artifact hit 15 ms and changed-asset rebuild
145 ms. External wall including process startup was 235.3, 94.2 and 235.2 ms. These
short timings validate the cache/scope path, not a general performance multiplier.

## Supported expansion contract

- Local root pages containing data-composition-src on an initially empty div host.
- Positive data-start and data-duration, with default start 0; duration is required.
- Local scene relative files with a top-level template.
- Repeated instances of one scene with scoped ID attributes, CSS #id selectors, inline
  classic script #id selector strings and per-instance timeline assignment.
- Inline scene script isolation and host visibility/local-time seeking.
- Root window.__timelines.main seeking when present.
- Relative scene markup attributes (src/href/poster) and CSS url() assets resolved
  against the scene directory.
- Expanded-source dependency hashing and cache invalidation.

## Boundary

This is not arbitrary HyperFrames runtime execution. The later
[nested/variables report](nested-composition-vars.md) adds bounded two-level nesting and
text/src/CSS variable binding; deeper nesting is unprobed. External scripts inside a
scene template are rejected because their contents cannot be scoped safely.
Class-selector scoping, CSS keyframe
names, SVG internal URL rewriting, external scene stylesheets, source maps, scene-level
remote media, arbitrary getElementById/querySelector code analysis and multiple root
timeline namespaces are not implemented. ID anchoring is the supported scoping
mechanism; authors should keep scene IDs unique within each file.

The preceding remote script, local CSS/Chrome and Web Audio media-source probes pass
unchanged. This stage adds no model call or token claim. Raw receipts, per-frame colors,
hash and cache status are in
[composition-templates.json](composition-templates.json). Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/composition_templates_probe.py
~~~
