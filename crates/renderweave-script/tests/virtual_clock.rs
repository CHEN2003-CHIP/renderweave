#![allow(missing_docs)]

use renderweave_script::{ScriptError, ScriptRuntime};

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

#[test]
fn timers_and_animation_frames_obey_virtual_order() {
    let runtime = ScriptRuntime::new().unwrap();
    runtime
        .execute(
            r"
            globalThis.log = [];
            setTimeout(value => log.push(['late', value, performance.now()]), 20, 'b');
            setTimeout(() => log.push(['early', performance.now()]), 10);
            requestAnimationFrame(time => log.push(['frame', time]));
            setTimeout(() => setTimeout(() => log.push(['nested', performance.now()]), 2), 21);
            ",
        )
        .unwrap();
    assert_eq!(runtime.advance_to_ms(30).unwrap(), 5);
    let log = runtime.eval_json("log.map(entry => entry[0])").unwrap();
    assert_eq!(log, serde_json::json!(["early", "frame", "late", "nested"]));
    assert_eq!(runtime.eval_json("performance.now()").unwrap(), 30);
    assert_eq!(runtime.eval_json("Date.now()").unwrap(), 30);
}

#[test]
fn cancelled_and_overrun_timers_are_controlled() {
    let runtime = ScriptRuntime::new().unwrap();
    runtime
        .execute(
            r"
            globalThis.cancelled = [];
            const timeout = setTimeout(() => cancelled.push('bad'), 1);
            clearTimeout(timeout);
            const interval = setInterval(() => cancelled.push('bad'), 5);
            clearInterval(interval);
            ",
        )
        .unwrap();
    assert_eq!(runtime.advance_to_ms(20).unwrap(), 0);
    assert_eq!(runtime.eval_json("cancelled.length").unwrap(), 0);

    let runaway = ScriptRuntime::new().unwrap();
    runaway.execute("setInterval(() => {}, 0)").unwrap();
    assert!(matches!(
        runaway.advance_to_ms(200_000),
        Err(ScriptError::VirtualTimeOverrun(_))
    ));
}
