//! Mirror of the `nexa-runtime-core` crate-level rustdoc example (src/lib.rs).
//! Kept as a normal integration test because this sandbox has no `rustdoc`, so
//! `cargo test --doc` cannot run; this test fails if the example stops compiling.

#[test]
fn crate_level_example_compiles_and_passes() {
    use nexa_runtime_core::{FnModule, Runtime, RuntimeConfig, RuntimeProfile};
    use std::sync::Arc;

    let runtime = Runtime::new(
        RuntimeConfig::default()
            .with_name("demo")
            .with_profile(RuntimeProfile::Core),
    )
    .unwrap();
    runtime
        .register_module(Arc::new(FnModule::new("clock", |_| Ok(()))))
        .unwrap();
    runtime.start().unwrap();
    assert!(runtime.is_ready());
    let report = runtime.shutdown(false).unwrap();
    assert!(report.is_clean());
}
