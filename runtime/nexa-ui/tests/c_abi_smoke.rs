//! C ABI smoke test for `runtime/nexa-ui` (Phase 09 sub-task 2).
//!
//! Compiles the embedded runtime sources (`nxr_core.c` + `nxr_ui.c`)
//! together with the C driver `test_nxr_ui.c` under the same warning
//! profile generated code uses (`-Wall -Wextra -Werror`), runs it, and
//! asserts on the dumped tree — proving the builtins are callable from C
//! and produce the inspectable output tests depend on.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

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

#[test]
fn c_abi_builtins_build_and_dump_tree() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let core = manifest.join("../nxr-core");
    let dir = std::env::temp_dir().join(format!("nexa_ui_smoke_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("nxr_ui_smoke");

    let compile = Command::new(find_cc())
        .arg("-std=c11")
        .args(["-Wall", "-Wextra", "-Werror", "-Wno-unused-function"])
        .arg(format!("-I{}", core.display()))
        .arg(format!("-I{}", manifest.display()))
        // Single translation unit, exactly like generated code (the runtime
        // sources rely on `NXR_API = static` internal linkage).
        .arg(manifest.join("tests/smoke_embedded.c"))
        .arg("-o")
        .arg(&bin)
        .status()
        .expect("failed to spawn cc");
    assert!(compile.success(), "C ABI smoke test must compile clean");

    let run = Command::new(&bin)
        .output()
        .expect("failed to run smoke binary");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "smoke binary failed\nstdout={stdout}\nstderr={stderr}"
    );
    assert!(stdout.contains("C_ABI_OK"), "stdout={stdout}");
    // The dumped tree is the observable output asserted by tests.
    assert!(stdout.contains("Column(gap: 4)"), "stdout={stdout}");
    assert!(stdout.contains("  Text(text: \"hi\")"), "stdout={stdout}");
    assert!(
        stdout.contains("  Button(label: \"go\", on_click: <handler#1>)"),
        "stdout={stdout}"
    );

    // A same-slot write from a with adapter is a forbidden reentrant
    // mutation.  Run it in a separate process because the contract is an
    // abort, not a recoverable Rust/C error.
    let reentrant = Command::new(&bin)
        .arg("--reentrant-write")
        .output()
        .expect("failed to run reentrant-write smoke binary");
    assert!(
        !reentrant.status.success(),
        "same-slot write unexpectedly succeeded"
    );
    assert!(
        String::from_utf8_lossy(&reentrant.stderr).contains("reentrant ui state write during with"),
        "unexpected reentrancy diagnostic: {}",
        String::from_utf8_lossy(&reentrant.stderr)
    );

    let nested = Command::new(&bin).arg("--nested-update").output().unwrap();
    assert!(!nested.status.success());
    assert!(
        String::from_utf8_lossy(&nested.stderr).contains("reentrant ui state access during update")
    );

    let dropping = Command::new(&bin).arg("--reentrant-drop").output().unwrap();
    assert!(
        !dropping.status.success(),
        "same-slot access during drop unexpectedly succeeded"
    );
    assert!(
        String::from_utf8_lossy(&dropping.stderr).contains("reentrant ui state access during drop")
    );

    let during_render = Command::new(&bin)
        .arg("--write-during-render")
        .output()
        .expect("failed to run write-during-render smoke binary");
    assert!(
        !during_render.status.success(),
        "a user state write during render unexpectedly succeeded"
    );
    assert!(
        String::from_utf8_lossy(&during_render.stderr).contains("state written during render"),
        "unexpected render-write diagnostic: {}",
        String::from_utf8_lossy(&during_render.stderr)
    );

    for argument in ["--drop-write-during-render", "--update-during-render"] {
        let rejected = Command::new(&bin)
            .arg(argument)
            .output()
            .unwrap_or_else(|error| panic!("failed to run {argument}: {error}"));
        assert!(
            !rejected.status.success(),
            "{argument} unexpectedly succeeded"
        );
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains("state written during render"),
            "unexpected diagnostic for {argument}: {}",
            String::from_utf8_lossy(&rejected.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

/// The Rust mirror and the C surface agree on key hashing (both implement
/// the scheme documented in `nxr_ui.h`), so fixtures written for one
/// surface stay valid for the other.
#[test]
fn rust_mirror_matches_c_key_values() {
    use nexa_ui::Key;

    // `nx_ui_key_index(0) == (0+1) * 2654435761` in the C driver.
    assert_eq!(Key::index(0).raw(), 2_654_435_761);
    // `nx_ui_key_none() == 0`, never produced by the constructors.
    assert_eq!(Key::none().raw(), 0);
    assert_ne!(Key::index(0).raw(), 0);
    assert_ne!(Key::from_str("abc").raw(), Key::from_str("abd").raw());
}
