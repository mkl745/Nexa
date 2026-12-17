//! Module initialization and ordered shutdown.
//!
//! Modules are declared as trait objects with explicit dependency edges. The
//! runtime sorts them topologically (ties broken by name so the order is
//! reproducible), starts dependencies first, and stops them in exact reverse
//! order. Dependency cycles are a configuration error, reported before anything
//! starts.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use crate::error::{ErrorKind, RuntimeError};
use crate::resource::lock;

/// What a module may touch while starting or stopping.
#[derive(Debug)]
pub struct ModuleContext<'a> {
    /// Runtime name (for log correlation).
    pub runtime_name: &'a str,
    /// Whether the runtime was configured for extended diagnostics.
    pub diagnostics: bool,
    /// Grace budget a stop hook may spend draining.
    pub shutdown_grace: std::time::Duration,
}

/// A runtime subsystem with an ordered lifecycle.
///
/// Implementations must be cheap to start, must not spawn unmetered background
/// threads without recording them in the resource ledger, and must make `stop`
/// idempotent-safe: the runtime guarantees one `start` before any `stop`, but a
/// failed start still triggers `stop` for the modules that did start.
pub trait Module: Send + Sync {
    /// Unique, stable name used in diagnostics and dependency edges.
    fn name(&self) -> &'static str;

    /// Names this module must start after.
    fn dependencies(&self) -> &'static [&'static str] {
        &[]
    }

    /// Brings the module up. Returning `Err` aborts the runtime start.
    fn start(&self, ctx: &ModuleContext<'_>) -> Result<(), RuntimeError>;

    /// Brings the module down. Always called in reverse start order.
    fn stop(&self, _ctx: &ModuleContext<'_>) -> Result<(), RuntimeError> {
        Ok(())
    }
}

/// Lifecycle state of one module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleState {
    /// Registered, not yet started.
    Pending,
    /// `start` succeeded.
    Started,
    /// `start` failed; `stop` was not called.
    Failed,
    /// `stop` completed (or was attempted after a failed start).
    Stopped,
}

impl ModuleState {
    /// Stable token for diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            ModuleState::Pending => "pending",
            ModuleState::Started => "started",
            ModuleState::Failed => "failed",
            ModuleState::Stopped => "stopped",
        }
    }
}

/// One registered module plus its recorded state and last error.
#[derive(Debug, Clone)]
pub struct ModuleEntry {
    /// Module name.
    pub name: &'static str,
    /// Declared dependencies.
    pub dependencies: Vec<&'static str>,
    /// Current state.
    pub state: ModuleState,
    /// Flattened message of the failure that moved the module to `Failed`/kept
    /// it from stopping cleanly.
    pub last_error: Option<String>,
}

/// Deterministic module graph.
#[derive(Debug, Default)]
pub struct ModuleRegistry {
    modules: Mutex<BTreeMap<&'static str, Registered>>,
}

struct Registered {
    module: Arc<dyn Module>,
    state: ModuleState,
    last_error: Option<String>,
}

impl std::fmt::Debug for Registered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registered")
            .field("module", &self.module.name())
            .field("state", &self.state)
            .field("last_error", &self.last_error)
            .finish()
    }
}

impl ModuleRegistry {
    /// Empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a module. Duplicate names are a configuration error.
    pub fn register(&self, module: Arc<dyn Module>) -> Result<(), RuntimeError> {
        let name = module.name();
        if name.is_empty() {
            return Err(RuntimeError::config("module name must not be empty"));
        }
        let mut modules = lock(&self.modules);
        if modules.contains_key(name) {
            return Err(RuntimeError::config(format!(
                "module `{name}` registered twice"
            )));
        }
        modules.insert(
            name,
            Registered {
                module,
                state: ModuleState::Pending,
                last_error: None,
            },
        );
        Ok(())
    }

    /// Number of registered modules.
    pub fn len(&self) -> usize {
        lock(&self.modules).len()
    }

