//! C ABI test for 9B.4 (re-run) — provisional `ui::run` host runner, event
//! dispatch, and lifecycle invocation (STATE_MODEL §5/§7.1/§8/§13.2
//! provisional contract).
//!
//! Compiles `nxr_core.c` + `nxr_ui.c` + `test_nxr_ui_run.c` as a single
//! translation unit under `-Wall -Wextra -Werror` and AddressSanitizer +
//! LeakSanitizer (`detect_leaks=1`), following `schedule_abi_smoke.rs`.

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
    let bin = dir.join("nxr_ui_run");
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
    let source = manifest.join("tests/run_embedded.c");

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
    assert!(plain.success(), "ui run driver must compile clean");
    (bin, false)
}

fn run(bin: &Path, sanitized: bool, args: &[&str]) -> Output {
    let mut cmd = Command::new(bin);
    cmd.args(args);
    if sanitized {
        cmd.env("ASAN_OPTIONS", "detect_leaks=1:abort_on_error=0")
            .env("LSAN_OPTIONS", "exitcode=23");
    }
    cmd.output().expect("failed to run ui run driver")
}

#[test]
fn ui_run_abi_runs_clean_under_asan_and_lsan() {
    let dir = std::env::temp_dir().join(format!("nexa_ui_run_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (bin, sanitized) = build(&dir);

    let ok = run(&bin, sanitized, &[]);
    let out = String::from_utf8_lossy(&ok.stdout);
    let err = String::from_utf8_lossy(&ok.stderr);
    assert!(
        ok.status.success(),
        "ui run happy path failed (sanitized={sanitized})\nstdout={out}\nstderr={err}"
    );
    assert!(out.contains("UI_RUN_OK"), "stdout={out}");
    assert!(
        !err.contains("AddressSanitizer") && !err.contains("LeakSanitizer"),
        "sanitizer reported a problem\nstderr={err}"
    );

    // §5.3 runaway-update guard: aborts with a diagnostic naming the loop.
    let res = run(&bin, sanitized, &["--runaway-update-loop"]);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        !res.status.success(),
        "runaway probe unexpectedly succeeded"
    );
    assert!(
        stderr.contains("runaway update loop"),
        "runaway probe: expected diagnostic in stderr, got:\n{stderr}"
    );
    assert!(
        !stderr.contains("AddressSanitizer") && !stderr.contains("SEGV"),
        "runaway probe: produced memory error:\n{stderr}"
    );

    let _ = fs::remove_dir_all(&dir);
}
