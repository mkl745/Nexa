//! P0.1 regressions for borrowed and consuming non-Copy enum matches.
//!
//! These fixtures exercise the builtin `Option` and `Result` instantiations
//! directly, so they remain independent of the temporary user-enum codegen
//! gate. Generated C runs with ASan, UBSan, and LSan enabled; `Probe::drop`
//! writes one marker per destructor call for an exact-drop assertion.
//!
//! Phase 13A (13A-impl-1, ADR-0047) extended this matrix with nested and
//! remainder shapes. The added cases are evidence-only: they lock in the
//! bounded ADR-0034 contract and exercise no new compiler behavior.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenBackend, CodegenOptions, OverflowMode, Sanitizer,
};
use nexa_codegen_c::C11Backend;
use nexa_diag::Diagnostics;
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{OptLevel, VerifiedMir, compile_hir_to_verified_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Compiled {
    verified: VerifiedMir,
    sources: SourceMap,
    options: CodegenOptions,
}

fn compile_source(source: &str, output: PathBuf, opt_level: OptLevel) -> Compiled {
    let mut sources = SourceMap::new();
    let file = sources.add_file("enum_match_ownership.nx", source.to_string());
    let parsed = parse(file, source, Surface::Mixed);
    assert!(!parsed.diagnostics.has_errors(), "{:?}", parsed.diagnostics);
    let analysis = analyze_full(
        vec![SourceUnit {
            file,
            module_path: Vec::new(),
            program: parsed.program,
        }],
        &mut sources,
        Surface::Mixed,
    );
    assert!(
        !analysis.diagnostics.has_errors(),
        "sema failed:\n{}",
        analysis
            .diagnostics
            .as_slice()
            .iter()
            .map(|diagnostic| diagnostic.render(&sources))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let (hir, hir_diagnostics) = lower_to_hir(&analysis);
    assert!(!hir_diagnostics.has_errors(), "{:?}", hir_diagnostics);
    let hir_diagnostics = verify_hir(&hir);
    assert!(!hir_diagnostics.has_errors(), "{:?}", hir_diagnostics);
    let (verified, stats) = compile_hir_to_verified_mir(&hir, opt_level)
        .expect("MIR verification failed for enum ownership fixture");
    let mut options = CodegenOptions::for_host(output, BuildProfile::Debug);
    options.artifact_kind = ArtifactKind::Executable;
    options.opt_level = opt_level;
    options.overflow = OverflowMode::Checked;
    options.sanitizers = vec![Sanitizer::Address, Sanitizer::Undefined];
    options.opt_stats = stats;
    Compiled {
        verified,
        sources,
        options,
    }
}

fn analyze_source(source: &str) -> (Diagnostics, SourceMap) {
    let mut sources = SourceMap::new();
    let file = sources.add_file("enum_match_ownership_negative.nx", source.to_string());
    let parsed = parse(file, source, Surface::Mixed);
    assert!(!parsed.diagnostics.has_errors(), "{:?}", parsed.diagnostics);
    let analysis = analyze_full(
        vec![SourceUnit {
            file,
            module_path: Vec::new(),
            program: parsed.program,
        }],
        &mut sources,
        Surface::Mixed,
    );
    (analysis.diagnostics, sources)
}

const OWNERSHIP_MATRIX: &str = r#"
use std::console::write;

struct Holder { name: String, rest: String }
struct Probe { id: I32 }

impl Drop for Probe {
    fn drop(mut self) -> () {
        let ignored = write("D")
    }
}

fn borrow_option_string(borrow value: Option<String>) -> () {
    match value {
        Some(payload) => { let view: borrow String = payload; },
        None => (),
    }
}

fn borrow_result_string(borrow value: Result<String, I32>) -> () {
    match value {
        Ok(payload) => { let view: borrow String = payload; },
        Err(code) => { let copy: I32 = code; },
    }
}

fn consume_guarded_string(take value: Option<String>, take accept: Bool) -> () {
    match value {
        Some(payload) if accept => { let owned: String = payload; },
        Some(payload) => { let owned: String = payload; },
        None => (),
    }
}

fn drop_wildcard_string(take value: Option<String>) -> () {
    match value {
        Some(_) => (),
        None => (),
    }
}

fn consume_result_string(take value: Result<String, I32>) -> () {
    match value {
        Ok(payload) => { let owned: String = payload; },
        Err(_) => (),
    }
}

fn partial_tuple(take value: Option<(String, String)>) -> () {
    match value {
        Some((head, _)) => { let owned: String = head; },
        None => (),
    }
}

fn partial_struct(take value: Option<Holder>) -> () {
    match value {
        Some(Holder { name }) => { let owned: String = name; },
        Some(_) => (),
        None => (),
    }
}

fn nested_option(take value: Option<Option<String>>) -> () {
    match value {
        Some(Some(payload)) => { let owned: String = payload; },
        Some(_) => (),
        None => (),
    }
}

fn copy_option(take value: Option<I32>) -> I32 {
    match value {
        Some(number) => number,
        None => 0,
    }
}

fn borrow_option_probe(borrow value: Option<Probe>) -> () {
    match value {
        Some(payload) => { let view: borrow Probe = payload; },
        None => (),
    }
}

fn borrow_result_probe(borrow value: Result<Probe, I32>) -> () {
    match value {
        Ok(payload) => { let view: borrow Probe = payload; },
        Err(code) => { let copy: I32 = code; },
    }
}

fn consume_guarded_probe(take value: Option<Probe>, take accept: Bool) -> () {
    match value {
        Some(payload) if accept => { let owned: Probe = payload; },
        Some(payload) => { let owned: Probe = payload; },
        None => (),
    }
}

fn drop_wildcard_probe(take value: Option<Probe>) -> () {
    match value {
        Some(_) => (),
        None => (),
    }
}

fn consume_result_probe(take value: Result<Probe, I32>) -> () {
    match value {
        Ok(payload) => { let owned: Probe = payload; },
        Err(_) => (),
    }
}

fn main() -> () {
    let borrowed_option: Option<String> = Some(String::from("borrow-option"))
    borrow_option_string(borrowed_option)
    let borrowed_result: Result<String, I32> = Ok(String::from("borrow-result"))
    borrow_result_string(borrowed_result)
    let guarded_false: Option<String> = Some(String::from("guard-false"))
    consume_guarded_string(guarded_false, false)
    let guarded_true: Option<String> = Some(String::from("guard-true"))
    consume_guarded_string(guarded_true, true)
    let wildcard: Option<String> = Some(String::from("wildcard"))
    drop_wildcard_string(wildcard)
    let result_ok: Result<String, I32> = Ok(String::from("result-ok"))
    consume_result_string(result_ok)
    let result_err: Result<String, I32> = Err(17)
    consume_result_string(result_err)

    let tuple: Option<(String, String)> = Some((String::from("tuple-head"), String::from("tuple-tail")))
    partial_tuple(tuple)
    let record: Option<Holder> = Some(Holder { name: String::from("record-name"), rest: String::from("record-rest") })
    partial_struct(record)
    let nested_some: Option<Option<String>> = Some(Some(String::from("nested-some")))
    nested_option(nested_some)
    let nested_none: Option<Option<String>> = Some(None)
    nested_option(nested_none)
    let copy: I32 = copy_option(Some(4))
    let empty_copy: I32 = copy_option(None)

    let borrowed_probe_option: Option<Probe> = Some(Probe { id: 1 })
    borrow_option_probe(borrowed_probe_option)
    let borrowed_probe_result: Result<Probe, I32> = Ok(Probe { id: 2 })
    borrow_result_probe(borrowed_probe_result)
    let probe_guard_false: Option<Probe> = Some(Probe { id: 3 })
    consume_guarded_probe(probe_guard_false, false)
    let probe_guard_true: Option<Probe> = Some(Probe { id: 4 })
    consume_guarded_probe(probe_guard_true, true)
    let probe_wildcard: Option<Probe> = Some(Probe { id: 5 })
    drop_wildcard_probe(probe_wildcard)
    let probe_result_ok: Result<Probe, I32> = Ok(Probe { id: 6 })
    consume_result_probe(probe_result_ok)
    let probe_result_err: Result<Probe, I32> = Err(23)
    consume_result_probe(probe_result_err)
}
"#;

/// Shared harness for the Phase 13A (ADR-0047) evidence fixtures: compile at
/// O0 and O2, link and run under ASan/UBSan with the leak detector enabled,
/// and require an exact `Probe::drop` marker sequence on stdout.
fn run_extended_matrix_case(source: &str, expected_stdout: &str, label: &str) {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "nexa_enum_match_ext_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("create sanitizer fixture directory");
    for (opt_label, opt_level) in [("o0", OptLevel::O0), ("o2", OptLevel::O2)] {
        let output = directory.join(format!("enum_match_ext_{opt_label}"));
        let compiled = compile_source(source, output.clone(), opt_level);
        C11Backend
            .emit_and_link(&compiled.verified, &compiled.sources, &compiled.options)
            .unwrap_or_else(|error| {
                panic!("sanitized {opt_label} {label} fixture must compile and link: {error:?}")
            });
        let run = Command::new(&output)
            .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
            .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
            .output()
            .unwrap_or_else(|error| panic!("run sanitized {opt_label} {label} fixture: {error}"));
        let stdout = String::from_utf8_lossy(&run.stdout);
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            run.status.success(),
            "sanitized {opt_label} {label} fixture failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert_eq!(
            stdout, expected_stdout,
            "{label} must account for every Probe exactly once at {opt_label}"
        );
    }
    let _ = fs::remove_dir_all(&directory);
}

const NESTED_ENUM_MATRIX: &str = r#"
use std::console::write;

struct Probe { id: I32 }

impl Drop for Probe {
    fn drop(mut self) -> () {
        let ignored = write("D")
    }
}

fn nested_ok_binding(take value: Option<Result<Probe, I32>>) -> () {
    match value {
        Some(Ok(p)) => { let owned: Probe = p; },
        Some(_) => (),
        None => (),
    }
}

fn nested_inner_wildcard(take value: Option<Result<Probe, I32>>) -> () {
    match value {
        Some(Ok(_)) => (),
        Some(_) => (),
        None => (),
    }
}

fn nested_outer_wildcard(take value: Option<Result<Probe, I32>>) -> () {
    match value {
        Some(_) => (),
        None => (),
    }
}

fn main() -> () {
    let binding: Option<Result<Probe, I32>> = Some(Ok(Probe { id: 11 }))
    nested_ok_binding(binding)
    let wildcard_inner: Option<Result<Probe, I32>> = Some(Ok(Probe { id: 12 }))
    nested_inner_wildcard(wildcard_inner)
    let wildcard_inner_err: Option<Result<Probe, I32>> = Some(Err(7))
    nested_inner_wildcard(wildcard_inner_err)
    let wildcard_outer: Option<Result<Probe, I32>> = Some(Ok(Probe { id: 13 }))
    nested_outer_wildcard(wildcard_outer)
    let wildcard_outer_err: Option<Result<Probe, I32>> = Some(Err(9))
    nested_outer_wildcard(wildcard_outer_err)
}
"#;

#[test]
fn nested_enum_remainders_drop_exactly_once_at_o0_and_o2() {
    run_extended_matrix_case(
        NESTED_ENUM_MATRIX,
        "DDD",
        "nested enum-in-enum remainder matrix",
    );
}

const TWO_LEVEL_RESULT_OPTION_MATRIX: &str = r#"
use std::console::write;

struct Probe { id: I32 }

impl Drop for Probe {
    fn drop(mut self) -> () {
        let ignored = write("D")
    }
}

fn two_level_ok_binding(take value: Result<Option<Probe>, I32>) -> () {
    match value {
        Ok(Some(p)) => { let owned: Probe = p; },
        Ok(_) => (),
        Err(_) => (),
    }
}

fn two_level_wildcard(take value: Result<Option<Probe>, I32>) -> () {
    match value {
        Ok(Some(_)) => (),
        Ok(_) => (),
        Err(_) => (),
    }
}

fn main() -> () {
    let bound: Result<Option<Probe>, I32> = Ok(Some(Probe { id: 21 }))
    two_level_ok_binding(bound)
    let wildcarded: Result<Option<Probe>, I32> = Ok(Some(Probe { id: 22 }))
    two_level_wildcard(wildcarded)
    let wildcard_err: Result<Option<Probe>, I32> = Err(31)
    two_level_wildcard(wildcard_err)
    let empty: Result<Option<Probe>, I32> = Ok(None)
    two_level_ok_binding(empty)
}
"#;

#[test]
fn two_level_result_option_match_drops_exactly_once_at_o0_and_o2() {
    run_extended_matrix_case(
        TWO_LEVEL_RESULT_OPTION_MATRIX,
        "DD",
        "combined Result<Option<Probe>> two-level matrix",
    );
}

const WILDCARD_CUSTOM_DROP_MATRIX: &str = r#"
use std::console::write;

struct Probe { id: I32 }
struct HolderD { probe: Probe, tag: I32 }

impl Drop for Probe {
    fn drop(mut self) -> () {
        let ignored = write("D")
    }
}

fn nested_struct_wildcard(take value: Option<Result<HolderD, I32>>) -> () {
    match value {
        Some(Ok(_)) => (),
        Some(_) => (),
        None => (),
    }
}

fn outer_struct_wildcard(take value: Option<HolderD>) -> () {
    match value {
        Some(_) => (),
        None => (),
    }
}

fn main() -> () {
    let nested: Option<Result<HolderD, I32>> = Some(Ok(HolderD { probe: Probe { id: 31 }, tag: 1 }))
    nested_struct_wildcard(nested)
    let outer: Option<HolderD> = Some(HolderD { probe: Probe { id: 32 }, tag: 2 })
    outer_struct_wildcard(outer)
    let nested_err: Option<Result<HolderD, I32>> = Some(Err(41))
    nested_struct_wildcard(nested_err)
}
"#;

#[test]
fn wildcard_remainder_custom_drop_field_drops_exactly_once_at_o0_and_o2() {
    run_extended_matrix_case(
        WILDCARD_CUSTOM_DROP_MATRIX,
        "DD",
        "wildcard remainder with a custom-Drop field",
    );
}

const NESTED_GUARD_MATRIX: &str = r#"
use std::console::write;

struct Probe { id: I32 }

impl Drop for Probe {
    fn drop(mut self) -> () {
        let ignored = write("D")
    }
}

fn nested_guard_failure(take value: Option<Option<Probe>>, take accept: Bool) -> () {
    match value {
        Some(Some(p)) if accept => { let owned: Probe = p; },
        Some(Some(p)) => { let owned: Probe = p; },
        Some(_) => (),
        None => (),
    }
}

fn main() -> () {
    let rejected: Option<Option<Probe>> = Some(Some(Probe { id: 41 }))
    nested_guard_failure(rejected, false)
    let accepted: Option<Option<Probe>> = Some(Some(Probe { id: 42 }))
    nested_guard_failure(accepted, true)
}
"#;

#[test]
fn nested_guard_failure_preserves_scrutinee_at_o0_and_o2() {
    run_extended_matrix_case(
        NESTED_GUARD_MATRIX,
        "DD",
        "nested guard failure/scrutinee preservation matrix",
    );
}

const BORROWED_DERIVED_VIEW_MATRIX: &str = r#"
fn used_in_arm(borrow value: Option<String>) -> () {
    match value {
        Some(payload) => { let view: borrow String = payload; let again: borrow String = view; },
        None => (),
    }
}

fn borrowed_scrutinee_two_matches(borrow value: Option<String>) -> I32 {
    match value {
        Some(payload) => { let view: borrow String = payload; },
        None => (),
    }
    match value {
        Some(_) => 1,
        None => 0,
    }
}

fn main() -> () {
    let borrowed: Option<String> = Some(String::from("borrow-me"))
    used_in_arm(borrowed)
    let twice: I32 = borrowed_scrutinee_two_matches(borrowed)
}
"#;

#[test]
fn borrowed_derived_view_uses_and_scrutinee_reusable_at_o0_and_o2() {
    run_extended_matrix_case(
        BORROWED_DERIVED_VIEW_MATRIX,
        "",
        "borrowed derived view and scrutinee reuse matrix",
    );
}

#[test]
fn option_result_match_matrix_is_sanitizer_clean_with_exact_drops() {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "nexa_enum_match_ownership_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("create sanitizer fixture directory");
    for (label, opt_level) in [("o0", OptLevel::O0), ("o2", OptLevel::O2)] {
        let output = directory.join(format!("enum_match_ownership_{label}"));
        let compiled = compile_source(OWNERSHIP_MATRIX, output.clone(), opt_level);
        C11Backend
            .emit_and_link(&compiled.verified, &compiled.sources, &compiled.options)
            .unwrap_or_else(|error| {
                panic!("sanitized {label} Option/Result fixture must compile and link: {error:?}")
            });

        let run = Command::new(&output)
            .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
            .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
            .output()
            .unwrap_or_else(|error| panic!("run sanitized {label} enum match fixture: {error}"));
        let stdout = String::from_utf8_lossy(&run.stdout);
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            run.status.success(),
            "sanitized {label} enum match fixture failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert_eq!(
            stdout, "DDDDDD",
            "each of the six initialized Probe payloads must run Drop exactly once at {label}"
        );
    }
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn borrowed_enum_payload_cannot_be_materialized_as_owned_string() {
    let source = r#"
fn explicit_owned(borrow value: Option<String>) -> () {
    match value {
        Some(payload) => { let owned: String = payload; },
        None => (),
    }
}
fn main() -> () {}
"#;
    let (diagnostics, sources) = analyze_source(source);
    assert!(
        diagnostics
            .as_slice()
            .iter()
            .any(|diagnostic| diagnostic.code == "E0201"),
        "expected an ownership type mismatch, got:\n{}",
        diagnostics
            .as_slice()
            .iter()
            .map(|diagnostic| diagnostic.render(&sources))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn borrowed_enum_payload_cannot_escape_as_owned_return_value() {
    let source = r#"
fn return_owned(borrow value: Option<String>) -> String {
    match value {
        Some(payload) => payload,
        None => String::from("empty"),
    }
}
fn main() -> () {}
"#;
    let (diagnostics, sources) = analyze_source(source);
    assert!(
        diagnostics
            .as_slice()
            .iter()
            .any(|diagnostic| diagnostic.code == "E0201"),
        "expected an ownership type mismatch, got:\n{}",
        diagnostics
            .as_slice()
            .iter()
            .map(|diagnostic| diagnostic.render(&sources))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