    /// True when no module is registered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Snapshot of every module, sorted by name.
    pub fn entries(&self) -> Vec<ModuleEntry> {
        lock(&self.modules)
            .iter()
            .map(|(name, reg)| ModuleEntry {
                name,
                dependencies: reg.module.dependencies().to_vec(),
                state: reg.state,
                last_error: reg.last_error.clone(),
            })
            .collect()
    }

    /// Computes the start order: dependencies first, ties by name.
    ///
    /// Errors on unknown dependencies and on cycles (the error names the cycle).
    pub fn start_order(&self) -> Result<Vec<&'static str>, RuntimeError> {
        let modules = lock(&self.modules);
        // Validate edges.
        for (name, reg) in modules.iter() {
            for dep in reg.module.dependencies() {
                if !modules.contains_key(dep) {
                    return Err(RuntimeError::config(format!(
                        "module `{name}` depends on `{dep}`, which is not registered"
                    )));
                }
            }
        }

        let mut order: Vec<&'static str> = Vec::with_capacity(modules.len());
        let mut done: BTreeSet<&'static str> = BTreeSet::new();
        // Kahn-style repeated scan over the name-sorted map keeps the output
        // deterministic without extra bookkeeping.
        while order.len() < modules.len() {
            let mut progressed = false;
            for (name, reg) in modules.iter() {
                if done.contains(name) {
                    continue;
                }
                if reg
                    .module
                    .dependencies()
                    .iter()
                    .all(|dep| done.contains(dep))
                {
                    order.push(name);
                    done.insert(name);
                    progressed = true;
                }
            }
            if !progressed {
                let blocked: Vec<&str> = modules
                    .keys()
                    .copied()
                    .filter(|n| !done.contains(n))
                    .collect();
                return Err(RuntimeError::config(format!(
                    "module dependency cycle involving [{}]",
                    blocked.join(", ")
                )));
            }
        }
        Ok(order)
    }

    /// Starts every module in dependency order.
    ///
    /// On failure, modules already started by *this* call are stopped in reverse
    /// order and the error is returned with the failing module's context.
    pub fn start_all(&self, ctx: &ModuleContext<'_>) -> Result<(), RuntimeError> {
        let order = self.start_order()?;
        let mut started: Vec<&'static str> = Vec::new();
        for name in order {
            let module = {
                let modules = lock(&self.modules);
                Arc::clone(&modules[&name].module)
            };
            match module.start(ctx) {
                Ok(()) => {
                    let mut modules = lock(&self.modules);
                    if let Some(reg) = modules.get_mut(name) {
                        reg.state = ModuleState::Started;
                        reg.last_error = None;
                    }
                    started.push(name);
                }
                Err(err) => {
                    {
                        let mut modules = lock(&self.modules);
                        if let Some(reg) = modules.get_mut(name) {
                            reg.state = ModuleState::Failed;
                            reg.last_error = Some(err.flattened());
                        }
                    }
                    // Roll back the modules this call started.
                    for done_name in started.into_iter().rev() {
                        let module = {
                            let modules = lock(&self.modules);
                            Arc::clone(&modules[done_name].module)
                        };
                        let stop_result = module.stop(ctx);
                        let mut modules = lock(&self.modules);
                        if let Some(reg) = modules.get_mut(done_name) {
                            match stop_result {
                                Ok(()) => reg.state = ModuleState::Stopped,
                                Err(stop_err) => {
                                    reg.state = ModuleState::Failed;
                                    reg.last_error = Some(stop_err.flattened());
                                }
                            }
                        }
                    }
                    return Err(err
                        .with_context(format!("while starting module `{name}`"))
                        .kind_set(ErrorKind::ModuleInit));
                }
            }
        }
        Ok(())
    }

    /// Stops every started module in reverse start order.
    ///
    /// Collects failures instead of stopping at the first one: a module that
    /// cannot stop must not prevent its dependencies from being released.
    pub fn stop_all(&self, ctx: &ModuleContext<'_>) -> Result<(), RuntimeError> {
        let order = self.start_order()?;
        let mut failures: Vec<String> = Vec::new();
        for name in order.into_iter().rev() {
            let (module, state) = {
                let modules = lock(&self.modules);
                let reg = &modules[&name];
                (Arc::clone(&reg.module), reg.state)
            };
            if state != ModuleState::Started {
                continue;
            }
            match module.stop(ctx) {
                Ok(()) => {
                    let mut modules = lock(&self.modules);
                    if let Some(reg) = modules.get_mut(name) {
                        reg.state = ModuleState::Stopped;
                    }
                }
                Err(err) => {
                    let flattened = err.flattened();
                    {
                        let mut modules = lock(&self.modules);
                        if let Some(reg) = modules.get_mut(name) {
                            reg.state = ModuleState::Failed;
                            reg.last_error = Some(flattened.clone());
                        }
                    }
                    failures.push(format!("module `{name}` failed to stop: {flattened}"));
                }
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(RuntimeError::new(
                ErrorKind::ModuleShutdown,
                failures.join("; "),
            ))
        }
    }
}

