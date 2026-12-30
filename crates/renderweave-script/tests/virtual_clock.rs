#![allow(missing_docs)]

use renderweave_script::ScriptRuntime;

#[test]
fn modern_javascript_values_cross_the_json_boundary() {
    let runtime = ScriptRuntime::new().unwrap();
    let value = runtime
        .eval_json(
            r"(() => {
                class Timeline { constructor(name) { this.name = name; } tick(n) { return `${this.name}:${n * 2}`; } }
                const timeline = new Timeline('main');
                return { result: timeline.tick(21), pattern: /video-(\d+)/.exec('video-42')[1], ok: true };
            })()",
        )
        .unwrap();
    assert_eq!(value["result"], "main:42");
    assert_eq!(value["pattern"], "42");
    assert_eq!(value["ok"], true);
}

#[test]
fn clock_is_explicit_and_shared_by_date_and_performance() {
    let runtime = ScriptRuntime::new().unwrap();
    runtime.set_clock_ms(1250).unwrap();
    let first = runtime
        .eval_json("[Date.now(), performance.now()]")
        .unwrap();
    assert_eq!(first, serde_json::json!([1250, 1250]));
    runtime
        .execute("globalThis.counter = (globalThis.counter || 0) + 1")
        .unwrap();
    assert_eq!(runtime.eval_json("counter").unwrap(), 1);
    runtime.set_clock_ms(900).unwrap();
    assert_eq!(runtime.eval_json("performance.now()").unwrap(), 900);
}
