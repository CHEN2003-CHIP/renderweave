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

## Missing browser layer

QuickJS is only a language engine. GSAP and web scripts also expect `window`, `document`,
DOM nodes, computed styles, events, timers, animation-frame scheduling and browser
measurement APIs. The next step is a DOM bridge to Blitz with a virtual timer queue.

This boundary is not connected to `WebDocument` yet. Exposing raw QuickJS as web
compatibility would be misleading. It also has no Promise host-job pump or V8-grade
optimization/spec coverage yet; those must be tested before selecting a final engine.
