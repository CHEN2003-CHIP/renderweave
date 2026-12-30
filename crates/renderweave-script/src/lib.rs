//! Deterministic script boundary backed initially by QuickJS-NG.

use rquickjs::{Context, Runtime};
use serde_json::Value;
use thiserror::Error;

/// Script engine, conversion or virtual-clock failure.
#[derive(Debug, Error)]
#[error(transparent)]
pub struct ScriptError(#[from] rquickjs::Error);

/// Isolated JavaScript context with an explicit virtual clock.
///
/// `QuickJS` is the first low-memory adapter for deterministic DOM-independent script
/// experiments. A standards-complete browser runtime may later replace it with V8 behind
/// the same virtual-time contract.
pub struct ScriptRuntime {
    runtime: Runtime,
    context: Context,
}

impl ScriptRuntime {
    /// Creates a new isolated JavaScript context and installs deterministic clock globals.
    pub fn new() -> Result<Self, ScriptError> {
        let runtime = Runtime::new()?;
        let context = Context::full(&runtime)?;
        let instance = Self { runtime, context };
        instance.set_clock_ms(0)?;
        Ok(instance)
    }

    /// Sets the timestamp exposed to `performance.now()` and `Date.now()`.
    pub fn set_clock_ms(&self, time_ms: u64) -> Result<(), ScriptError> {
        let time_ms = i64::try_from(time_ms).map_err(|_| rquickjs::Error::Unknown)?;
        self.context.with(|context| {
            context.globals().set("__rw_now_ms", time_ms)?;
            context.eval::<(), _>(
                r"
                globalThis.performance = { now: () => __rw_now_ms };
                Date.now = () => __rw_now_ms;
                ",
            )?;
            Ok::<(), rquickjs::Error>(())
        })?;
        Ok(())
    }

    /// Evaluates an expression and returns its JSON-compatible value.
    pub fn eval_json(&self, expression: &str) -> Result<Value, ScriptError> {
        let wrapped = format!("JSON.stringify(({expression}))");
        let json = self
            .context
            .with(|context| context.eval::<String, _>(wrapped))?;
        let value = serde_json::from_str(&json).map_err(|_| rquickjs::Error::Unknown)?;
        Ok(value)
    }

    /// Executes a script for its side effects.
    pub fn execute(&self, source: &str) -> Result<(), ScriptError> {
        self.context.with(|context| context.eval::<(), _>(source))?;
        Ok(())
    }

    /// Number of live `QuickJS` heaps owned by this runtime, for process diagnostics.
    pub const fn engine_count(&self) -> usize {
        let _ = &self.runtime;
        1
    }
}
