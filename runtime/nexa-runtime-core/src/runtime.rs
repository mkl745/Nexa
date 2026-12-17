//! The runtime lifecycle object.
//!
//! One [`Runtime`] owns: configuration, a resource ledger, an ordered module
//! graph and a metric set. It is a plain value with interior mutability — there
//! is no process-wide singleton, no static constructor and no hidden thread.
//! Several runtimes may exist in one process (tests rely on this).
//!
//! Lifecycle: `Cold -> Initializing -> Ready -> Stopping -> Stopped`, with
//! `Failed` reachable from `Initializing` or `Stopping`. Every transition is
//! checked; misuse returns [`ErrorKind::Lifecycle`] instead of silently doing
//! something surprising.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::config::RuntimeConfig;
use crate::diag::{Diagnostics, Metrics};
use crate::error::{ErrorKind, RuntimeError};
use crate::module::{Module, ModuleContext, ModuleRegistry};
use crate::resource::{ResourceClass, ResourceGuard, ResourceRegistry, ResourceSnapshot, lock};

/// Lifecycle state of a runtime instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeState {
    /// Constructed but never started.
    Cold,
    /// Modules are starting.
    Initializing,
    /// All modules started; the runtime is usable.
    Ready,
    /// Shutdown in progress.
    Stopping,
    /// Shut down cleanly.
    Stopped,
    /// Start or shutdown failed; inspect `last_error`.
    Failed,
}

impl RuntimeState {
    /// Stable token for diagnostics and logs.
    pub fn as_str(self) -> &'static str {
        match self {
            RuntimeState::Cold => "cold",
            RuntimeState::Initializing => "initializing",
            RuntimeState::Ready => "ready",
            RuntimeState::Stopping => "stopping",
            RuntimeState::Stopped => "stopped",
            RuntimeState::Failed => "failed",
        }
    }
}

/// Result of a shutdown attempt.
#[derive(Debug, Clone)]
pub struct ShutdownReport {
    /// Final state after the attempt.
    pub state: RuntimeState,
    /// Modules that stopped successfully.
    pub modules_stopped: usize,
    /// Modules whose stop hook failed.
    pub modules_failed: usize,
    /// Resources still counted when shutdown finished.
    pub residual_resources: ResourceSnapshot,
    /// Whether residual resources were tolerated (`shutdown_force`).
    pub forced: bool,
    /// Wall time spent in shutdown.
    pub elapsed: Duration,
}

impl ShutdownReport {
    /// True when shutdown was clean: every module stopped and nothing leaked.
    pub fn is_clean(&self) -> bool {
        self.state == RuntimeState::Stopped
            && self.modules_failed == 0
            && self.residual_resources.live == 0
    }
}

#[derive(Debug)]
struct Inner {
    state: RuntimeState,
    created_at: Instant,
    ready_at: Option<Instant>,
    stopped_at: Option<Instant>,
    last_error: Option<String>,
    report: Option<ShutdownReport>,
}

/// A runtime instance.
#[derive(Debug)]
pub struct Runtime {
    config: RuntimeConfig,
    registry: Arc<ResourceRegistry>,
    modules: ModuleRegistry,
    metrics: Metrics,
    inner: Mutex<Inner>,
}

impl Runtime {
    /// Creates a runtime, validating the configuration. Does not start anything.
    pub fn new(config: RuntimeConfig) -> Result<Self, RuntimeError> {
        config.validate()?;
        let registry = ResourceRegistry::new(config.resources).into_shared();
        Ok(Runtime {
            config,
            registry,
            modules: ModuleRegistry::new(),
            metrics: Metrics::new(),
            inner: Mutex::new(Inner {
                state: RuntimeState::Cold,
                created_at: Instant::now(),
                ready_at: None,
                stopped_at: None,
                last_error: None,
                report: None,
            }),
        })
    }

