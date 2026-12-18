use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenBackend, CodegenOptions, E_CODEGEN, OverflowMode, Sanitizer,
};
use nexa_codegen_c::{C11Backend, emit_c11};
use nexa_diag::{Diagnostics, Stage};
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{OptLevel, VerifiedMir, compile_hir_to_verified_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::{FileId, SourceMap, Span};

const MESSAGE: &str = "enum with non-Copy payload is not yet supported in codegen (Core enum bug; see PHASE_09_9B1D_CLEANUP_REPORT.md); use Copy payloads for now";
static SEQ: AtomicU64 = AtomicU64::new(0);

struct Compilation {
    verified: VerifiedMir,
    sources: SourceMap,
    options: CodegenOptions,
}

fn compile(source: &str, output: PathBuf) -> Compilation {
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
    let (verified, stats) = compile_hir_to_verified_mir(&hir, OptLevel::O0)
        .expect("MIR verification failed for workaround fixture");
    let mut options = CodegenOptions::for_host(output, BuildProfile::Debug);
    options.artifact_kind = ArtifactKind::Object;
    options.opt_level = OptLevel::O0;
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

fn declaration_span(source: &str, declaration: &str) -> Span {
    let start = source.find(declaration).expect("declaration in fixture") as u32;
    Span::new(FileId(0), start, start + declaration.len() as u32)
}

fn assert_rejected_at_declaration(source: &str, declaration: &str) {
    let compilation = compile(
        source,
        std::env::temp_dir().join("nexa_enum_payload_workaround_rejected.o"),
    );
    let diagnostics = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect_err("non-Copy enum payload must be rejected before C emission");
    assert_eq!(
        diagnostics.as_slice().len(),
        1,
        "expected one declaration diagnostic, got {diagnostics:?}"
    );
    let diagnostic = &diagnostics.as_slice()[0];
    assert_eq!(diagnostic.code, E_CODEGEN);
    assert_eq!(diagnostic.stage, Stage::Codegen);
    assert_eq!(diagnostic.message, MESSAGE);
    assert_eq!(
        diagnostic.primary_span,
        Some(declaration_span(source, declaration)),
        "diagnostic must point to the complete enum declaration"
    );
}

#[test]
fn string_payload_is_rejected_at_enum_declaration() {
    let declaration = "enum E { A(String) }";
    let source =
        format!("{declaration}\nfn main() -> () {{\n    let e = E::A(String::from(\"x\"))\n}}\n");
    assert_rejected_at_declaration(&source, declaration);
}

#[test]
fn mixed_copy_and_non_copy_variants_are_rejected_once() {
    let declaration = "enum E { A(I32), B(String) }";
    let source =
        format!("{declaration}\nfn main() -> () {{\n    let e = E::B(String::from(\"x\"))\n}}\n");
    assert_rejected_at_declaration(&source, declaration);
}

#[test]
fn vec_payload_is_rejected_at_enum_declaration() {
    let declaration = "enum E { A(Vec<I32>) }";
    let source = format!(
        "use std::collections::Vec;\n{declaration}\nfn main() -> () {{\n    let e = E::A(Vec::new())\n}}\n"
    );
    assert_rejected_at_declaration(&source, declaration);
}

#[test]
fn transitively_owning_struct_payload_is_rejected() {
    let declaration = "enum E { A(Inner) }";
    let source = format!(
        "struct Inner {{ value: String }}\n{declaration}\nfn main() -> () {{\n    let e = E::A(Inner {{ value: String::from(\"x\") }})\n}}\n"
    );
    assert_rejected_at_declaration(&source, declaration);
}

#[test]
fn generic_enum_is_reported_once_per_declaration() {
    let declaration = "enum Maybe<T> { Empty, Full(T) }";
    let source = format!(
        "use std::collections::Vec;\n{declaration}\nfn string_value() -> Maybe<String> {{ Maybe::Full(String::from(\"x\")) }}\nfn vec_value() -> Maybe<Vec<I32>> {{ Maybe::Full(Vec::new()) }}\nfn main() -> () {{\n    let a = string_value()\n    let b = vec_value()\n}}\n"
    );
    assert_rejected_at_declaration(&source, declaration);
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
