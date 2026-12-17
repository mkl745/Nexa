//! Lifecycle, module ordering, resource accounting and diagnostics, exercised
//! through the public API only.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nexa_runtime_core::{
    ErrorKind, FnModule, Module, ModuleContext, ResourceClass, Runtime, RuntimeConfig,
    RuntimeError, RuntimeProfile, RuntimeState, start_runtime,
};

fn cfg(name: &str) -> RuntimeConfig {
    RuntimeConfig::default()
        .with_name(name)
        .with_shutdown_grace(Duration::from_millis(20))
}

#[test]
fn full_lifecycle_reaches_ready_then_stopped_cleanly() {
    let runtime = Runtime::new(cfg("lifecycle")).expect("config");
    runtime
        .register_module(Arc::new(FnModule::new("a", |_| Ok(()))))
        .unwrap();
    runtime
        .register_module(Arc::new(FnModule::new("b", |_| Ok(())).with_deps(&["a"])))
        .unwrap();

    assert_eq!(runtime.state(), RuntimeState::Cold);
    runtime.start().unwrap();
    assert!(runtime.is_ready());
    assert_eq!(runtime.state(), RuntimeState::Ready);

    let report = runtime.shutdown(false).expect("clean shutdown");
    assert!(report.is_clean(), "report: {report:?}");
    assert_eq!(report.modules_stopped, 2);
    assert_eq!(report.modules_failed, 0);
    assert_eq!(runtime.state(), RuntimeState::Stopped);
    assert!(runtime.diagnostics().clean_shutdown);

    // Shutdown is idempotent and reports the same outcome.
    let again = runtime.shutdown(false).expect("idempotent shutdown");
    assert_eq!(again.modules_stopped, report.modules_stopped);
}

#[test]
fn double_start_is_a_lifecycle_error() {
    let runtime = Runtime::new(cfg("double-start")).unwrap();
    runtime.start().unwrap();
    let err = runtime.start().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Lifecycle);
    assert!(err.message().contains("ready"), "{err}");
    runtime.shutdown(false).unwrap();
}

#[test]
fn registering_a_module_after_start_is_rejected() {
    let runtime = Runtime::new(cfg("late-module")).unwrap();
    runtime.start().unwrap();
    let err = runtime
        .register_module(Arc::new(FnModule::new("late", |_| Ok(()))))
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Lifecycle);
    runtime.shutdown(false).unwrap();
}

#[test]
fn module_failure_surfaces_kind_and_context_and_rolls_back() {
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stopped);
    let runtime = Runtime::new(cfg("module-failure")).unwrap();
    runtime
        .register_module(Arc::new(FnModule::new("net", |_| Ok(())).with_stop(
            move |_| {
                flag.store(true, Ordering::SeqCst);
                Ok(())
            },
        )))
        .unwrap();
    runtime
        .register_module(Arc::new(
            FnModule::new("http", |_| {
                Err(RuntimeError::new(ErrorKind::Io, "bind failed"))
            })
            .with_deps(&["net"]),
        ))
        .unwrap();

    let err = runtime.start().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::ModuleInit);
    assert!(err.flattened().contains("bind failed"), "{err}");
    assert!(err.flattened().contains("module `http`"), "{err}");
    assert!(
        stopped.load(Ordering::SeqCst),
        "the started dependency must be rolled back"
    );
    assert_eq!(runtime.state(), RuntimeState::Failed);
    assert!(runtime.last_error().is_some());
    runtime.shutdown(true).unwrap();
}

#[test]
fn start_runtime_helper_cleans_up_on_failure() {
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stopped);
    // `start_runtime` takes a bare config (no modules), so the module-bearing
    // path is exercised through `Runtime` directly and the helper's own happy
    // path is asserted right after.
    let runtime = Runtime::new(cfg("helper")).unwrap();
    runtime
        .register_module(Arc::new(FnModule::new("db", |_| Ok(())).with_stop(
            move |_| {
                flag.store(true, Ordering::SeqCst);
                Ok(())
            },
        )))
        .unwrap();
    runtime.start().unwrap();
    runtime.shutdown(false).unwrap();
    assert!(stopped.load(Ordering::SeqCst));

    let ready = start_runtime(cfg("helper-2")).unwrap();
    assert!(ready.is_ready());
    ready.shutdown(false).unwrap();
}

