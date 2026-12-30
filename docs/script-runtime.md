# Script runtime boundary

`renderweave-script` is the isolated JavaScript adapter for the Rust Web Runtime. The
first implementation uses RQuickJS 0.15 / QuickJS-NG as a low-footprint engine for
deterministic, DOM-independent experiments. V8 remains a candidate for complete Web
compatibility; engine choice is not final.

## Deterministic clock

`ScriptRuntime::set_clock_ms` sets one explicit virtual timestamp used by both
`performance.now()` and `Date.now()`. No host wall clock participates. Time may move
forward or backward between samples, a required property for frame seeking and edit
replay.

The boundary accepts JSON-compatible values through `eval_json`, executes statements via
`execute`, and owns an isolated QuickJS runtime/context. The implementation currently
supports synchronous ECMAScript values such as classes, template strings, regular
expressions, closures, objects and arrays.

## Virtual timers

The context installs deterministic `setTimeout`, `setInterval`, `clearTimeout`,
`clearInterval`, `requestAnimationFrame` and `cancelAnimationFrame` functions.
`ScriptRuntime::advance_to_ms(target)` runs ready callbacks ordered by due timestamp and
registration ID, advances the shared virtual clock, and lets callbacks enqueue nested
tasks. Zero-delay intervals are clamped to one millisecond and one advance is capped at
100,000 callback steps to prevent runaway scripts.

The scheduler is deterministic and synchronous. It is not yet a full HTML event loop:
microtask draining, rendering opportunities, network tasks, mutation observers and DOM
event propagation still need the DOM bridge.

## Missing browser layer

QuickJS is only a language engine. GSAP and web scripts also expect `window`, `document`,
DOM nodes, computed styles, events, timers, animation-frame scheduling and browser
measurement APIs. The next step is a DOM bridge to Blitz with a virtual timer queue.

Raw `ScriptRuntime` remains engine-only; the explicit `ScriptedWebDocument` adapter below
connects it to one `WebDocument`. Exposing raw QuickJS as web compatibility would be
misleading. It also has no Promise host-job pump or V8-grade optimization/spec coverage
yet; those must be tested before selecting a final engine.

## Initial Blitz DOM bridge

`ScriptedWebDocument` now connects the script context to a real Blitz document. The
current bootstrap exposes:

- `document.querySelector(selector)`
- `document.getElementById(id)`
- returned element's `style.setProperty(name, value)`

Handles are validated against the current Blitz document. Style writes use Blitz's
native document mutator, and the next explicit render call performs style/layout damage
resolution and Vello CPU paint. Virtual timer callbacks can call the same DOM methods.

An integration test changes a `.box` transform immediately, schedules a background
colour mutation for virtual `t=50 ms`, advances time, and verifies that the initial,
moved and recoloured Vello frames differ. No wall-clock delay is used.

This is only the first DOM surface. It does not yet expose `textContent`, `classList`,
attribute APIs, layout measurements, events, CSSOM, Canvas methods or the full
`HTMLElement`/`Node` inheritance model. GSAP and arbitrary web scripts are therefore not
yet compatible.

## Real GSAP probe

`rw-web-gsap-probe` loads an unmodified `gsap.min.js` distribution into QuickJS and runs:

```js
globalThis.timeline = gsap.timeline({ paused: true });
timeline.to('.box', { x: 90, duration: 1, ease: 'none' }, 0);
timeline.seek(0);
```

The probe then renders after `seek(0)`, `seek(0.5)` and `seek(1)` and requires three
distinct Vello frames. GSAP 3.15.0 was downloaded from jsDelivr and was not modified;
SHA-256 of the probed `gsap.min.js` was
`92bb9a96476f983d212a2bc4f54c889039c1696dd4461d40a736860938570fbb`.

This required concrete browser shims rather than mock pixels: `document.createElement`
feature probes, `querySelectorAll`, `getComputedStyle`, `parentNode`/`offsetParent`,
element geometry probes, and a style Proxy that translates cascading property names to
Blitz inline CSS. A paused GSAP timeline advancing by `seek()` now changes real rendered
pixels.

The compatibility surface is still intentionally small. Auto-playing ticker behaviour,
other plugins, SVG transforms, event callbacks, text/DOM mutation families and arbitrary
GSAP effects have not been admitted. Passing this probe is evidence of a real vertical
slice, not general web-script compatibility.
