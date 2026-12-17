//! Mirror of the `nexa-async` crate-level rustdoc example (src/lib.rs).
//! Kept as a normal integration test because this sandbox has no `rustdoc`, so
//! `cargo test --doc` cannot run; this test fails if the example stops compiling.

#[test]
fn crate_level_example_compiles_and_passes() {
    use nexa_async::{AsyncConfig, AsyncRuntime};
    use std::time::Duration;

    let rt = AsyncRuntime::new(AsyncConfig::default().with_workers(2)).unwrap();
    let handle = rt.spawn(async { 21 * 2 }).unwrap();
    assert_eq!(rt.block_on(handle).unwrap(), 42);

    let slow = rt
        .spawn(async { std::future::pending::<()>().await })
        .unwrap();
    let err = rt
        .block_on(rt.timeout(Duration::from_millis(20), slow))
        .unwrap_err();
    assert_eq!(err.to_string(), "deadline elapsed");
    let report = rt.shutdown(Duration::from_millis(50));
    assert!(report.is_clean(), "{report:?}");
}