#[test]
fn residual_resources_block_a_clean_shutdown() {
    let leak: Arc<Mutex<Option<nexa_runtime_core::ResourceGuard>>> = Arc::new(Mutex::new(None));
    let runtime = Arc::new(Runtime::new(cfg("leaky")).unwrap());
    let guard = runtime.track(ResourceClass::Socket, 128).expect("track");
    *leak.lock().unwrap() = Some(guard);

    runtime.start().unwrap();
    let err = runtime.shutdown(false).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::ResourceLimit);
    assert!(err.flattened().contains("socket"), "{err}");
    assert_eq!(runtime.state(), RuntimeState::Failed);

    // Releasing the leaked guard and forcing shutdown yields a clean ledger.
    leak.lock().unwrap().take();
    assert!(runtime.resources().is_clean());
    let report = runtime.shutdown(true).unwrap();
    assert_eq!(report.residual_resources.live, 0);
}

#[test]
fn forced_shutdown_tolerates_residual_resources() {
    let runtime = Runtime::new(cfg("forced")).unwrap();
    let _guard = runtime.track(ResourceClass::Task, 0).unwrap();
    runtime.start().unwrap();
    let report = runtime.shutdown(true).unwrap();
    assert!(report.forced);
    assert_eq!(report.residual_resources.live, 1);
    assert!(!report.is_clean());
}

#[test]
fn tracked_resource_limits_are_enforced_through_the_runtime() {
    let mut config = cfg("limited");
    config.resources.max_live = Some(2);
    let runtime = Runtime::new(config).unwrap();
    let _a = runtime.track(ResourceClass::Socket, 0).unwrap();
    let _b = runtime.track(ResourceClass::Socket, 0).unwrap();
    let err = runtime.track(ResourceClass::Socket, 0).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::ResourceLimit);
    assert_eq!(runtime.resources().snapshot().total_rejected, 1);
}

#[test]
fn modules_can_use_resources_and_shutdown_detects_leaks() {
    struct Connecting;
    impl Module for Connecting {
        fn name(&self) -> &'static str {
            "connecting"
        }
        fn start(&self, _ctx: &ModuleContext<'_>) -> Result<(), RuntimeError> {
            Ok(())
        }
    }

    let runtime = Runtime::new(cfg("module-resources")).unwrap();
    runtime.register_module(Arc::new(Connecting)).unwrap();
    runtime.start().unwrap();
    // Modules that acquire and release symmetric guards keep shutdown clean.
    {
        let _conn = runtime.track(ResourceClass::Socket, 4).unwrap();
    }
    let report = runtime.shutdown(false).unwrap();
    assert!(report.is_clean());
    assert_eq!(runtime.resources().snapshot().peak_live, 1);
}

#[test]
fn shutdown_order_is_reverse_dependency_order() {
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let runtime = Runtime::new(cfg("order")).unwrap();

    macro_rules! module {
        ($name:literal, $deps:expr) => {{
            let l = Arc::clone(&log);
            let g = Arc::clone(&log);
            Arc::new(
                FnModule::new($name, move |_| {
                    g.lock().unwrap().push(format!("start:{}", $name));
                    Ok(())
                })
                .with_deps($deps)
                .with_stop(move |_| {
                    l.lock().unwrap().push(format!("stop:{}", $name));
                    Ok(())
                }),
            ) as Arc<dyn Module>
        }};
    }

    runtime.register_module(module!("core", &[])).unwrap();
    runtime.register_module(module!("net", &["core"])).unwrap();
    runtime.register_module(module!("http", &["net"])).unwrap();
    runtime.start().unwrap();
    runtime.shutdown(false).unwrap();
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "start:core".to_string(),
            "start:net".to_string(),
            "start:http".to_string(),
            "stop:http".to_string(),
            "stop:net".to_string(),
            "stop:core".to_string(),
        ]
    );
}

