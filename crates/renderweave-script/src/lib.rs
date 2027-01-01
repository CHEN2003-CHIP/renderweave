//! Deterministic script boundary backed initially by QuickJS-NG.

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine as _;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::{Context, Ctx, Module, Runtime};
use serde_json::Value;
use sha2::{Digest, Sha256, Sha384, Sha512};
use thiserror::Error;
use url::Url;

/// Script engine, conversion or virtual-clock failure.
#[derive(Debug, Error)]
pub enum ScriptError {
    /// `QuickJS` compilation or execution failed.
    #[error(transparent)]
    Engine(#[from] rquickjs::Error),
    /// JavaScript threw an exception with a printable message and stack.
    #[error("JavaScript exception: {0}")]
    JavaScript(String),
    /// One virtual-time advance exceeded its deterministic callback budget.
    #[error("virtual time exceeded {0} callback steps")]
    VirtualTimeOverrun(u32),
    /// A rejected Promise remained unhandled when the current script/task completed.
    #[error("unhandled Promise rejection: {0}")]
    UnhandledRejection(String),
    /// An ES module graph could not be resolved, loaded, compiled or evaluated.
    #[error("module evaluation failed for {module}: {message}")]
    Module {
        /// Entry module virtual filename.
        module: String,
        /// Engine exception or loader diagnostic.
        message: String,
    },
}

/// Local browser-style ES-module import mappings.
#[derive(Clone, Debug, Default)]
pub struct ModuleImportMap {
    /// Global exact or trailing-slash prefix mappings to normalized local paths.
    pub imports: HashMap<String, String>,
    /// Scope-local path prefixes and their mappings. More specific scopes win.
    pub scopes: Vec<(String, HashMap<String, String>)>,
    /// Subresource-integrity metadata keyed by normalized local module path.
    pub integrity: HashMap<String, String>,
}

impl ModuleImportMap {
    fn resolve_in(mappings: &HashMap<String, String>, name: &str) -> Option<PathBuf> {
        if let Some(target) = mappings.get(name) {
            return Some(PathBuf::from(target));
        }
        let (specifier, target) = mappings
            .iter()
            .filter(|(specifier, _)| {
                specifier.ends_with('/') && name.starts_with(specifier.as_str())
            })
            .max_by_key(|(specifier, _)| specifier.len())?;
        Some(normalize_path(
            &Path::new(target).join(&name[specifier.len()..]),
        ))
    }

    /// Resolves one non-relative specifier against the scopes of `importer`.
    ///
    /// Matching scopes are considered from most to least specific. A scope without a
    /// matching exact or prefix entry falls through to the next scope and finally to the
    /// global imports table. `None` means the specifier is unmapped.
    pub fn resolve_mapped(&self, importer: &Path, name: &str) -> Option<PathBuf> {
        let canonical_importer = fs::canonicalize(importer).ok().or_else(|| {
            let parent = importer.parent()?;
            Some(fs::canonicalize(parent).ok()?.join(importer.file_name()?))
        });
        let mut scopes = self
            .scopes
            .iter()
            .filter(|(scope, _)| {
                canonical_importer
                    .as_deref()
                    .is_some_and(|base| base.starts_with(scope))
            })
            .collect::<Vec<_>>();
        scopes.sort_by_key(|(scope, _)| std::cmp::Reverse(scope.len()));
        for (_, mappings) in scopes {
            if let Some(target) = Self::resolve_in(mappings, name) {
                return Some(target);
            }
        }
        Self::resolve_in(&self.imports, name)
    }
}

/// Isolated JavaScript context with an explicit virtual clock.
///
/// `QuickJS` is the first low-memory adapter for deterministic DOM-independent script
/// experiments. A standards-complete browser runtime may later replace it with V8 behind
/// the same virtual-time contract.
pub struct ScriptRuntime {
    runtime: Runtime,
    context: Context,
    unhandled_rejections: Arc<Mutex<HashMap<String, String>>>,
}

impl ScriptRuntime {
    /// Creates a new isolated JavaScript context and installs deterministic clock globals.
    pub fn new() -> Result<Self, ScriptError> {
        let runtime = Runtime::new()?;
        let unhandled_rejections = Arc::new(Mutex::new(HashMap::new()));
        let rejection_state = Arc::clone(&unhandled_rejections);
        runtime.set_host_promise_rejection_tracker(Some(Box::new(
            move |_context, promise, reason, is_handled| {
                let key = format!("{promise:?}");
                let mut pending = rejection_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if is_handled {
                    pending.remove(&key);
                } else {
                    let description = reason
                        .as_exception()
                        .map_or_else(|| format!("{reason:?}"), |error| format!("{error:?}"));
                    pending.insert(key, description);
                }
            },
        )));
        let context = Context::full(&runtime)?;
        let instance = Self {
            runtime,
            context,
            unhandled_rejections,
        };
        instance.set_clock_ms(0)?;
        instance.install_scheduler()?;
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
        let result = self
            .context
            .with(|context| match context.eval::<(), _>(source) {
                Ok(()) => Ok(()),
                Err(rquickjs::Error::Exception) => {
                    Err(ScriptError::JavaScript(format!("{:?}", context.catch())))
                }
                Err(error) => Err(ScriptError::Engine(error)),
            });
        result?;
        self.drain_jobs()
    }

