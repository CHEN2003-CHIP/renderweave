# Nested compositions and per-mount variables

Local composition expansion now recurses through nested data-composition-src hosts
with a depth bound of eight and canonical-path cycle rejection. A nested mount's
absolute time is parent absolute start plus child local data-start; its duration is
clipped at the parent end. Each nested instance receives the same ID/CSS/script/timeline
scope isolation as a root scene.

Composition variables merge in this order: root declarations/defaults, per-host
data-variable-values override, scene declarations only filling missing keys, and nested
host overrides. Values bind through data-var-text, data-var-src, CSS var(--id), and a
scoped window.__hyperframes.getVariables() during isolated inline scene initialization.
The global getVariables view is restored after each scene script.

## Release fixture

The 160x90, 5 fps, 15-frame fixture mounts outer.html twice:

| Host | Absolute slot | Variables |
|---|---|---|
| outer-a | 0–2 s | orange brand, magenta badge, ALPHA, inherited NESTED A/brown nested surface |
| outer-b | 2–3 s | blue brand, cyan badge, BETA, inherited NESTED B/dark-blue nested surface |

Each outer scene mounts inner.html at local 0.5 s for requested duration 1 s. The first
inner slot is fully visible from 0.5–1.5 s. The second inherited slot is clipped by its
parent to absolute 2.5–3.0 s.

## Measured result

- Brand pixel is orange **(254,137,0)** for frames 0–9 and blue **(0,159,254)** for
  frames 10–14, confirming per-instance CSS var() binding.
- data-var-src badge pixel is magenta **(240,38,238)** for outer-a and cyan
  **(38,218,240)** for outer-b, confirming variable image paths resolve from the root.
- ALPHA, BETA, NESTED A and NESTED B are present after expansion; scene scripts read
  their own getVariables values without throwing.
- Nested region uses the parent background before local 0.5 s, brown **(63,31,0)** for
  frames 3–7, then returns to orange at 1.6/1.8 s.
- Outer-b is blue at frames 10–12 before its nested 0.5 s start, then nested dark blue
  **(0,63,94)** appears only in frames 13–14, clipped exactly at the parent 3 s end.
- Nested caption luminance in the clipped B slot advances from **746,451** to
  **811,194** between local 0.1 and 0.3 s, confirming the nested GSAP timeline is
  independently seeked.
- Two fresh renders produce the same SHA-256
  568fcc19e481f429667be0a2c0392b806c64333e8e0948cbec158f0d1678dd82.

All **10/10** checks passed. The one-worker CLI receipt was 215 ms and external wall
including process startup was 303.5 ms. This is a scope/timing fixture, not a general
performance claim.

## Boundary

Recursion is bounded at eight levels and cycles are rejected, but this probe verifies
two levels only. Supported variables are scalar text/number/bool values for text/src/CSS
substitution; arrays, objects, dynamic DOM updates and cross-scene mutation are not
implemented. The later [class/keyframe/external script report](scene-scope-external.md)
adds scoped local classic scripts and class/keyframe names. External scene modules,
SVG internal fragment URL rewriting, arbitrary getElementById/querySelector analysis
and multi-root timeline namespaces remain open.

The preceding root-to-scene composition, remote script and Web Audio media-source
probes pass unchanged. No language-model call or token claim is added. Raw pixels,
brightness, variables, timing and checks are in
[nested-composition-vars.json](nested-composition-vars.json). Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/nested_composition_vars_probe.py
~~~
