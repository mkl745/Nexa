//! C ABI test for the erased handler table (ADR-0020 Option C,
//! STATE_MODEL §14.1).
//!
//! Compiles the embedded runtime (`nxr_core.c` + `nxr_ui.c`) with the C
//! driver `test_nxr_ui_handlers.c` under the generated code's warning
//! profile (`-Wall -Wextra -Werror`) and under **AddressSanitizer +
//! LeakSanitizer**, because the two behaviours the 9B.2 design requires
//! proven are memory behaviours:
//!
//! 1. the runtime owns the closure environment (heap copy), so an environment
//!    that was a render-stack local still works after the frame returns
//!    (design-b §4.1 dangling-env bug, fixed at the runtime level);
//! 2. a stale handle after replace/drop is a *detected* contract violation
//!    (panic + abort, adapter never invoked, ASan-clean) rather than
//!    undefined behavior (design-b §5.3, ADR-0020).
//!
//! Stale-handle scenarios abort by design, so each runs in its own process
//! and is asserted on its exit status and diagnostic — the same pattern the
//! existing `c_abi_smoke.rs` uses for the state reentrancy rules.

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

/// Builds the handler ABI driver, or returns `None` when this toolchain has no
/// sanitizer runtime (the test then still runs without ASan/LSan rather than
/// silently vanishing).
fn build(dir: &Path) -> (PathBuf, bool) {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let core = manifest.join("../nxr-core");
    let bin = dir.join("nxr_ui_handlers");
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
    // Single translation unit, exactly like generated code (the runtime
    // sources rely on `NXR_API = static` internal linkage).
    let source = manifest.join("tests/handlers_embedded.c");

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
    assert!(plain.success(), "handler ABI driver must compile clean");
    (bin, false)
}

fn run(bin: &Path, sanitized: bool, args: &[&str]) -> Output {
    let mut cmd = Command::new(bin);
    cmd.args(args);
    if sanitized {
        cmd.env("ASAN_OPTIONS", "detect_leaks=1:abort_on_error=0")
            .env("LSAN_OPTIONS", "exitcode=23");
    }
    cmd.output().expect("failed to run handler ABI driver")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn handler_abi_create_call_replace_drop_and_env_ownership() {
    let dir = std::env::temp_dir().join(format!("nexa_ui_handlers_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (bin, sanitized) = build(&dir);

    // Happy path: create/call/replace/drop, refcounting, generation reuse,
    // reentrant replacement, owned non-Copy environment, dangling-env fix,
    // and the untouched legacy thunk API — all under ASan + LSan.
    let ok = run(&bin, sanitized, &[]);
    let out = stdout(&ok);
    let err = stderr(&ok);
    assert!(
        ok.status.success(),
        "handler ABI happy path failed (sanitized={sanitized})\nstdout={out}\nstderr={err}"
    );
    assert!(out.contains("HANDLER_ABI_OK"), "stdout={out}");
    assert!(
        !err.contains("AddressSanitizer") && !err.contains("LeakSanitizer"),
        "sanitizer reported a problem\nstderr={err}"
    );
    if sanitized {
        assert!(
            !err.contains("detect_leaks is not supported"),
            "stderr={err}"
        );
    }

    // Reentrant replacement during a call must return normally (design-b
    // §5.2/§5.3 temporary-retain rule) and stay ASan/LSan clean.
    let reentrant = run(&bin, sanitized, &["--reentrant-return"]);
    assert!(
        reentrant.status.success(),
        "reentrant replace aborted\nstderr={}",
        stderr(&reentrant)
    );
    assert!(stderr(&reentrant).contains("REENTRANT_OK"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn handler_abi_stale_handles_panic_and_abort() {
    let dir = std::env::temp_dir().join(format!("nexa_ui_handlers_stale_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (bin, sanitized) = build(&dir);

    // (mode, expected diagnostic)
    let cases: &[(&str, &str)] = &[
        (
            "--stale-call",
            "handler call after replace/drop (stale handle)",
        ),
        (
            "--stale-call-after-replace",
            "handler call after replace/drop (stale handle)",
        ),
        (
            "--stale-retain",
            "handler retain after replace/drop (stale handle)",
        ),
        (
            "--stale-drop",
            "handler drop after replace/drop (stale handle)",
        ),
        (
            "--stale-replace-old",
            "handler replace (old) after replace/drop (stale handle)",
        ),
        (
            "--stale-replace-new",
            "handler replace (new) after replace/drop (stale handle)",
        ),
        (
            "--null-handle",
            "handler call after replace/drop (stale handle)",
        ),
        (
            "--bad-handle",
            "handler call after replace/drop (stale handle)",
        ),
        ("--null-adapter", "ui handler adapter must not be null"),
        (
            "--null-env",
            "ui handler new with a null environment and a nonzero size",
        ),
    ];

    for (mode, needle) in cases {
        let out = run(&bin, sanitized, &[mode]);
        let err = stderr(&out);
        assert!(
            !out.status.success(),
            "{mode} unexpectedly succeeded: {err}"
        );
        assert!(
            err.contains(needle),
            "{mode}: expected {needle:?} in stderr, got {err}"
        );
        // A detected stale handle is a panic + abort, never a memory error.
        assert!(
            !err.contains("AddressSanitizer") && !err.contains("SEGV"),
            "{mode}: stale handle produced a memory error\nstderr={err}"
        );
    }

    // Calling a handle that a reentrant replacement made stale is detected
    // after that replacement itself completed safely.
    let after = run(&bin, sanitized, &["--stale-after-reentrant"]);
    let err = stderr(&after);
    assert!(!after.status.success(), "stale-after-reentrant succeeded");
    assert!(err.contains("REENTRANT_OK"), "stderr={err}");
    assert!(
        err.contains("handler call after replace/drop (stale handle)"),
        "stderr={err}"
    );
    assert!(!err.contains("AddressSanitizer"), "stderr={err}");

    // §14.1: on stale rejection the runtime drops the runtime-owned event
    // payload (type-specific glue) before panicking, and never invokes the
    // adapter.
    let ev = run(&bin, sanitized, &["--stale-call-with-drop"]);
    let ev_err = stderr(&ev);
    assert!(!ev.status.success(), "stale-call-with-drop succeeded");
    assert_eq!(
        ev_err.matches("EVENT_DROPPED").count(),
        1,
        "stale dispatch must drop the event exactly once before aborting\nstderr={ev_err}"
    );
    let dropped_at = ev_err.find("EVENT_DROPPED").expect("one event drop marker");
    let panic_at = ev_err
        .find("handler call after replace/drop (stale handle)")
        .expect("stale-handle panic diagnostic");
    assert!(
        dropped_at < panic_at,
        "the event drop must precede the stale-handle panic\nstderr={ev_err}"
    );
    assert!(
        !ev_err.contains("ADAPTER_INVOKED") && !stdout(&ev).contains("ADAPTER_INVOKED"),
        "the adapter ran for a stale handle\nstderr={ev_err}"
    );
    assert!(
        ev_err.contains("handler call after replace/drop (stale handle)"),
        "stderr={ev_err}"
    );
    let _ = fs::remove_dir_all(&dir);
}