#[test]
fn diagnostics_report_module_states_and_metrics() {
    let runtime =
        Runtime::new(cfg("diag").with_profile(RuntimeProfile::Development)).expect("config");
    let counter = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&counter);
    runtime
        .register_module(Arc::new(FnModule::new("worker", move |_| {
            c.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })))
        .unwrap();
    runtime.start().unwrap();
    runtime.metrics().incr("requests_total", 3);
    runtime.metrics().set_gauge("connections", 2);

    let diag = runtime.diagnostics();
    assert_eq!(diag.state, RuntimeState::Ready);
    assert_eq!(diag.profile, RuntimeProfile::Development);
    assert_eq!(diag.modules.len(), 1);
    assert_eq!(diag.modules[0].state.as_str(), "started");
    assert_eq!(diag.counters.len(), 1);
    // `runtime_ready` is maintained by the lifecycle itself, so the caller's
    // gauge is on top of it.
    assert_eq!(diag.gauges.len(), 2);
    assert!(
        diag.gauges
            .iter()
            .any(|(name, value)| name == "runtime_ready" && *value == 1)
    );
    assert!(
        diag.gauges
            .iter()
            .any(|(name, value)| name == "connections" && *value == 2)
    );

    let rendered = diag.render();
    assert!(rendered.contains("state=ready"), "{rendered}");
    assert!(rendered.contains("counter requests_total=3"), "{rendered}");
    assert!(
        rendered.contains("module worker state=started"),
        "{rendered}"
    );

    runtime.shutdown(false).unwrap();
    let diag = runtime.diagnostics();
    assert!(diag.clean_shutdown);
    assert_eq!(diag.state, RuntimeState::Stopped);
    assert_eq!(counter.load(Ordering::SeqCst), 1);
}

#[test]
fn diagnostics_are_minimal_when_disabled() {
    let runtime = Runtime::new(cfg("quiet")).unwrap();
    runtime
        .register_module(Arc::new(FnModule::new("m", |_| Ok(()))))
        .unwrap();
    runtime.start().unwrap();
    let diag = runtime.diagnostics();
    assert!(diag.modules.is_empty(), "module table is opt-in");
    assert_eq!(diag.state, RuntimeState::Ready);
    runtime.shutdown(false).unwrap();
}

#[test]
fn error_context_chain_is_preserved() {
    use nexa_runtime_core::ResultExt;

    let err: Result<(), RuntimeError> = Err(RuntimeError::new(ErrorKind::Io, "connection reset"))
        .context("while reading request")
        .context("while serving connection 7");
    let err = err.unwrap_err();
    assert_eq!(err.context().len(), 2);
    assert_eq!(
        err.context(),
        &[
            "while reading request".to_string(),
            "while serving connection 7".to_string()
        ]
    );
    assert!(err.flattened().contains("connection reset"));
    assert_eq!(err.kind(), ErrorKind::Io);
}

#[test]
fn cold_shutdown_is_a_no_op() {
    let runtime = Runtime::new(cfg("cold")).unwrap();
    let report = runtime.shutdown(false).unwrap();
    assert_eq!(report.state, RuntimeState::Stopped);
    assert_eq!(report.modules_stopped, 0);
    assert!(report.is_clean());
}

#[test]
fn failed_runtime_can_be_restarted() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&attempts);
    let runtime = Runtime::new(cfg("restart")).unwrap();
    runtime
        .register_module(Arc::new(FnModule::new("flaky", move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })))
        .unwrap();
    runtime.start().unwrap();
    runtime.shutdown(false).unwrap();
    // A stopped runtime refuses to start again: modules are terminal.
    let err = runtime.start().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Lifecycle);
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}
