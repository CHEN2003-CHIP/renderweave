# Scoped classes, keyframes and external scene scripts

Composition instance scoping now includes class selectors and CSS keyframe names in
addition to IDs. Markup class lists, CSS class selectors and literal class selectors in
inline/external scene script strings are mapped to instance-specific names. @keyframes
declarations and animation/animation-name values receive matching per-instance names.

Local classic scripts referenced by a scene template are read relative to that scene
file, inlined into the same isolated function as inline scripts, receive ID/class
selector rewriting and per-instance variables, and remain independently seekable
through their scoped timeline key. Remote scene scripts and scene module scripts remain
unsupported.

## Release fixture

The 160x90, 5 fps, 20-frame, 4-second page contains four mounts:

| Host | Slot | Mechanism |
|---|---|---|
| kf-a | 0–1 s | .mover + @keyframes slide moves green box from x20 toward x40 |
| kf-b | 1–2 s | same .mover and slide names move magenta box from x120 toward x100 |
| action-a | 2–3 s | relative external action.js drives .box from x30 to x70 with red variable |
| action-b | 3–4 s | the same external action.js independently drives another .box with blue variable |

The same class and keyframe names deliberately conflict. Without scope rewriting, CSS
and GSAP selectors would target the first instance or overwrite keyframe definitions.

All **11/11** checks passed. Decoded object bounds were:

- green kf-a: min x = 20,24,28,32,36 across local 0,0.2,0.4,0.6,0.8 s;
- magenta kf-b: min x = 120,116,112,108,104 across its local frames;
- red action-a: min x = 30,50,70,70,70;
- blue action-b: min x = 30,50,70,70,70.

Inactive color regions were absent, including no magenta in the first slot, no green
after kf-a ended, and no red/blue outside their action slots. In this fixture Blitz
starts each hidden CSS animation when its host becomes visible, so kf-b follows its
own local trajectory rather than inheriting elapsed document time.

The one-worker CLI receipt was 144 ms and external wall including process startup was
236.5 ms. Output SHA-256 is
9401f2db1e7070acb315bb92b8132f6488b5c09123c575857755c19e45fbc4f2.
These timings validate scope/execution behavior, not a general performance gain.

## Supported scope

- Class token mapping for markup class attributes, CSS .class selectors and literal
  .class selector strings in inline or external scene scripts.
- Per-instance @keyframes, animation shorthand and animation-name rewriting.
- Local external classic scene scripts resolved relative to the current scene file.
- External script variables via isolated getVariables(), ID/class selector rewriting
  and per-instance timeline assignment.
- Existing ID, CSS variable, nested composition and cache dependency behavior.

## Boundary

External scene modules, remote scene scripts, async/defer ordering, import maps/source
maps, dynamic className/classList-based selector construction, JS-created animation
names and arbitrary getElementById/querySelector string analysis are not implemented.
CSS animation reset policy across hide/show is renderer-dependent and is not normalized
to host-local time; this fixture observes Blitz restarting when display changes to block.
SVG fragment URL rewriting and multi-root timeline namespaces also remain open.

The preceding root composition reuse, nested variables and remote top-level scripts
probes all pass unchanged. No language-model call or token claim is added. Raw bounds,
receipt and checks are in [scene-scope-external.json](scene-scope-external.json).
Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/scene_scope_external_probe.py
~~~
