use std::path::PathBuf;

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenOptions, E_CODEGEN, OverflowMode, RuntimeProfile,
};
use nexa_codegen_c::emit_c11;
use nexa_diag::{Diagnostics, Stage};
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{OptLevel, compile_hir_to_verified_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

fn emit(source: &str) -> Result<(String, Vec<String>), Diagnostics> {
    let mut sources = SourceMap::new();
    let file = sources.add_file(PathBuf::from("state_enum_gate.nx"), source.to_string());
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
        .expect("MIR verification failed for state enum gate fixture");
    let mut options = CodegenOptions::for_host(
        std::env::temp_dir().join("nexa_state_enum_gate_unused.o"),
        BuildProfile::Debug,
    );
    options.artifact_kind = ArtifactKind::Object;
    options.opt_level = OptLevel::O0;
    options.overflow = OverflowMode::Checked;
    options.opt_stats = stats;
    options.runtime_profile = RuntimeProfile::Server;
    emit_c11(&verified, &sources, &options)
}

fn reject(source: &str) {
    let diagnostics = emit(source).expect_err("interior payload must be rejected");
    assert!(
        diagnostics.as_slice().iter().any(|d| d.code == E_CODEGEN
            && d.stage == Stage::Codegen
            && d.message
                .contains("interior-mutable type cannot be a State payload")),
        "{diagnostics:?}"
    );
}

#[test]
fn cell_and_shared_slot_rejection() {
    for (import, ty) in [
        ("use std::sync::RefCell;", "RefCell<I32>"),
        ("use std::sync::Mutex;", "Mutex<I32>"),
        ("use std::memory::Shared;", "Shared<I32>"),
        ("use std::memory::LocalShared;", "LocalShared<I32>"),
        ("use std::memory::Weak;", "Weak<I32>"),
    ] {
        let src = format!(
            "{import}\nuse ui::State;\npub component Bad(take input: {ty}) {{\n state value: {ty} = input\n view {{ Text(text: \"x\") }}\n}}\n"
        );
        reject(&src);
    }
}

#[test]
fn state_handle_operations_reject_interior_types() {
    for (import, ty) in [
        ("use std::sync::RefCell;", "RefCell<I32>"),
        ("use std::sync::Mutex;", "Mutex<I32>"),
        ("use std::memory::Shared;", "Shared<I32>"),
        ("use std::memory::LocalShared;", "LocalShared<I32>"),
        ("use std::memory::Weak;", "Weak<I32>"),
    ] {
        for (args, op) in [
            ("", "let x: RefCell<I32> = s.get()"),
            ("", "let x: RefCell<I32> = s.get_clone()"),
            (", take v: RefCell<I32>", "let x: () = s.set(v)"),
            (
                ", take v: RefCell<I32>",
                "let x: RefCell<I32> = s.replace(v)",
            ),
            ("", "let x: I32 = s.with(|v| 1)"),
            ("", "let x: () = s.update(|v| {})"),
        ] {
            let args = args.replace("RefCell<I32>", ty);
            let op = op.replace("RefCell<I32>", ty);
            let src = format!(
                "{import}\nuse ui::State;\npub fn bad(s: State<{ty}>{args}) {{\n {op}\n}}\n"
            );
            reject(&src);
        }
    }
}

#[test]
fn structurally_nested_interior_types_are_rejected() {
    let declarations = "use std::sync::RefCell;\nuse std::sync::Mutex;\nuse std::collections::Vec;\npub struct Holder { cell: RefCell<I32> }\npub struct Locked { lock: Mutex<I32> }";
    for ty in [
        "Vec<RefCell<I32>>",
        "Holder",
        "Locked",
        "Vec<Holder>",
        "Option<RefCell<I32>>",
        "(I32, RefCell<I32>)",
        "[RefCell<I32>; 2]",
    ] {
        let src = format!(
            "{declarations}\nuse ui::State;\npub component Bad(take input: {ty}) {{\n state value: {ty} = input\n view {{ Text(text: \"x\") }}\n}}\n"
        );
        reject(&src);
    }
}

#[test]
fn user_struct_named_like_cell_is_not_a_builtin() {
    let src = r#"use ui::State;
pub struct RefCell { value: I32 }
pub component Good(take input: RefCell) {
    state value: RefCell = input
    view { Text(text: "x") }
}
"#;
    assert!(emit(src).is_ok());
}

#[test]
fn nested_cell_through_state_parameter_is_rejected() {
    let src = r#"use std::sync::RefCell;
use std::collections::Vec;
use ui::State;
pub fn bad(s: State<Vec<RefCell<I32>>>, take value: Vec<RefCell<I32>>) {
    let x: Vec<RefCell<I32>> = s.replace(value)
}
"#;
    reject(src);
}

#[test]
fn slot_and_operations_do_not_duplicate_the_diagnostic() {
    let src = r#"use std::sync::RefCell;
use ui::State;
pub component Bad(take input: RefCell<I32>, take other: RefCell<I32>) {
    state value: RefCell<I32> = input
    let old: RefCell<I32> = value.replace(other)
    let x: RefCell<I32> = value.get_clone()
    view { Text(text: "x") }
}
"#;
    let d = emit(src).expect_err("payload must be rejected");
    assert_eq!(d.as_slice().len(), 1, "{d:?}");
    assert!(d.as_slice()[0].message.contains("interior-mutable"));
}

#[test]
fn opaque_generic_argument_is_not_lost() {
    let src = r#"use std::sync::RefCell;
use std::collections::HashMap;
use ui::State;
pub component Bad(take input: HashMap<I32, RefCell<I32>>) {
    state value: HashMap<I32, RefCell<I32>> = input
    view { Text(text: "x") }
}
"#;
    reject(src);
}

#[test]
fn unused_state_handle_signature_is_rejected() {
    let src = r#"use std::sync::RefCell;
use ui::State;
pub fn bad(s: State<RefCell<I32>>) {
}
"#;
    reject(src);
}