    /// Registers a module. Must be called before [`Runtime::start`].
    pub fn register_module(&self, module: Arc<dyn Module>) -> Result<(), RuntimeError> {
        if self.state() != RuntimeState::Cold {
            return Err(RuntimeError::new(
                ErrorKind::Lifecycle,
                "modules can only be registered while the runtime is cold",
            ));
        }
        self.modules.register(module)
    }

    /// Starts every registered module in dependency order.
    ///
    /// Idempotency: starting an already-ready runtime is a lifecycle error, not
    /// a no-op, because double-start usually means a caller bug that would
    /// otherwise double-spawn background work.
    pub fn start(&self) -> Result<(), RuntimeError> {
        {
            let mut inner = lock(&self.inner);
            match inner.state {
                RuntimeState::Cold | RuntimeState::Failed => {
                    inner.state = RuntimeState::Initializing;
                    inner.last_error = None;
                }
                other => {
                    return Err(RuntimeError::new(
                        ErrorKind::Lifecycle,
                        format!("cannot start a runtime in state `{}`", other.as_str()),
                    ));
                }
            }
        }

        let ctx = self.module_context();
        match self.modules.start_all(&ctx) {
            Ok(()) => {
                let mut inner = lock(&self.inner);
                inner.state = RuntimeState::Ready;
                inner.ready_at = Some(Instant::now());
                self.metrics.set_gauge("runtime_ready", 1);
                Ok(())
            }
            Err(err) => {
                let mut inner = lock(&self.inner);
                inner.state = RuntimeState::Failed;
                inner.last_error = Some(err.flattened());
                self.metrics.set_gauge("runtime_ready", 0);
                Err(err)
            }
        }
    }

    /// Shuts the runtime down: stops modules in reverse order, then verifies the
    /// resource ledger is empty.
    ///
    /// A clean shutdown requires the ledger to be empty. With `force = true`
    /// residual resources are reported but do not fail shutdown (useful in
    /// tests and in crash handlers). Calling `shutdown` on an already stopped
    /// runtime returns the previous report instead of running hooks twice.
    pub fn shutdown(&self, force: bool) -> Result<ShutdownReport, RuntimeError> {
        let started_at = Instant::now();
        {
            let mut inner = lock(&self.inner);
            match inner.state {
                RuntimeState::Stopped => {
                    if let Some(report) = &inner.report {
                        return Ok(report.clone());
                    }
                    return Ok(ShutdownReport {
                        state: RuntimeState::Stopped,
                        modules_stopped: 0,
                        modules_failed: 0,
                        residual_resources: self.registry.snapshot(),
                        forced: force,
                        elapsed: Duration::ZERO,
                    });
                }
                RuntimeState::Cold => {
                    inner.state = RuntimeState::Stopped;
                    inner.stopped_at = Some(Instant::now());
                    let report = ShutdownReport {
                        state: RuntimeState::Stopped,
                        modules_stopped: 0,
                        modules_failed: 0,
                        residual_resources: self.registry.snapshot(),
                        forced: force,
                        elapsed: started_at.elapsed(),
                    };
                    inner.report = Some(report.clone());
                    return Ok(report);
                }
                _ => inner.state = RuntimeState::Stopping,
            }
        }
        self.metrics.set_gauge("runtime_ready", 0);

        let ctx = self.module_context();
        let stop_result = self.modules.stop_all(&ctx);
        let entries = self.modules.entries();
        let modules_failed = entries
            .iter()
            .filter(|e| e.state.as_str() == "failed")
            .count();
        let modules_stopped = entries
            .iter()
            .filter(|e| e.state.as_str() == "stopped")
            .count();

        let residual = self.registry.snapshot();
        let clean = stop_result.is_ok() && residual.live == 0;

        let mut inner = lock(&self.inner);
        let final_state = if clean || force {
            RuntimeState::Stopped
        } else {
            RuntimeState::Failed
        };
        inner.state = final_state;
        inner.stopped_at = Some(Instant::now());
        let mut error = None;
        if let Err(err) = stop_result {
            inner.last_error = Some(err.flattened());
            if !force {
                error = Some(err);
            }
        }
        if residual.live > 0 && !force {
            let msg = format!(
                "shutdown left {} tracked resource(s) live ({}); pass force to override",
                residual.live,
                residual
                    .classes
                    .iter()
                    .filter(|(_, u)| u.live > 0)
                    .map(|(c, u)| format!("{}={}", c.as_str(), u.live))
                    .collect::<Vec<_>>()
                    .join(",")
            );
            inner.last_error = Some(msg.clone());
            if error.is_none() {
                error = Some(RuntimeError::new(ErrorKind::ResourceLimit, msg));
            }
        }
        let report = ShutdownReport {
            state: final_state,
            modules_stopped,
            modules_failed,
            residual_resources: residual,
            forced: force,
            elapsed: started_at.elapsed(),
        };
        inner.report = Some(report.clone());
        drop(inner);
        match error {
            Some(err) => Err(err),
            None => Ok(report),
        }
    }

