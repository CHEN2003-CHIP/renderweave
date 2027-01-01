#![allow(missing_docs)]

use renderweave_script::{ModuleImportMap, ScriptError, ScriptRuntime};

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

#[test]
fn promises_and_microtasks_drain_before_the_next_timer() {
    let runtime = ScriptRuntime::new().unwrap();
    runtime
        .execute(
            r"
            globalThis.order = [];
            Promise.resolve().then(() => {
                order.push('promise-1');
                return Promise.resolve();
            }).then(() => order.push('promise-2'));
            queueMicrotask(() => order.push('microtask'));
            order.push('sync');
            setTimeout(() => {
                order.push('timer');
                Promise.resolve().then(() => order.push('timer-microtask'));
            }, 5);
            ",
        )
        .unwrap();
    assert_eq!(
        runtime.eval_json("order").unwrap(),
        serde_json::json!(["sync", "promise-1", "microtask", "promise-2"])
    );
    assert_eq!(runtime.advance_to_ms(5).unwrap(), 1);
    assert_eq!(
        runtime.eval_json("order.slice(4)").unwrap(),
        serde_json::json!(["timer", "timer-microtask"])
    );
}

#[test]
fn rejected_promise_jobs_surface_with_message_and_stack() {
    let runtime = ScriptRuntime::new().unwrap();
    let error = runtime
        .execute("queueMicrotask(() => { throw new Error('job boom') })")
        .unwrap_err();
    let message = error.to_string();
    assert!(message.contains("job boom"), "{message}");
    assert!(message.contains("message:"), "{message}");
}

#[test]
fn unhandled_rejections_are_reported_but_handled_ones_are_not() {
    let runtime = ScriptRuntime::new().unwrap();
    let error = runtime
        .execute("Promise.resolve().then(() => { throw new Error('unhandled boom') })")
        .unwrap_err();
    assert!(matches!(error, ScriptError::UnhandledRejection(_)));
    assert!(error.to_string().contains("unhandled boom"), "{error}");

    runtime
        .execute(
            r"
            globalThis.recovered = false;
            Promise.reject(new Error('recoverable')).catch(() => { recovered = true; });
            ",
        )
        .unwrap();
    assert_eq!(runtime.eval_json("recovered").unwrap(), true);
}

#[test]
fn relative_es_modules_load_once_in_dependency_order() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/modules");
    let source = std::fs::read_to_string(directory.join("main.mjs")).unwrap();
    let runtime = ScriptRuntime::new().unwrap();
    runtime
        .evaluate_module("main.mjs", &source, &directory)
        .unwrap();
    assert_eq!(runtime.eval_json("__moduleResult").unwrap(), 82);
    assert_eq!(
        runtime.eval_json("__moduleOrder").unwrap(),
        serde_json::json!(["math", "dep", "main"])
    );

    let unsupported = ScriptRuntime::new().unwrap();
    let error = unsupported
        .evaluate_module("bad.mjs", "import value from 'some-package';", &directory)
        .unwrap_err();
    assert!(error.to_string().contains("some-package"), "{error}");
}

#[test]
fn dynamic_import_uses_global_and_scoped_mappings_and_drains_its_promise() {
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/module-packages");
    let canonical = |path: &std::path::Path| {
        std::fs::canonicalize(path)
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    let mut imports = std::collections::HashMap::new();
    imports.insert(
        "@app/value".to_owned(),
        canonical(&directory.join("global-value.mjs")),
    );
    let mut scoped = std::collections::HashMap::new();
    scoped.insert(
        "@app/value".to_owned(),
        canonical(&directory.join("scoped/value.mjs")),
    );
    let import_map = ModuleImportMap {
        imports,
        scopes: vec![(canonical(&directory.join("scoped")), scoped)],
        integrity: std::collections::HashMap::new(),
    };

    let scoped_runtime = ScriptRuntime::new().unwrap();
    scoped_runtime
        .evaluate_module_with_import_map(
            "dynamic-scoped.mjs",
            "const module = await import('@app/value'); globalThis.__dynamicValue = module.value;",
            &directory.join("scoped"),
            &import_map,
        )
        .unwrap();
    assert_eq!(
        scoped_runtime.eval_json("__dynamicValue").unwrap(),
        "scoped"
    );

    let global_runtime = ScriptRuntime::new().unwrap();
    global_runtime
        .evaluate_module_with_import_map(
            "dynamic-global.mjs",
            "const module = await import('@app/value'); globalThis.__dynamicValue = module.value;",
            &directory,
            &import_map,
        )
        .unwrap();
    assert_eq!(
        global_runtime.eval_json("__dynamicValue").unwrap(),
        "global"
    );
}

#[test]
fn scoped_import_maps_fall_back_to_global_when_the_scope_has_no_match() {
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/module-packages");
    let canonical = |path: &std::path::Path| {
        std::fs::canonicalize(path)
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    let mut imports = std::collections::HashMap::new();
    imports.insert(
        "@app/value".to_owned(),
        canonical(&directory.join("global-value.mjs")),
    );
    imports.insert(
        "@app/fallback".to_owned(),
        canonical(&directory.join("global-value.mjs")),
    );
    let mut scoped = std::collections::HashMap::new();
    scoped.insert(
        "@app/value".to_owned(),
        canonical(&directory.join("scoped/value.mjs")),
    );
    let import_map = ModuleImportMap {
        imports,
        scopes: vec![(canonical(&directory.join("scoped")), scoped)],
        integrity: std::collections::HashMap::new(),
    };

    let runtime = ScriptRuntime::new().unwrap();
    runtime
        .evaluate_module_with_import_map(
            "fallback-entry.mjs",
            "import { value as local } from '@app/value'; import { value as fallback } from '@app/fallback'; globalThis.__mappedFallback = `${local}:${fallback}`;",
            &directory.join("scoped"),
            &import_map,
        )
        .unwrap();
    assert_eq!(
        runtime.eval_json("__mappedFallback").unwrap(),
        "scoped:global"
    );
}

#[test]
fn entry_module_integrity_is_checked_before_declaration() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/web/module-packages/scoped");
    let path = directory.join("value.mjs");
    let source = std::fs::read_to_string(&path).unwrap();
    let key = std::fs::canonicalize(&path)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut integrity = std::collections::HashMap::new();
    integrity.insert(
        key,
        "sha384-sxle/ccafbyOniVxdhyh4P4Yk/cdWDQaMcaEZxeDbFZpu4ErPWgrc+xpPzm9xZrQ".to_owned(),
    );
    let import_map = ModuleImportMap {
        integrity,
        ..ModuleImportMap::default()
    };

    let runtime = ScriptRuntime::new().unwrap();
    runtime
        .evaluate_module_with_import_map("value.mjs", &source, &directory, &import_map)
        .unwrap();

    let tampered = source.replace("scoped", "changed");
    let error = ScriptRuntime::new()
        .unwrap()
        .evaluate_module_with_import_map("value.mjs", &tampered, &directory, &import_map)
        .unwrap_err();
    assert!(matches!(error, ScriptError::Module { .. }));
    assert!(
        error.to_string().contains("integrity check failed"),
        "{error}"
    );
}
