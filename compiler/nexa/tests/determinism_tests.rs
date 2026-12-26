//! NFR-COR-03 (deterministic output) regression tests — Phase 12C.
//!
//! `docs/specification/NON_FUNCTIONAL_REQUIREMENTS.md` NFR-COR-03 requires that
//! identical sources, lockfile, compiler version, target, flags and
//! `SOURCE_DATE_EPOCH` produce **byte-for-byte identical** emitted outputs, with
//! no hash-map iteration order, wall-clock timestamp, or build-path leakage.
//!
//! These tests execute the real `nexa` binary twice per case from *different
//! working directories*, writing to *different output directories*, with the
//! build cache bypassed (`--no-cache`) so the second run cannot be satisfied by
//! a cached copy. Every compiler-emitted surface is compared byte for byte:
//! lexer tokens, the parsed AST, HIR, MIR, C11, and generated NIDL bindings.
//!
//! Scope note (honest): the *linked artifact* bytes are not compared here —
//! that depends on the host C toolchain and is covered by the same-host
//! two-build hash comparison in `.github/workflows/release-gates.yml`. This
//! test covers everything the compiler itself emits.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn nexa_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_nexa"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn tmp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("nexa_det_{tag}_{}_{}", std::process::id(), n));
    fs::create_dir_all(&d).unwrap();
    d
}

/// Runs `nexa` in `cwd` with a fixed `SOURCE_DATE_EPOCH`, per NFR-COR-03.
fn run(cwd: &Path, args: &[&str]) -> Output {
    let out = Command::new(nexa_bin())
        .args(args)
        .current_dir(cwd)
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .expect("failed to run nexa");
    assert!(
        out.status.success(),
        "nexa {args:?} failed (cwd {}): {}{}",
        cwd.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// One reproducible-build case: a source file that must emit identical bytes.
struct Case {
    name: &'static str,
    /// Path relative to the repository root.
    source: &'static str,
    /// Textual emits supported for this source (`--emit` values).
    emits: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case {
        name: "hello",
        source: "examples/native/01_hello.nx",
        emits: &["hir", "mir", "c"],
    },
    Case {
        name: "structs_enums_generics",
        source: "examples/native/03_structs_enums_generics.nx",
        emits: &["hir", "mir", "c"],
    },
    Case {
        name: "ownership_and_cleanup",
        source: "examples/native/05_ownership_and_cleanup.nx",
        emits: &["hir", "mir", "c"],
    },
];

fn assert_no_build_path_leak(what: &str, bytes: &[u8], forbidden: &[&Path]) {
    let text = String::from_utf8_lossy(bytes);
    for p in forbidden {
        let needle = p.display().to_string();
        assert!(
            !text.contains(&needle),
            "NFR-COR-03: {what} leaked build path `{needle}`"
        );
    }
}

#[test]
fn emitted_surfaces_are_byte_identical_across_runs_and_directories() {
    let root = repo_root();
    // Different working directory per run: nothing in the output may depend on
    // CWD, and the output directory must not be embedded either.
    let cwd_a = tmp_dir("cwd_a");
    let cwd_b = tmp_dir("cwd_b");
    let out_a = tmp_dir("out_a");
    let out_b = tmp_dir("out_b");

    for case in CASES {
        let source = root.join(case.source);
        assert!(
            source.is_file(),
            "missing example source {}",
            source.display()
        );
        let src = source.to_str().unwrap();

        // Lexer tokens and parsed AST (stdout surfaces).
        for cmd in ["tokens", "parse"] {
            let a = run(&cwd_a, &[cmd, src]);
            let b = run(&cwd_b, &[cmd, src]);
            assert!(
                !a.stdout.is_empty(),
                "`nexa {cmd}` produced no output for {}",
                case.source
            );
            assert_eq!(
                a.stdout, b.stdout,
                "NFR-COR-03: `nexa {cmd}` output differs between runs for {}",
                case.source
            );
            assert_no_build_path_leak(cmd, &a.stdout, &[&cwd_a, &cwd_b, &out_a, &out_b]);
        }

        // Textual emits: HIR, MIR, C11.
        for kind in case.emits {
            let path_a = out_a.join(format!("{}.{kind}", case.name));
            let path_b = out_b.join(format!("{}.{kind}", case.name));
            run(
                &cwd_a,
                &[
                    "build",
                    "--no-cache",
                    "--source-date-epoch",
                    "0",
                    "--emit",
                    kind,
                    "-o",
                    path_a.to_str().unwrap(),
                    src,
                ],
            );
            run(
                &cwd_b,
                &[
                    "build",
                    "--no-cache",
                    "--source-date-epoch",
                    "0",
                    "--emit",
                    kind,
                    "-o",
                    path_b.to_str().unwrap(),
                    src,
                ],
            );
            let a = fs::read(&path_a).expect("emit output A");
            let b = fs::read(&path_b).expect("emit output B");
            assert!(!a.is_empty(), "empty `--emit {kind}` output");
            assert_eq!(
                a, b,
                "NFR-COR-03: `--emit {kind}` output differs between runs for {}",
                case.source
            );
            assert_eq!(
                a.len(),
                b.len(),
                "NFR-COR-03: `--emit {kind}` length differs for {}",
                case.source
            );
            assert_no_build_path_leak(
                &format!("--emit {kind}"),
                &a,
                &[&cwd_a, &cwd_b, &out_a, &out_b],
            );
        }
    }
}

/// Collects every file under `dir` as `(relative path, bytes)`, sorted.
fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d).expect("read_dir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let rel = path
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                files.push((rel, fs::read(&path).expect("read file")));
            }
        }
    }
    files.sort();
    files
}

#[test]
fn nidl_generation_is_byte_identical_across_runs_and_directories() {
    let root = repo_root();
    let nidl = root.join("examples/interop/mathkit/mathkit.nidl");
    assert!(nidl.is_file(), "missing NIDL contract {}", nidl.display());

    let gen_a = tmp_dir("nidl_a");
    let gen_b = tmp_dir("nidl_b");
    run(
        &gen_a,
        &["nidl", "gen", nidl.to_str().unwrap(), "--out", "."],
    );
    run(
        &gen_b,
        &["nidl", "gen", nidl.to_str().unwrap(), "--out", "."],
    );

    let a = tree(&gen_a);
    let b = tree(&gen_b);
    assert!(!a.is_empty(), "NIDL generation produced no files");
    assert_eq!(
        a.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(),
        b.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(),
        "NFR-COR-03: generated NIDL file set differs between runs"
    );
    for ((name, bytes_a), (_, bytes_b)) in a.iter().zip(b.iter()) {
        assert_eq!(
            bytes_a, bytes_b,
            "NFR-COR-03: generated NIDL file `{name}` differs between runs"
        );
        assert_no_build_path_leak(name, bytes_a, &[&gen_a, &gen_b]);
    }
}
