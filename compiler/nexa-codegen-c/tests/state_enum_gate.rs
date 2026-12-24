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

fn state_source(
    declarations: &str,
    payload_ty: &str,
    initializer: &str,
    operation: &str,
) -> String {
    format!(
        "use std::collections::Vec;\n\
         use ui::State;\n\
         {declarations}\n\
         pub component Bad() {{\n\
         \x20   state value: {payload_ty} = {initializer}\n\
         \x20   {operation}\n\
         \n\
         \x20   view {{ Text(text: \"x\") }}\n\
         }}\n"
    )
}

fn assert_state_enum_rejected(
    payload_ty: &str,
    declarations: &str,
    initializer: &str,
    operation: &str,
    method: &str,
) {
    let source = state_source(declarations, payload_ty, initializer, operation);
    let diagnostics = emit(&source).expect_err("non-Copy enum State payload must be rejected");
    assert_eq!(
        diagnostics.as_slice().len(),
        1,
        "expected only the additive State enum gate diagnostic, got {diagnostics:?}"
    );
    let diagnostic = &diagnostics.as_slice()[0];
    assert_eq!(diagnostic.code, E_CODEGEN);
    assert_eq!(diagnostic.stage, Stage::Codegen);
    let expected = format!(
        "State<T>::{method} does not support payloads structurally containing non-Copy enums; T = {payload_ty}"
    );
    assert!(
        diagnostic.message.contains(&expected),
        "expected {expected:?}, got {:?}",
        diagnostic.message
    );
    assert!(
        diagnostic.primary_span.is_some(),
        "State operation diagnostic must have a source span: {diagnostic:?}"
    );
}

#[test]
fn option_string_replace_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Option<String>",
        "",
        "Some(String::from(\"a\"))",
        "let old: Option<String> = value.replace(Some(String::from(\"b\")))",
        "replace",
    );
}

#[test]
fn option_string_set_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Option<String>",
        "",
        "Some(String::from(\"a\"))",
        "let result: () = value.set(Some(String::from(\"b\")))",
        "set",
    );
}

#[test]
fn user_enum_set_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Choice",
        "enum Choice { Empty, Number(I32) }",
        "Choice::Number(1)",
        "let result: () = value.set(Choice::Empty)",
        "set",
    );
}

#[test]
fn option_string_with_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Option<String>",
        "",
        "Some(String::from(\"a\"))",
        "let result: Usize = value.with(|_| 0)",
        "with",
    );
}

#[test]
fn result_string_replace_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Result<String, I32>",
        "",
        "Ok(String::from(\"a\"))",
        "let old: Result<String, I32> = value.replace(Ok(String::from(\"b\")))",
        "replace",
    );
}

#[test]
fn result_string_with_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Result<String, I32>",
        "",
        "Ok(String::from(\"a\"))",
        "let result: Usize = value.with(|_| 0)",
        "with",
    );
}

#[test]
fn vec_option_string_replace_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Vec<Option<String>>",
        "",
        "Vec::new()",
        "let old: Vec<Option<String>> = value.replace(Vec::new())",
        "replace",
    );
}

#[test]
fn vec_option_string_with_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Vec<Option<String>>",
        "",
        "Vec::new()",
        "let result: Usize = value.with(|_| 0)",
        "with",
    );
}

#[test]
fn struct_option_string_replace_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Holder",
        "struct Holder { value: Option<String> }",
        "Holder { value: Some(String::from(\"a\")) }",
        "let old: Holder = value.replace(Holder { value: None })",
        "replace",
    );
}

#[test]
fn struct_option_string_with_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Holder",
        "struct Holder { value: Option<String> }",
        "Holder { value: Some(String::from(\"a\")) }",
        "let result: Usize = value.with(|_| 0)",
        "with",
    );
}

#[test]
fn drop_free_non_copy_user_enum_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Choice",
        "enum Choice { Empty, Number(I32) }",
        "Choice::Number(1)",
        "let old: Choice = value.replace(Choice::Empty)",
        "replace",
    );
}

#[test]
fn drop_free_non_copy_user_enum_with_is_rejected_by_state_enum_gate() {
    assert_state_enum_rejected(
        "Choice",
        "enum Choice { Empty, Number(I32) }",
        "Choice::Number(1)",
        "let result: Usize = value.with(|_| 0)",
        "with",
    );
}

fn assert_partial_move_transfers_into_state(method: &str, operation: &str) {
    let source = format!(
        r#"use ui::State;
struct Holder {{ name: String, count: I32 }}
pub component PartialMove() {{
    state text: String = String::from("old")
    let holder: Holder = Holder {{ name: String::from("field"), count: 1 }}
    {operation}
    view {{ Text(text: "x") }}
}}
"#
    );
    let (c, _) = emit(&source).expect("supported static field move into State must emit");
    match method {
        "set" => assert!(
            c.contains("nx_ui_state_write_drop("),
            "State::set must retain its drop-aware transfer path:\n{c}"
        ),
        "replace" => {
            assert!(
                c.contains("nx_ui_state_read_untracked("),
                "State::replace must read the previous owner untracked:\n{c}"
            );
            assert!(
                c.contains("nx_ui_state_write("),
                "State::replace must transfer the new owner into the slot:\n{c}"
            );
        }
        _ => panic!("unexpected State method `{method}`"),
    }
}

#[test]
fn partial_field_move_into_set_transfers_ownership() {
    assert_partial_move_transfers_into_state("set", "let result: () = text.set(holder.name)");
}

