//! Phase 10.5j: smoke-check the machine-readable headless benchmark contract.

use std::process::Command;

#[test]
fn headless_benchmark_emits_expected_workload_and_measurements() {
    let output = Command::new(env!("CARGO_BIN_EXE_nexa-ui-perf"))
        .args(["--mode", "frames", "--warmup", "1", "--iterations", "3"])
        .output()
        .expect("launch nexa-ui-perf benchmark binary");
    assert!(
        output.status.success(),
        "benchmark exited with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let document = String::from_utf8(output.stdout).expect("benchmark output is UTF-8");
    assert!(document.starts_with("{\"schema\":\"nexa.phase10_5j.ui-bench/v1\""));
    assert!(document.contains("\"mode\":\"frames\""));
    assert!(document.contains("\"screen_children\":12"));
    assert!(document.contains("\"screen_nodes\":13"));
    assert!(document.contains("\"schedule_components\":33"));
    assert!(document.contains("\"shared_state_readers\":33"));
    assert!(document.contains("\"display_list_commands\":13"));
    assert!(document.contains("\"semantic_root_children\":12"));
    for metric in [
        "screen_tree_build",
        "schedule_compute",
        "state_write_and_schedule_execute",
        "layout_committed",
        "build_scene",
        "emit_display_list",
        "build_semantics",
        "headless_frame_pipeline",
    ] {
        assert!(
            document.contains(&format!("\"{metric}\":{{\"iterations\":3,\"total_ns\":")),
            "benchmark output is missing {metric} or its raw iteration count"
        );
    }
}