/// Start/stop hook signature used by [`FnModule`].
pub type ModuleHook = dyn Fn(&ModuleContext<'_>) -> Result<(), RuntimeError> + Send + Sync;

/// Helper for building trivial modules in tests and samples.
pub struct FnModule {
    name: &'static str,
    deps: &'static [&'static str],
    on_start: Box<ModuleHook>,
    on_stop: Box<ModuleHook>,
}

impl FnModule {
    /// Module with no dependencies and no stop hook.
    pub fn new(
        name: &'static str,
        on_start: impl Fn(&ModuleContext<'_>) -> Result<(), RuntimeError> + Send + Sync + 'static,
    ) -> Self {
        FnModule {
            name,
            deps: &[],
            on_start: Box::new(on_start),
            on_stop: Box::new(|_| Ok(())),
        }
    }

    /// Declares dependencies.
    pub fn with_deps(mut self, deps: &'static [&'static str]) -> Self {
        self.deps = deps;
        self
    }

    /// Adds a stop hook.
    pub fn with_stop(
        mut self,
        on_stop: impl Fn(&ModuleContext<'_>) -> Result<(), RuntimeError> + Send + Sync + 'static,
    ) -> Self {
        self.on_stop = Box::new(on_stop);
        self
    }
}

impl std::fmt::Debug for FnModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FnModule")
            .field("name", &self.name)
            .field("deps", &self.deps)
            .finish_non_exhaustive()
    }
}