#[test]
fn partial_field_move_into_replace_transfers_ownership() {
    assert_partial_move_transfers_into_state(
        "replace",
        "let old: String = text.replace(holder.name)",
    );
}

#[test]
fn mutex_state_payload_is_rejected_without_changing_enum_gate() {
    let source = state_source(
        "use std::sync::Mutex;",
        "Mutex<I32>",
        "Mutex::new(1)",
        "let result: () = value.set(Mutex::new(2))",
    );
    let diagnostics = emit(&source).expect_err("Mutex State payload must remain unsupported");
    assert_eq!(diagnostics.as_slice().len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics.as_slice()[0];
    assert_eq!(diagnostic.code, E_CODEGEN);
    assert_eq!(diagnostic.stage, Stage::Codegen);
    assert!(
        diagnostic
            .message
            .contains("interior-mutable type cannot be a State payload")
    );
    assert!(diagnostic.message.contains("OQ-UI-18"));
}

#[test]
fn user_enum_state_replace_remains_rejected_by_state_gate() {
    let source = state_source(
        "enum Choice { Text(String) }",
        "Choice",
        "Choice::Text(String::from(\"a\"))",
        "let old: Choice = value.replace(Choice::Text(String::from(\"b\")))",
    );
    let diagnostics = emit(&source).expect_err("the existing user-enum workaround must still fire");
    assert_eq!(diagnostics.as_slice().len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics.as_slice()[0];
    assert_eq!(diagnostic.code, E_CODEGEN);
    assert_eq!(diagnostic.stage, Stage::Codegen);
    assert!(
        diagnostic.message.starts_with(
            "State<T>::replace does not support payloads structurally containing non-Copy enums"
        ),
        "expected the retained State replace gate, got: {}",
        diagnostic.message
    );
    assert!(diagnostic.message.contains("T = Choice"));
}

#[test]
fn string_replace_and_with_emit_after_copy_guard_restriction() {
    let source = state_source(
        "",
        "String",
        "String::from(\"a\")",
        "let old: String = value.replace(String::from(\"b\"))\n    let result: Usize = value.with(|v| v.len_bytes())",
    );
    emit(&source).expect("non-enum String replace/with must emit after Step 1");
}

#[test]
fn vec_i32_replace_and_with_emit_after_copy_guard_restriction() {
    let source = state_source(
        "",
        "Vec<I32>",
        "Vec::new()",
        "let old: Vec<I32> = value.replace(Vec::new())\n    let result: Usize = value.with(|v| v.len())",
    );
    emit(&source).expect("non-enum Vec<I32> replace/with must emit after Step 1");
}

#[test]
fn struct_string_replace_and_with_emit_after_copy_guard_restriction() {
    let source = state_source(
        "struct Holder { value: String }",
        "Holder",
        "Holder { value: String::from(\"a\") }",
        "let old: Holder = value.replace(Holder { value: String::from(\"b\") })\n    let result: Usize = value.with(|v| v.value.len_bytes())",
    );
    emit(&source).expect("non-enum struct replace/with must emit after Step 1");
}

#[test]
fn option_string_get_copy_and_update_enum_guards_remain() {
    let get_source = state_source(
        "",
        "Option<String>",
        "Some(String::from(\"a\"))",
        "let copied: Option<String> = value.get()",
    );
    let get_diagnostics =
        emit(&get_source).expect_err("non-Copy State::get must retain its Copy guard");
    let get_expected = "State<T>::get requires a Copy payload; T = Option<String> is not Copy";
    assert!(
        get_diagnostics.as_slice().iter().any(|diagnostic| {
            diagnostic.code == E_CODEGEN && diagnostic.message.contains(get_expected)
        }),
        "expected the existing State::get Copy guard, got {get_diagnostics:?}"
    );

    assert_state_enum_rejected(
        "Option<String>",
        "",
        "Some(String::from(\"a\"))",
        "let result: () = value.update(|_| ())",
        "update",
    );
}

#[test]
fn copy_user_enum_replace_and_with_remain_emittable() {
    let source = state_source(
        "#[derive(Copy)]\nenum Choice { Empty, Number(I32) }",
        "Choice",
        "Choice::Number(1)",
        "let old: Choice = value.replace(Choice::Empty)\n    let result: I32 = value.with(|_| 7)",
    );
    emit(&source).expect("Copy user enums must remain supported");
}

#[test]
fn copy_option_replace_and_with_remain_emittable() {
    let source = state_source(
        "",
        "Option<I32>",
        "Some(1)",
        "let old: Option<I32> = value.replace(Some(2))\n    let result: I32 = value.with(|_| 7)",
    );
    emit(&source).expect("Copy Option payloads must remain supported");
}

#[test]
fn ordinary_non_state_option_and_result_use_remains_emittable() {
    let source = r#"
struct Holder {
    option: Option<String>,
    result: Result<String, I32>,
}
fn option_identity(take value: Option<String>) -> Option<String> { value }
fn result_identity(take value: Result<String, I32>) -> Result<String, I32> { value }
fn main() -> () {
    let local_option: Option<String> = Some(String::from("a"))
    let local_result: Result<String, I32> = Ok(String::from("b"))
    let held = Holder { option: local_option, result: local_result }
    let returned_option = option_identity(Some(String::from("c")))
    let returned_result = result_identity(Err(7))
}
"#;
    emit(source).expect("the State-only gate must not reject ordinary Option/Result use");
}