    /// Runs all Promise and `queueMicrotask` jobs queued by the current script or task.
    pub fn drain_jobs(&self) -> Result<(), ScriptError> {
        let drained = self.context.with(|context| {
            if let Err(job_error) = context.drain_jobs() {
                let value = job_error.into_value(&context)?;
                let description = if let Some(exception) = value.as_exception() {
                    format!("{exception:?}")
                } else {
                    format!("{value:?}")
                };
                return Err(ScriptError::JavaScript(description));
            }
            Ok(())
        });
        drained?;
        let mut pending = self
            .unhandled_rejections
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((_, description)) = pending.drain().next() {
            return Err(ScriptError::UnhandledRejection(description));
        }
        Ok(())
    }

    /// Compiles and evaluates one ES module and its relative local import graph.
    ///
    /// `base_dir` is used to turn the entry name into an absolute virtual filename; imports
    /// inside modules resolve relative to their importing file. Bare package specifiers,
    /// remote URLs, JSON import attributes and native modules are rejected explicitly.
    pub fn evaluate_module(
        &self,
        name: &str,
        source: &str,
        base_dir: &Path,
    ) -> Result<(), ScriptError> {
        self.evaluate_module_with_import_map(name, source, base_dir, &ModuleImportMap::default())
    }

    /// Evaluates an ES module graph with browser-style bare and prefix import mappings.
    ///
    /// Map keys are module specifiers and values are normalized local module paths.
    /// Relative imports remain relative to their importing file. Import map targets cannot
    /// use JSON attributes or native/remote modules.
    pub fn evaluate_module_with_import_map(
        &self,
        name: &str,
        source: &str,
        base_dir: &Path,
        import_map: &ModuleImportMap,
    ) -> Result<(), ScriptError> {
        self.runtime.set_loader(
            ModuleResolver {
                import_map: import_map.clone(),
            },
            LocalModuleLoader {
                integrity: import_map.integrity.clone(),
            },
        );
        let entry = if Path::new(name).is_absolute() {
            normalize_path(Path::new(name))
        } else {
            normalize_path(&base_dir.join(name))
        };
        let entry = entry.to_string_lossy().into_owned();
        if let Some(expected) = import_map.integrity.get(&module_integrity_key(&entry))
            && !module_integrity_matches(source.as_bytes(), expected)
        {
            return Err(ScriptError::Module {
                module: entry,
                message: "module integrity check failed".to_owned(),
            });
        }
        let result = self.context.with(|context| {
            let module = match Module::declare(context.clone(), entry.as_str(), source) {
                Ok(module) => module,
                Err(rquickjs::Error::Exception) => {
                    return Err(ScriptError::Module {
                        module: entry.clone(),
                        message: format!("{:?}", context.catch()),
                    });
                }
                Err(error) => return Err(ScriptError::Engine(error)),
            };
            let (_evaluated, promise) = match module.eval() {
                Ok(evaluated) => evaluated,
                Err(rquickjs::Error::Exception) => {
                    return Err(ScriptError::Module {
                        module: entry.clone(),
                        message: format!("{:?}", context.catch()),
                    });
                }
                Err(error) => return Err(ScriptError::Engine(error)),
            };
            match promise.finish::<()>() {
                Ok(()) => Ok(()),
                Err(rquickjs::Error::Exception) => Err(ScriptError::Module {
                    module: entry.clone(),
                    message: format!("{:?}", context.catch()),
                }),
                Err(error) => Err(ScriptError::Engine(error)),
            }
        });
        result?;
        self.drain_jobs()
    }

