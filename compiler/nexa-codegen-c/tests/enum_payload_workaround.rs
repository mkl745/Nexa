use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenBackend, CodegenOptions, OverflowMode, Sanitizer,
};
use nexa_codegen_c::{C11Backend, emit_c11};
use nexa_diag::Diagnostics;
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{OptLevel, VerifiedMir, compile_hir_to_verified_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Compilation {
    verified: VerifiedMir,
    sources: SourceMap,
    options: CodegenOptions,
}

fn compile(source: &str, output: PathBuf) -> Compilation {
    compile_at(source, output, OptLevel::O0)
}

fn compile_at(source: &str, output: PathBuf, opt_level: OptLevel) -> Compilation {
    let mut sources = SourceMap::new();
    let file = sources.add_file(
        PathBuf::from("enum_payload_workaround.nx"),
        source.to_string(),
    );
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
        "sema failed: {}",
        analysis
            .diagnostics
            .as_slice()
            .iter()
            .map(|d| d.render(&sources))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let (hir, hir_diagnostics) = lower_to_hir(&analysis);
    assert!(!hir_diagnostics.has_errors(), "{:?}", hir_diagnostics);
    let hir_verification = verify_hir(&hir);
    assert!(!hir_verification.has_errors(), "{:?}", hir_verification);
    let (verified, stats) = compile_hir_to_verified_mir(&hir, opt_level)
        .expect("MIR verification failed for enum payload fixture");
    let mut options = CodegenOptions::for_host(output, BuildProfile::Debug);
    options.artifact_kind = ArtifactKind::Object;
    options.opt_level = opt_level;
    options.overflow = OverflowMode::Checked;
    options.opt_stats = stats;
    Compilation {
        verified,
        sources,
        options,
    }
}

fn emit(source: &str) -> Result<(String, Vec<String>), Diagnostics> {
    let compilation = compile(
        source,
        std::env::temp_dir().join("nexa_enum_payload_workaround_unused.o"),
    );
    emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
}

const NONCOPY_ENUM_MATRIX: &str = r#"
use std::collections::Vec;
use std::console::write;

struct Probe { id: I32 }
struct Bundle { title: String, rest: Probe }

impl Drop for Probe {
    fn drop(mut self) -> () {
        let ignored = write("D")
    }
}

enum Payload {
    Empty,
    Number(I32),
    Text(String, Probe),
    Bundle(Bundle),
    One(Probe),
    Numbers(Vec<I32>),
}
enum Maybe<T> { None, Some(T) }

fn observe_payload(borrow value: Payload) -> () {
    match value {
        Payload::Text(title, probe) => {
            let title_view: borrow String = title;
            let probe_view: borrow Probe = probe;
        },
        Payload::Bundle(bundle) => { let view: borrow Bundle = bundle; },
        Payload::One(probe) => { let view: borrow Probe = probe; },
        _ => (),
    }
}

fn consume_text(take value: Payload, take accept: Bool) -> () {
    match value {
        Payload::Text(title, _) if accept => { let owned: String = title; },
        Payload::Text(title, _) => { let owned: String = title; },
        _ => (),
    }
}

fn consume_bundle(take value: Payload) -> () {
    match value {
        Payload::Bundle(Bundle { title }) => { let owned: String = title; },
        _ => (),
    }
}

fn consume_generic(take value: Maybe<Bundle>) -> () {
    match value {
        Maybe::Some(Bundle { title }) => { let owned: String = title; },
        Maybe::Some(_) => (),
        Maybe::None => (),
    }
}

fn consume_vec(take value: Payload) -> () {
    match value {
        Payload::Numbers(numbers) => { let owned: Vec<I32> = numbers; },
        _ => (),
    }
}

fn copy_payload(take value: Payload) -> I32 {
    match value {
        Payload::Number(number) => number,
        _ => 0,
    }
}

fn drop_wildcard(take value: Payload) -> () {
    match value {
        Payload::One(_) => (),
        _ => (),
    }
}

fn main() -> () {
    let borrowed: Payload = Payload::Text(String::from("borrowed"), Probe { id: 1 })
    observe_payload(borrowed)

    let guarded_false: Payload = Payload::Text(String::from("guard-false"), Probe { id: 2 })
    consume_text(guarded_false, false)
    let guarded_true: Payload = Payload::Text(String::from("guard-true"), Probe { id: 3 })
    consume_text(guarded_true, true)

    let record: Payload = Payload::Bundle(Bundle { title: String::from("record"), rest: Probe { id: 4 } })
    consume_bundle(record)
    let generic: Maybe<Bundle> = Maybe::Some(Bundle { title: String::from("generic"), rest: Probe { id: 5 } })
    consume_generic(generic)

    let mut numbers: Vec<I32> = Vec::new()
    numbers.push(11)
    numbers.push(12)
    let vector: Payload = Payload::Numbers(numbers)
    consume_vec(vector)
    let copied: I32 = copy_payload(Payload::Number(42))
    let empty_copy: I32 = copy_payload(Payload::Empty)

    let wildcard: Payload = Payload::One(Probe { id: 6 })
    drop_wildcard(wildcard)
}
"#;

#[test]
fn non_copy_user_enum_payloads_match_and_drop_exactly_once() {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "nexa_enum_payload_matrix_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("create enum ownership fixture directory");
    for (label, opt_level) in [("o0", OptLevel::O0), ("o2", OptLevel::O2)] {
        let output = directory.join(format!("enum_payload_{label}"));
        let mut compilation = compile_at(NONCOPY_ENUM_MATRIX, output.clone(), opt_level);
        compilation.options.artifact_kind = ArtifactKind::Executable;
        compilation.options.sanitizers = vec![Sanitizer::Address, Sanitizer::Undefined];
        C11Backend
            .emit_and_link(
                &compilation.verified,
                &compilation.sources,
                &compilation.options,
            )
            .unwrap_or_else(|error| {
                panic!("non-Copy user enum fixture must compile at {label}: {error:?}")
            });
        let run = Command::new(&output)
            .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
            .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
            .output()
            .unwrap_or_else(|error| panic!("run sanitized {label} user enum fixture: {error}"));
        let stdout = String::from_utf8_lossy(&run.stdout);
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            run.status.success(),
            "sanitized {label} user enum fixture failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert_eq!(
            stdout, "DDDDDD",
            "each initialized Probe in the enum matrix must run Drop exactly once at {label}"
        );
    }
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn drop_free_struct_payload_remains_emittable() {
    let source = "\
struct Rect { w: I32, h: I32 }
enum Shape { Point, Square(I32), Box(Rect) }
fn area(s: Shape) -> I32 {
    match s {
        Shape::Point => 0,
        Shape::Square(side) => side * side,
        Shape::Box(r) => r.w * r.h,
    }
}
fn main() -> () {
    let s = Shape::Box(Rect { w: 7, h: 6 })
    let n = area(s)
}
";
    emit(source).expect("drop-free scalar aggregates must remain supported");
}

#[test]
fn unused_enum_is_not_retained_by_mir() {
    // This is an explicit MIR-boundary test, not a claim that unused source
    // declarations are rejected. The demand-driven MIR probe retains no ADT
    // for this declaration, so a C-emitter-only workaround cannot see it.
    let source = "enum E { A(String) }\nfn main() -> () {}\n";
    emit(source).expect("an unused declaration does not reach the C emitter");
}

#[test]
fn copy_enum_construction_match_return_and_struct_storage_run() {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "nexa_enum_payload_copy_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    let output = directory.join("copy_enum");
    let source = "\
use std::console::{print, IoError};
#[derive(Copy)]
enum Choice { Empty, Number(I32), Pair(I32, I32) }
struct Holder { choice: Choice }
fn choose(take c: Choice) -> I32 {
    match c {
        Choice::Empty => 0,
        Choice::Number(n) => n,
        Choice::Pair(a, b) => a + b,
    }
}
fn identity(take c: Choice) -> Choice { c }
fn main() -> Result<(), IoError> {
    let h = Holder { choice: identity(Choice::Pair(20, 22)) }
    print(choose(h.choice))?
    print(choose(Choice::Number(7)))?
    print(choose(Choice::Empty))?
    Ok(())
}
";
    let mut compilation = compile(source, output.clone());
    compilation.options.artifact_kind = ArtifactKind::Executable;
    compilation.options.sanitizers = vec![Sanitizer::Address, Sanitizer::Undefined];
    C11Backend
        .emit_and_link(
            &compilation.verified,
            &compilation.sources,
            &compilation.options,
        )
        .expect("Copy-only enum must compile and link");
    let run = Command::new(&output)
        .output()
        .expect("run Copy enum fixture");
    assert!(
        run.status.success(),
        "Copy enum fixture failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout), "42\n7\n0\n");
    let _ = fs::remove_dir_all(directory);
}