impl Module for FnModule {
    fn name(&self) -> &'static str {
        self.name
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.deps
    }

    fn start(&self, ctx: &ModuleContext<'_>) -> Result<(), RuntimeError> {
        (self.on_start)(ctx)
    }

    fn stop(&self, ctx: &ModuleContext<'_>) -> Result<(), RuntimeError> {
        (self.on_stop)(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn ctx() -> ModuleContext<'static> {
        ModuleContext {
            runtime_name: "test",
            diagnostics: false,
            shutdown_grace: std::time::Duration::from_millis(10),
        }
    }

    #[test]
    fn start_order_respects_dependencies_and_is_deterministic() {
        let registry = ModuleRegistry::new();
        registry
            .register(Arc::new(
                FnModule::new("http", |_| Ok(())).with_deps(&["net", "json"]),
            ))
            .unwrap();
        registry
            .register(Arc::new(FnModule::new("json", |_| Ok(()))))
            .unwrap();
        registry
            .register(Arc::new(FnModule::new("net", |_| Ok(()))))
            .unwrap();
        registry
            .register(Arc::new(FnModule::new("db", |_| Ok(()))))
            .unwrap();
        let order = registry.start_order().unwrap();
        assert_eq!(order, vec!["db", "json", "net", "http"]);
        let again = registry.start_order().unwrap();
        assert_eq!(order, again);
    }

    #[test]
    fn unknown_dependency_is_a_config_error() {
        let registry = ModuleRegistry::new();
        registry
            .register(Arc::new(
                FnModule::new("http", |_| Ok(())).with_deps(&["net"]),
            ))
            .unwrap();
        let err = registry.start_order().unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Config);
        assert!(err.message().contains("not registered"));
    }

    #[test]
    fn dependency_cycle_is_rejected() {
        let registry = ModuleRegistry::new();
        registry
            .register(Arc::new(FnModule::new("a", |_| Ok(())).with_deps(&["b"])))
            .unwrap();
        registry
            .register(Arc::new(FnModule::new("b", |_| Ok(())).with_deps(&["a"])))
            .unwrap();
        let err = registry.start_order().unwrap_err();
        assert!(err.message().contains("cycle"), "unexpected error: {err}");
    }

    #[test]
    fn start_all_rolls_back_started_modules_on_failure() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let registry = ModuleRegistry::new();
        let start_log = Arc::clone(&order);
        let stop_log = Arc::clone(&order);
        registry
            .register(Arc::new(
                FnModule::new("first", move |_| {
                    start_log.lock().unwrap().push("start:first");
                    Ok(())
                })
                .with_stop(move |_| {
                    stop_log.lock().unwrap().push("stop:first");
                    Ok(())
                }),
            ))
            .unwrap();
        let log2 = Arc::clone(&order);
        registry
            .register(Arc::new(
                FnModule::new("second", move |_| {
                    log2.lock().unwrap().push("start:second");
                    Err(RuntimeError::new(ErrorKind::Io, "port busy"))
                })
                .with_deps(&["first"]),
            ))
            .unwrap();

        let err = registry.start_all(&ctx()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::ModuleInit);
        assert!(err.flattened().contains("port busy"));
        assert_eq!(
            *order.lock().unwrap(),
            vec!["start:first", "start:second", "stop:first"]
        );
        let entries = registry.entries();
        assert_eq!(entries[0].state, ModuleState::Stopped); // first
        assert_eq!(entries[1].state, ModuleState::Failed); // second
    }

    #[test]
    fn stop_all_runs_in_reverse_start_order_and_continues_after_failure() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let registry = ModuleRegistry::new();
        let l1 = Arc::clone(&log);
        registry
            .register(Arc::new(FnModule::new("a", |_| Ok(())).with_stop(
                move |_| {
                    l1.lock().unwrap().push("stop:a");
                    Ok(())
                },
            )))
            .unwrap();
        let l2 = Arc::clone(&log);
        registry
            .register(Arc::new(
                FnModule::new("b", |_| Ok(()))
                    .with_deps(&["a"])
                    .with_stop(move |_| {
                        l2.lock().unwrap().push("stop:b");
                        Err(RuntimeError::new(ErrorKind::Internal, "b stuck"))
                    }),
            ))
            .unwrap();
        registry.start_all(&ctx()).unwrap();
        let err = registry.stop_all(&ctx()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::ModuleShutdown);
        assert_eq!(*log.lock().unwrap(), vec!["stop:b", "stop:a"]);
        assert_eq!(registry.entries()[0].state, ModuleState::Stopped);
        assert_eq!(registry.entries()[1].state, ModuleState::Failed);
    }

    #[test]
    fn duplicate_registration_is_rejected() {
        let registry = ModuleRegistry::new();
        registry
            .register(Arc::new(FnModule::new("dup", |_| Ok(()))))
            .unwrap();
        let err = registry
            .register(Arc::new(FnModule::new("dup", |_| Ok(()))))
            .unwrap_err();
        assert!(err.message().contains("twice"));
    }

    #[test]
    fn start_count_matches_registered_modules() {
        let started = Arc::new(AtomicUsize::new(0));
        let registry = ModuleRegistry::new();
        for name in ["a", "b", "c"] {
            let counter = Arc::clone(&started);
            registry
                .register(Arc::new(FnModule::new(name, move |_| {
                    counter.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })))
                .unwrap();
        }
        registry.start_all(&ctx()).unwrap();
        assert_eq!(started.load(Ordering::SeqCst), 3);
    }
}