    /// Evaluates a pinned remote ES module graph. Resolver canonicalizes HTTP(S) and
    /// relative specifiers; the loader can only return sources in the supplied map.
    pub fn evaluate_remote_module(
        &self,
        entry_url: &str,
        sources: &HashMap<String, String>,
    ) -> Result<(), ScriptError> {
        let entry = Url::parse(entry_url)
            .map_err(|error| ScriptError::Module {
                module: entry_url.to_owned(),
                message: error.to_string(),
            })?
            .to_string();
        let Some(source) = sources.get(&entry) else {
            return Err(ScriptError::Module {
                module: entry,
                message: "entry module was not pinned".to_owned(),
            });
        };
        self.runtime.set_loader(
            RemoteModuleResolver,
            RemoteModuleLoader {
                sources: sources.clone(),
            },
        );
        let result = self.context.with(|context| {
            let module = match Module::declare(context.clone(), entry.as_str(), source.as_str()) {
                Ok(module) => module,
                Err(rquickjs::Error::Exception) => {
                    return Err(ScriptError::Module {
                        module: entry.clone(),
                        message: format!("{:?}", context.catch()),
                    });
                }
                Err(error) => return Err(ScriptError::Engine(error)),
            };
            let (_evaluated, promise) = match module.eval() {
                Ok(evaluated) => evaluated,
                Err(rquickjs::Error::Exception) => {
                    return Err(ScriptError::Module {
                        module: entry.clone(),
                        message: format!("{:?}", context.catch()),
                    });
                }
                Err(error) => return Err(ScriptError::Engine(error)),
            };
            match promise.finish::<()>() {
                Ok(()) => Ok(()),
                Err(rquickjs::Error::Exception) => Err(ScriptError::Module {
                    module: entry.clone(),
                    message: format!("{:?}", context.catch()),
                }),
                Err(error) => Err(ScriptError::Engine(error)),
            }
        });
        result?;
        self.drain_jobs()
    }

    /// Runs a closure with the underlying `QuickJS` context for host API registration.
    pub fn with_context<R>(
        &self,
        callback: impl for<'js> FnOnce(Ctx<'js>) -> Result<R, rquickjs::Error>,
    ) -> Result<R, ScriptError> {
        self.context.with(callback).map_err(ScriptError::from)
    }

    /// Runs queued timers and animation-frame callbacks through `target_ms`.
    ///
    /// Tasks execute by due time and registration ID. Callbacks scheduled by other
    /// callbacks join the same queue. At most 100,000 callbacks may run in one call.
    pub fn advance_to_ms(&self, target_ms: u64) -> Result<u32, ScriptError> {
        let target_ms = i64::try_from(target_ms).map_err(|_| rquickjs::Error::Unknown)?;
        self.context.with(|context| {
            context.globals().set("__rw_target_ms", target_ms)?;
            Ok::<(), rquickjs::Error>(())
        })?;
        let mut steps = 0_u32;
        loop {
            let ran = self.eval_json("__rw_runOne(__rw_target_ms)")?;
            if ran.is_null() {
                break;
            }
            // A timer callback returns to an empty JavaScript stack. Promise jobs it
            // queued run before the event loop selects the next timer.
            self.drain_jobs()?;
            steps = steps.saturating_add(1);
            if steps > 100_000 {
                return Err(ScriptError::VirtualTimeOverrun(steps));
            }
        }
        self.set_clock_ms(target_ms.cast_unsigned())?;
        Ok(steps)
    }

    fn install_scheduler(&self) -> Result<(), ScriptError> {
        self.execute(
            r"
            globalThis.__rw_timers = new Map();
            globalThis.__rw_next_timer = 1;
            globalThis.__rw_schedule = (callback, delay, args, repeat, frame) => {
                if (typeof callback !== 'function') throw new TypeError('callback must be a function');
                let wait = Number(delay);
                if (!Number.isFinite(wait) || wait < 0) wait = 0;
                const id = __rw_next_timer++;
                __rw_timers.set(id, {
                    due: __rw_now_ms + wait,
                    callback, args, repeat, frame,
                    wait: Math.max(wait, 1),
                });
                return id;
            };
            globalThis.setTimeout = (callback, delay, ...args) =>
                __rw_schedule(callback, delay, args, false, false);
            globalThis.setInterval = (callback, delay, ...args) =>
                __rw_schedule(callback, delay, args, true, false);
            globalThis.clearTimeout = globalThis.clearInterval = id => { __rw_timers.delete(id); };
            globalThis.requestAnimationFrame = callback => {
                const id = __rw_schedule(callback, 1000 / 60, [], false, true);
                return id;
            };
            globalThis.cancelAnimationFrame = id => { __rw_timers.delete(id); };
            globalThis.queueMicrotask = globalThis.queueMicrotask || (callback => {
                if (typeof callback !== 'function') throw new TypeError('callback must be a function');
                Promise.resolve().then(callback);
            });
            globalThis.__rw_runOne = target => {
                let chosen = null;
                for (const [id, timer] of __rw_timers) {
                    if (timer.due > target) continue;
                    if (chosen === null || timer.due < chosen.timer.due ||
                        (timer.due === chosen.timer.due && id < chosen.id)) {
                        chosen = { id, timer };
                    }
                }
                if (chosen === null) return null;
                __rw_timers.delete(chosen.id);
                const timer = chosen.timer;
                __rw_now_ms = timer.due;
                if (timer.repeat) {
                    __rw_timers.set(chosen.id, { ...timer, due: timer.due + timer.wait });
                }
                if (timer.frame) timer.callback(timer.due);
                else timer.callback(...timer.args);
                return timer.due;
            };
            ",
        )?;
        Ok(())
    }

