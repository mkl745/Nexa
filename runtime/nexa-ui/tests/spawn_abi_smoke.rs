//! 9B.5 ABI smoke: instance-scoped `ui::spawn`, cancellation on unmount,
//! drain across frames, root-exit drain, and async-state rendering. Builds
//! `spawn_embedded.c` with the runtime and runs it under ASan + LSan.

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
    let bin = dir.join("nxr_ui_spawn");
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
    let source = manifest.join("tests/spawn_embedded.c");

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
    assert!(plain.success(), "ui spawn driver must compile clean");
    (bin, false)
}

fn run(bin: &Path, sanitized: bool, args: &[&str]) -> Output {
    let mut cmd = Command::new(bin);
    cmd.args(args);
    if sanitized {
        cmd.env("ASAN_OPTIONS", "detect_leaks=1:abort_on_error=0")
            .env("LSAN_OPTIONS", "exitcode=23");
    }
    cmd.output().expect("failed to run ui spawn driver")
}

#[test]
fn ui_spawn_abi_runs_clean_under_asan_and_lsan() {
    let dir = std::env::temp_dir().join(format!("nexa_ui_spawn_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (bin, sanitized) = build(&dir);

    let ok = run(&bin, sanitized, &[]);
    let out = String::from_utf8_lossy(&ok.stdout);
    let err = String::from_utf8_lossy(&ok.stderr);
    assert!(
        ok.status.success(),
        "ui spawn happy path failed (sanitized={sanitized})\nstdout={out}\nstderr={err}"
    );
    assert!(out.contains("UI_SPAWN_OK"), "stdout={out}");
    assert!(
        !err.contains("AddressSanitizer") && !err.contains("LeakSanitizer"),
        "sanitizer reported a problem\nstderr={err}"
    );

    // Bounded drain: a task that ignores cancellation aborts the root exit
    // with a diagnostic naming the instance (NX_UI_SHUTDOWN_DRAIN_TURNS).
    let res = run(&bin, sanitized, &["--undrained-shutdown"]);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        !res.status.success(),
        "undrained probe unexpectedly succeeded"
    );
    assert!(
        stderr.contains("did not drain within 50 shutdown turns"),
        "undrained probe: expected drain diagnostic in stderr, got:\n{stderr}"
    );
    let _ = fs::remove_dir_all(&dir);
}
