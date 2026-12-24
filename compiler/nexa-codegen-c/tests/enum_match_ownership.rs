//! P0.1 regressions for borrowed and consuming non-Copy enum matches.
//!
//! These fixtures exercise the builtin `Option` and `Result` instantiations
//! directly, so they remain independent of the temporary user-enum codegen
//! gate. Generated C runs with ASan, UBSan, and LSan enabled; `Probe::drop`
//! writes one marker per destructor call for an exact-drop assertion.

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