    /// Number of live `QuickJS` heaps owned by this runtime, for process diagnostics.
    pub const fn engine_count(&self) -> usize {
        let _ = &self.runtime;
        1
    }
}

#[derive(Default)]
struct ModuleResolver {
    import_map: ModuleImportMap,
}

impl Resolver for ModuleResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        if attributes
            .as_ref()
            .and_then(|value| value.get_type().ok().flatten())
            .is_some()
        {
            return Err(rquickjs::Error::new_loading(name));
        }
        let path = Path::new(name);
        let resolved = if path.is_absolute() {
            normalize_path(path)
        } else if name.starts_with("./") || name.starts_with("../") {
            let parent = Path::new(base).parent().unwrap_or_else(|| Path::new("."));
            normalize_path(&parent.join(path))
        } else {
            if let Some(target) = self.import_map.resolve_mapped(Path::new(base), name) {
                return Ok(target.to_string_lossy().into_owned());
            }
            return Err(rquickjs::Error::new_loading(name));
        };
        Ok(resolved.to_string_lossy().into_owned())
    }
}

struct LocalModuleLoader {
    integrity: HashMap<String, String>,
}

impl Loader for LocalModuleLoader {
    fn load<'js>(
        &mut self,
        context: &Ctx<'js>,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, rquickjs::module::Declared>> {
        if attributes.is_some() {
            return Err(rquickjs::Error::new_loading(name));
        }
        let source = fs::read(name).map_err(|_| rquickjs::Error::new_loading(name))?;
        let key = module_integrity_key(name);
        if let Some(expected) = self.integrity.get(&key)
            && !module_integrity_matches(&source, expected)
        {
            return Err(rquickjs::Error::new_loading_message(
                name,
                "module integrity check failed",
            ));
        }
        Module::declare(context.clone(), name, source)
    }
}

fn module_integrity_key(name: &str) -> String {
    fs::canonicalize(name)
        .unwrap_or_else(|_| PathBuf::from(name))
        .to_string_lossy()
        .into_owned()
}

fn module_integrity_matches(source: &[u8], metadata: &str) -> bool {
    let mut strongest = 0_u8;
    let mut matched = false;
    for token in metadata.split_whitespace() {
        let Some((algorithm, encoded)) = token.split_once('-') else {
            continue;
        };
        let (rank, digest): (u8, Vec<u8>) = match algorithm {
            "sha256" => (1, Sha256::digest(source).to_vec()),
            "sha384" => (2, Sha384::digest(source).to_vec()),
            "sha512" => (3, Sha512::digest(source).to_vec()),
            _ => continue,
        };
        let Ok(expected) = base64::engine::general_purpose::STANDARD.decode(encoded) else {
            continue;
        };
        if rank > strongest {
            strongest = rank;
            matched = digest == expected;
        } else if rank == strongest && digest == expected {
            matched = true;
        }
    }
    strongest > 0 && matched
}

struct RemoteModuleResolver;

impl Resolver for RemoteModuleResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        if attributes.is_some() {
            return Err(rquickjs::Error::new_loading(name));
        }
        let base = Url::parse(base).map_err(|_| rquickjs::Error::new_loading(name))?;
        let resolved = if name.starts_with("http://") || name.starts_with("https://") {
            Url::parse(name)
        } else {
            base.join(name)
        }
        .map_err(|_| rquickjs::Error::new_loading(name))?;
        if !matches!(resolved.scheme(), "http" | "https") {
            return Err(rquickjs::Error::new_loading(name));
        }
        Ok(resolved.to_string())
    }
}

struct RemoteModuleLoader {
    sources: HashMap<String, String>,
}

impl Loader for RemoteModuleLoader {
    fn load<'js>(
        &mut self,
        context: &Ctx<'js>,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, rquickjs::module::Declared>> {
        if attributes.is_some() {
            return Err(rquickjs::Error::new_loading(name));
        }
        let source = self
            .sources
            .get(name)
            .ok_or_else(|| rquickjs::Error::new_loading(name))?;
        Module::declare(context.clone(), name, source.as_str())
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}