    fn module_context(&self) -> ModuleContext<'_> {
        ModuleContext {
            runtime_name: &self.config.name,
            diagnostics: self.config.diagnostics,
            shutdown_grace: self.config.shutdown_grace,
        }
    }

    /// Current lifecycle state.
    pub fn state(&self) -> RuntimeState {
        lock(&self.inner).state
    }

    /// Configured profile.
    pub fn profile(&self) -> crate::config::RuntimeProfile {
        self.config.profile
    }

    /// Instance name.
    pub fn name(&self) -> &str {
        &self.config.name
    }

    /// Read-only configuration.
    pub fn config(&self) -> &RuntimeConfig {
        &self.config
    }

    /// True once all modules have started and shutdown has not begun.
    pub fn is_ready(&self) -> bool {
        self.state() == RuntimeState::Ready
    }

    /// Shared resource ledger.
    pub fn resources(&self) -> &Arc<ResourceRegistry> {
        &self.registry
    }

    /// Metrics set.
    pub fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    /// Module registry (read-only operations: `entries`, `start_order`).
    pub fn modules(&self) -> &ModuleRegistry {
        &self.modules
    }

    /// Acquires a counted resource from the runtime ledger.
    pub fn track(&self, class: ResourceClass, bytes: u64) -> Result<ResourceGuard, RuntimeError> {
        self.registry.acquire(class, bytes)
    }

    /// Last failure recorded by the lifecycle.
    pub fn last_error(&self) -> Option<String> {
        lock(&self.inner).last_error.clone()
    }

    /// Builds a diagnostics snapshot.
    ///
    /// `modules`, `counters` and `gauges` are only populated when the runtime
    /// was configured with `diagnostics = true` (the development profile does
    /// this by default); the cheap fields (state, resources) are always filled.
    pub fn diagnostics(&self) -> Diagnostics {
        let inner = lock(&self.inner);
        let extended = self.config.diagnostics;
        Diagnostics {
            name: self.config.name.clone(),
            profile: self.config.profile,
            state: inner.state,
            uptime: inner.created_at.elapsed(),
            ready_for: inner.ready_at.map(|t| t.elapsed()),
            resources: self.registry.snapshot(),
            modules: if extended {
                self.modules.entries()
            } else {
                Vec::new()
            },
            counters: if extended {
                self.metrics.counters_snapshot()
            } else {
                Vec::new()
            },
            gauges: if extended {
                self.metrics.gauges_snapshot()
            } else {
                Vec::new()
            },
            clean_shutdown: inner.state == RuntimeState::Stopped && self.registry.is_clean(),
        }
    }
}

/// Convenience: build, start and return a ready runtime.
///
/// Fails with the start error if any module fails; the runtime is shut down
/// (force) before the error is returned so partially started modules do not
/// outlive the failed call.
pub fn start_runtime(config: RuntimeConfig) -> Result<Runtime, RuntimeError> {
    let runtime = Runtime::new(config)?;
    match runtime.start() {
        Ok(()) => Ok(runtime),
        Err(err) => {
            let _ = runtime.shutdown(true);
            Err(err)
        }
    }
}
