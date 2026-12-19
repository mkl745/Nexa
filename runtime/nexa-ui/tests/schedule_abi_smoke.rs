//! C ABI test for 9B.3c-2 re-render schedule execution (STATE_MODEL §5/§8).
//!
//! Compiles `nxr_core.c` + `nxr_ui.c` + `test_nxr_ui_schedule.c` as a single
//! translation unit under `-Wall -Wextra -Werror` and AddressSanitizer +
//! LeakSanitizer (`detect_leaks=1`), following `handler_abi_smoke.rs`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn find_cc() -> PathBuf {
    if let Ok(cc) = std::env::var("CC") {
        return PathBuf::from(cc);
    }
    for candidate in ["cc", "gcc", "clang"] {
        if Command::new(candidate)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return PathBuf::from(candidate);
        }
    }
    panic!("no C11 compiler found on PATH (checked CC, cc, gcc, clang)");
}

fn build(dir: &Path) -> (PathBuf, bool) {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let core = manifest.join("../nxr-core");
    let bin = dir.join("nxr_ui_schedule");
    let base = [
        "-std=c11".to_string(),
        "-Wall".to_string(),
        "-Wextra".to_string(),
        "-Werror".to_string(),
        "-Wno-unused-function".to_string(),
        "-g".to_string(),
        format!("-I{}", core.display()),
        format!("-I{}", manifest.display()),
    ];
    let source = manifest.join("tests/schedule_embedded.c");

    let sanitized: Vec<String> = base
        .iter()
        .cloned()
        .chain([
            "-fsanitize=address".to_string(),
            "-fsanitize=leak".to_string(),
        ])
        .collect();
    let compile = Command::new(find_cc())
        .args(&sanitized)
        .arg(&source)
        .arg("-o")
        .arg(&bin)
        .status()
        .expect("failed to spawn cc");
    if compile.success() {
        return (bin, true);
    }
    let plain = Command::new(find_cc())
        .args(&base)
        .arg(&source)
        .arg("-o")
        .arg(&bin)
        .status()
        .expect("failed to spawn cc");
    assert!(
        plain.success(),
        "schedule execution driver must compile clean"
    );
    (bin, false)
}

fn run(bin: &Path, sanitized: bool, args: &[&str]) -> Output {
    let mut cmd = Command::new(bin);
    cmd.args(args);
    if sanitized {
        cmd.env("ASAN_OPTIONS", "detect_leaks=1:abort_on_error=0")
            .env("LSAN_OPTIONS", "exitcode=23");
    }
    cmd.output()
        .expect("failed to run schedule execution driver")
}

#[test]
fn schedule_exec_abi_runs_clean_under_asan_and_lsan() {
    let dir = std::env::temp_dir().join(format!("nexa_ui_sched_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (bin, sanitized) = build(&dir);

    let ok = run(&bin, sanitized, &[]);
    let out = String::from_utf8_lossy(&ok.stdout);
    let err = String::from_utf8_lossy(&ok.stderr);
    assert!(
        ok.status.success(),
        "schedule exec happy path failed (sanitized={sanitized})\nstdout={out}\nstderr={err}"
    );
    assert!(out.contains("SCHEDULE_EXEC_OK"), "stdout={out}");
    assert!(
        !err.contains("AddressSanitizer") && !err.contains("LeakSanitizer"),
        "sanitizer reported a problem\nstderr={err}"
    );

    let cases: &[(&str, &str)] = &[
        (
            "--stale-detached-handler",
            "handler call after replace/drop (stale handle)",
        ),
        ("--stale-detached-state", "invalid ui state handle"),
        (
            "--execute-during-render",
            "ui schedule executed during render",
        ),
    ];
    for (mode, needle) in cases {
        let res = run(&bin, sanitized, &[mode]);
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(!res.status.success(), "{mode} unexpectedly succeeded");
        assert!(
            stderr.contains(needle),
            "{mode}: expected {needle:?} in stderr, got:\n{stderr}"
        );
        assert!(
            !stderr.contains("AddressSanitizer") && !stderr.contains("SEGV"),
            "{mode}: produced memory error:\n{stderr}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
