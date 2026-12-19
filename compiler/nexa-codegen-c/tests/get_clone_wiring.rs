//! Phase 09 9B.1f-impl-b — State::get_clone MIR/codegen wiring tests.
//!
//! The component fixtures execute under ASan/UBSan. UI arenas intentionally
//! live for the process, so leak checking is disabled for those fixtures; the
//! direct C harness also exercises ownership transfers and independent clone
//! lifetimes explicitly.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenOptions, E_CODEGEN, OverflowMode, RuntimeProfile,
    TargetSpec, discover_toolchain,
};
use nexa_codegen_c::emit_c11;
use nexa_diag::Diagnostics;
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{
    Callee, MirTy, OptLevel, RuntimeOp, TerminatorKind, VerifiedMir, compile_hir_to_verified_mir,
};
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

fn compile_source(tag: &str, source: &str) -> Compiled {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let out_path = std::env::temp_dir().join(format!(
        "nexa_get_clone_{tag}_{}_{sequence}.o",
        std::process::id()
    ));
    let mut sources = SourceMap::new();
    let file = sources.add_file(
        PathBuf::from(format!("get_clone_wiring_{tag}.nx")),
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
        .expect("MIR verification failed for get_clone fixture");
    let mut options = CodegenOptions::for_host(out_path, BuildProfile::Debug);
    options.artifact_kind = ArtifactKind::Object;
    options.opt_level = OptLevel::O0;
    options.overflow = OverflowMode::Checked;
    options.opt_stats = stats;
    options.runtime_profile = RuntimeProfile::Server;
    Compiled {
        verified,
        sources,
        options,
    }
}

fn emit_source(tag: &str, source: &str) -> Result<(String, VerifiedMir), Diagnostics> {
    let compiled = compile_source(tag, source);
    let (c, _) = emit_c11(&compiled.verified, &compiled.sources, &compiled.options)?;
    Ok((c, compiled.verified))
}

fn id_for(verified: &VerifiedMir, ty: MirTy) -> u32 {
    verified
        .program()
        .types
        .find_ty(&ty)
        .unwrap_or_else(|| panic!("type {ty:?} must be interned"))
        .0
}

fn state_source(component: &str, body: &str, view: &str) -> String {
    format!(
        "use std::collections::Vec;\n\
         use ui::State;\n\
         pub component {component}() {{\n\
         {body}\n\
             view {{ {view} }}\n\
         }}\n"
    )
}

const C_FLAGS: &[&str] = &[
    "-std=c11",
    "-Wall",
    "-Wextra",
    "-Werror",
    "-Wno-unused-function",
    "-Wno-unused-label",
    "-Wno-unused-but-set-variable",
    "-Wno-unused-variable",
    "-Wno-unused-parameter",
    "-fno-fast-math",
    "-fvisibility=hidden",
    "-fsanitize=address,undefined",
    "-fno-omit-frame-pointer",
    "-g",
];

/// Compiles and runs one generated-C translation unit. The returned output is
/// left for the caller to inspect so both success and expected-panic tests use
/// exactly the same sanitizer configuration.
fn execute_c(tag: &str, c: &str, harness: &str) -> (String, Output) {
    let mut full = c.to_string();
    full.push_str(harness);
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "nexa_get_clone_c_{tag}_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    let c_path = directory.join("harness.c");
    fs::write(&c_path, &full).unwrap();
    let binary = directory.join("harness");
    let toolchain = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let built = Command::new(&toolchain.cc)
        .args(C_FLAGS)
        .arg(&c_path)
        .arg("-o")
        .arg(&binary)
        .arg("-lm")
        .output()
        .expect("failed to spawn C compiler");
    assert!(
        built.status.success(),
        "generated C build failed for {tag}:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let output = Command::new(&binary)
        .env("ASAN_OPTIONS", "detect_leaks=0:halt_on_error=1")
        .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
        .output()
        .expect("failed to run generated C harness");
    let _ = fs::remove_dir_all(&directory);
    (full, output)
}

fn run_component(tag: &str, component: &str, source: &str, markers: &[&str]) -> String {
    let compiled = compile_source(tag, source);
    let (c, _) = emit_c11(&compiled.verified, &compiled.sources, &compiled.options)
        .expect("get_clone component must emit");
    let harness = format!(
        r#"
int main(void) {{
    uint64_t root = nx_ui_context_root();
    uint64_t first_result = nx_u_{component}(root);
    (void)first_result;
    /* Explicit test-driver hook invocation is outside render; then drive the
     * second render manually to observe any committed state update. */
    nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);
    uint64_t result = nx_u_{component}(root);
    printf("count=%zu\n", nx_ui_node_count(result));
    nx_ui_dump(result);
    return 0;
}}
"#
    );
    let (full, output) = execute_c(tag, &c, &harness);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "sanitized component {tag} failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    for marker in markers {
        assert!(
            stdout.contains(marker),
            "missing marker {marker:?} for {tag}:\n{stdout}\nstderr:\n{stderr}"
        );
    }
    full
}

fn run_c_success(tag: &str, c: &str, harness: &str, expected_stdout: &str) -> String {
    let (full, output) = execute_c(tag, c, harness);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "C harness {tag} failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout, expected_stdout,
        "unexpected output for {tag}:\n{stderr}"
    );
    full
}

fn run_c_failure(tag: &str, c: &str, harness: &str, expected_stderr: &str) {
    let (_, output) = execute_c(tag, c, harness);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "C harness {tag} unexpectedly succeeded:\n{stdout}\n{stderr}"
    );
    assert!(
        stderr.contains(expected_stderr),
        "wrong panic for {tag}; expected {expected_stderr:?}:\n{stderr}"
    );
}

fn expect_e0920(tag: &str, source: &str, expected_message: &str) -> Diagnostics {
    let diagnostics = emit_source(tag, source)
        .err()
        .unwrap_or_else(|| panic!("{tag} must be rejected"));
    assert!(
        diagnostics.as_slice().iter().any(|diagnostic| {
            diagnostic.code == E_CODEGEN && diagnostic.message.contains(expected_message)
        }),
        "wrong diagnostics for {tag}: {diagnostics:?}"
    );
    diagnostics
}

#[test]
fn mir_lowering_emits_typed_ui_state_get_clone() {
    let source = state_source(
        "MirClone",
        "    state s: String = String::from(\"a\")\n\
             let x: String = s.get_clone()",
        "Text(text: \"x\")",
    );
    let compiled = compile_source("mir_lowering", &source);
    let string_id = id_for(&compiled.verified, MirTy::String);
    let mut found = false;
    for function in &compiled.verified.program().functions {
        for block in &function.blocks {
            let Some(terminator) = &block.terminator else {
                continue;
            };
            if let TerminatorKind::Call {
                func: Callee::Runtime(RuntimeOp::UiStateGetClone { slot, dest_type }),
                args,
                ..
            } = &terminator.kind
            {
                found = true;
                assert_eq!(slot.0, string_id);
                assert_eq!(dest_type.0, string_id);
                assert_eq!(slot, dest_type);
                assert_eq!(args.len(), 1);
            }
        }
    }
    assert!(found, "State::get_clone did not lower to UiStateGetClone");
}

#[test]
fn copy_i32_get_clone_runs_without_clone_glue() {
    let source = state_source(
        "CopyI32Clone",
        "    state n: I32 = 41\n\
             let x: I32 = n.get_clone()",
        "Column(gap: 4.0) { if x == 41 { Text(text: \"i32-clone-ok\") } }",
    );
    let c = run_component("copy_i32", "CopyI32Clone", &source, &["i32-clone-ok"]);
    assert!(c.contains("nx_ui_state_read("));
    // Column children can independently emit unused Vec clone glue; the
    // Copy get_clone call site itself must not call nx_clone from `_sc`.
    assert!(!c.contains("(&_sc"));
}

#[test]
fn copy_bool_get_clone_runs_without_clone_glue() {
    let source = state_source(
        "CopyBoolClone",
        "    state flag: Bool = true\n\
             let x: Bool = flag.get_clone()",
        "Column(gap: 4.0) { if x { Text(text: \"bool-clone-ok\") } }",
    );
    let c = run_component("copy_bool", "CopyBoolClone", &source, &["bool-clone-ok"]);
    assert!(c.contains("nx_ui_state_read("));
    assert!(!c.contains("(&_sc"));
}

#[test]
fn copy_f32_get_clone_runs_without_clone_glue() {
    let source = state_source(
        "CopyF32Clone",
        "    state ratio: F32 = 1.5\n\
             let x: F32 = ratio.get_clone()",
        "Column(gap: 4.0) { if x > 1.0 && x < 2.0 { Text(text: \"f32-clone-ok\") } }",
    );
    let c = run_component("copy_f32", "CopyF32Clone", &source, &["f32-clone-ok"]);
    assert!(c.contains("nx_ui_state_read("));
    assert!(!c.contains("(&_sc"));
}

#[test]
fn string_get_clone_survives_slot_replacement_and_multiple_clones() {
    let source = state_source(
        "StringClone",
        r#"    state title: String = String::from("slot")
    state saved_first_length: Usize = 0
    state saved_second_length: Usize = 0
    on mount {
        let first: String = title.get_clone()
        let second: String = title.get_clone()
        let set_result: () = title.set(String::from("new-slot"))
        saved_first_length.set(first.len_bytes())
        saved_second_length.set(second.len_bytes())
    }
    let first_length: Usize = saved_first_length.get()
    let second_length: Usize = saved_second_length.get()
    let current_length: Usize = title.with(|v| v.len_bytes())"#,
        "Column(gap: 4.0) { if first_length == 4 && second_length == 4 && current_length == 8 { Text(text: \"string-clone-ok\") } }",
    );
    let c = run_component("string_deep", "StringClone", &source, &["string-clone-ok"]);
    assert!(c.contains("nx_ui_state_write_drop("));
    assert!(c.contains("nx_clone_"));
}

#[test]
fn vec_get_clone_survives_slot_replacement_and_multiple_clones() {
    let source = r#"use std::collections::Vec;
use ui::State;
fn initial_values() -> Vec<I32> {
    let mut values: Vec<I32> = Vec::new()
    values.push(1)
    values.push(2)
    values
}
fn replacement_values() -> Vec<I32> {
    let mut values: Vec<I32> = Vec::new()
    values.push(9)
    values.push(8)
    values.push(7)
    values
}
pub component VecClone() {
    state values: Vec<I32> = initial_values()
    state saved_first_length: Usize = 0
    state saved_first_item: I32 = 0
    state saved_second_item: I32 = 0
    on mount {
        let first: Vec<I32> = values.get_clone()
        let second: Vec<I32> = values.get_clone()
        let set_result: () = values.set(replacement_values())
        saved_first_length.set(first.len())
        saved_first_item.set(first[0])
        saved_second_item.set(second[1])
    }
    let first_length: Usize = saved_first_length.get()
    let first_item: I32 = saved_first_item.get()
    let second_item: I32 = saved_second_item.get()
    let current_length: Usize = values.with(|v| v.len())
    view {
        Column(gap: 4.0) {
            if first_length == 2 && first_item == 1 && second_item == 2 && current_length == 3 {
                Text(text: "vec-clone-ok")
            }
        }
    }
}
"#;
    let c = run_component("vec_deep", "VecClone", source, &["vec-clone-ok"]);
    assert!(c.contains("nx_ui_state_write_drop("));
    assert!(c.contains("nx_clone_"));
}

#[test]
fn struct_get_clone_survives_slot_replacement() {
    let source = r#"use ui::State;
struct Payload {
    name: String,
    count: I32,
}
pub component StructClone() {
    state payload: Payload = Payload { name: String::from("a"), count: 1 }
    state saved_clone_name_length: Usize = 0
    state saved_clone_count: I32 = 0
    on mount {
        let cloned: Payload = payload.get_clone()
        let replacement: Payload = Payload { name: String::from("new"), count: 2 }
        let set_result: () = payload.set(replacement)
        saved_clone_name_length.set(cloned.name.len_bytes())
        saved_clone_count.set(cloned.count)
    }
    let cloned_name_length: Usize = saved_clone_name_length.get()
    let cloned_count: I32 = saved_clone_count.get()
    let current_name_length: Usize = payload.with(|v| v.name.len_bytes())
    view {
        Column(gap: 4.0) {
            if cloned_name_length == 1 && cloned_count == 1 && current_name_length == 3 {
                Text(text: "struct-clone-ok")
            }
        }
    }
}
"#;
    let c = run_component("struct_deep", "StructClone", source, &["struct-clone-ok"]);
    assert!(c.contains("nx_ui_state_write_drop("));
    assert!(c.contains("nx_clone_"));
}

#[test]
fn string_get_clone_c_harness_checks_pointer_independence_and_lifetimes() {
    let source = state_source(
        "StringCHarness",
        "    state s: String = String::from(\"a\")\n\
             let x: String = s.get_clone()",
        "Text(text: \"x\")",
    );
    let (c, verified) = emit_source("string_c_harness", &source).expect("String fixture emits");
    let sid = id_for(&verified, MirTy::String);
    assert!(c.contains(&format!("nx_clone_{sid}(&_sc")));
    let harness = format!(
        r#"
int main(void) {{
    uint64_t ctx = nx_ui_context_root();
    uint64_t slot = nx_ui_state_slot_with_drop(ctx, 91u, sizeof(nx_string), nx_drop_{sid}_void);
    nx_str initial_str = {{ (const uint8_t *)"slot", 4u }};
    nx_string initial = nx_string_from_str(initial_str);
    nx_ui_state_write(slot, &initial, sizeof initial);
    nx_string slot_alias = {{0}};
    nx_ui_state_read(slot, &slot_alias, sizeof slot_alias);
    nx_string staged = {{0}};
    nx_ui_state_read(slot, &staged, sizeof staged);
    nx_string first = {{0}};
    nx_clone_{sid}(&staged, &first);
    printf("deep=%d\n", first.ptr != slot_alias.ptr && first.len == 4 && memcmp(first.ptr, "slot", 4) == 0);
    nx_drop_{sid}_void(&first);
    nx_string after_free = {{0}};
    nx_ui_state_read(slot, &after_free, sizeof after_free);
    printf("after_free=%.*s\n", (int)after_free.len, (const char *)after_free.ptr);
    nx_string second = {{0}};
    nx_string third = {{0}};
    nx_ui_state_read(slot, &staged, sizeof staged);
    nx_clone_{sid}(&staged, &second);
    nx_ui_state_read(slot, &staged, sizeof staged);
    nx_clone_{sid}(&staged, &third);
    printf("multiple=%d\n", second.ptr != third.ptr && second.ptr != slot_alias.ptr && third.ptr != slot_alias.ptr);
    nx_str replacement_str = {{ (const uint8_t *)"new-slot", 8u }};
    nx_string replacement = nx_string_from_str(replacement_str);
    nx_ui_state_write_drop(slot, &replacement, sizeof replacement);
    printf("after_set=%.*s,%.*s\n", (int)second.len, (const char *)second.ptr, (int)third.len, (const char *)third.ptr);
    nx_string current = {{0}};
    nx_ui_state_read(slot, &current, sizeof current);
    printf("current=%.*s\n", (int)current.len, (const char *)current.ptr);
    nx_drop_{sid}_void(&second);
    nx_drop_{sid}_void(&third);
    nx_string final_current = {{0}};
    nx_ui_state_read(slot, &final_current, sizeof final_current);
    printf("after_clone_drops=%.*s\n", (int)final_current.len, (const char *)final_current.ptr);
    /* The arena has no teardown API. Drop the final value directly and do not
       access the slot again; all staging aliases above are deliberately not
       dropped because they never owned independent storage. */
    nx_drop_{sid}_void(&final_current);
    return 0;
}}
"#
    );
    run_c_success(
        "string_lifetimes",
        &c,
        &harness,
        "deep=1\nafter_free=slot\nmultiple=1\nafter_set=slot,slot\ncurrent=new-slot\nafter_clone_drops=new-slot\n",
    );
}

#[test]
fn option_string_get_clone_remains_e0920() {
    let source = state_source(
        "OptionClone",
        "    state value: Option<String> = Some(String::from(\"a\"))\n\
             let x: Option<String> = value.get_clone()",
        "Text(text: \"x\")",
    );
    expect_e0920(
        "option_rejection",
        &source,
        "State<T>::get_clone does not support payloads structurally containing non-Copy enums",
    );
}

#[test]
fn user_enum_get_clone_remains_e0920() {
    let source = r#"use ui::State;
enum Choice { Empty, Text(String) }
pub component EnumClone() {
    state value: Choice = Choice::Text(String::from("a"))
    let x: Choice = value.get_clone()
    view { Text(text: "x") }
}
"#;
    expect_e0920("enum_rejection", source, "non-Copy");
}

#[test]
fn mutex_get_clone_remains_e0920_without_duplicate_diagnostics() {
    let source = r#"use std::sync::Mutex;
use ui::State;
pub component MutexClone() {
    state value: Mutex<I32> = Mutex::new(1)
    let x: Mutex<I32> = value.get_clone()
    view { Text(text: "x") }
}
"#;
    let diagnostics = expect_e0920(
        "mutex_rejection",
        source,
        "interior-mutable type cannot be a State payload",
    );
    assert_eq!(
        diagnostics.as_slice().len(),
        1,
        "slot and get_clone must not report the same Mutex rejection twice: {diagnostics:?}"
    );
}

#[test]
fn string_get_and_update_keep_their_copy_guards() {
    for (tag, operation, method) in [
        ("get_guard", "let x: String = value.get()", "get"),
        ("update_guard", "let x: () = value.update(|_| ())", "update"),
    ] {
        let source = state_source(
            "CopyGuard",
            &format!("    state value: String = String::from(\"a\")\n             {operation}"),
            "Text(text: \"x\")",
        );
        expect_e0920(
            tag,
            &source,
            &format!("State<T>::{method} requires a Copy payload"),
        );
    }
}

#[test]
fn get_clone_during_active_update_panics() {
    let source = state_source(
        "UpdateReentrantClone",
        "    state n: I32 = 1\n\
             on mount { n.update(|v| { let ignored: I32 = n.get_clone(); }) }",
        "Text(text: \"unreachable\")",
    );
    let compiled = compile_source("update_reentrancy", &source);
    let (c, _) = emit_c11(&compiled.verified, &compiled.sources, &compiled.options)
        .expect("reentrant get_clone must compile");
    let harness = r#"
int main(void) {
    uint64_t root = nx_ui_context_root();
    (void)nx_u_UpdateReentrantClone(root);
    nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);
    return 0;
}
"#;
    run_c_failure(
        "update_reentrancy",
        &c,
        harness,
        "reentrant ui state access during update",
    );
}

#[test]
fn get_clone_read_during_active_drop_panics() {
    let source = state_source(
        "DropReentrantClone",
        "    state s: String = String::from(\"a\")\n\
             let x: String = s.get_clone()",
        "Text(text: \"x\")",
    );
    let (c, verified) = emit_source("drop_reentrancy", &source).expect("String fixture emits");
    let sid = id_for(&verified, MirTy::String);
    let harness = format!(
        r#"
static uint64_t drop_state;
static void reentrant_clone_drop(void *value) {{
    (void)value;
    nx_string staged = {{0}};
    nx_string cloned = {{0}};
    nx_ui_state_read(drop_state, &staged, sizeof staged);
    nx_clone_{sid}(&staged, &cloned);
    nx_drop_{sid}_void(&cloned);
}}
int main(void) {{
    uint64_t ctx = nx_ui_context_root();
    drop_state = nx_ui_state_slot_with_drop(ctx, 92u, sizeof(nx_string), reentrant_clone_drop);
    nx_str initial_str = {{ (const uint8_t *)"a", 1u }};
    nx_string initial = nx_string_from_str(initial_str);
    nx_ui_state_write(drop_state, &initial, sizeof initial);
    nx_str replacement_str = {{ (const uint8_t *)"b", 1u }};
    nx_string replacement = nx_string_from_str(replacement_str);
    nx_ui_state_write_drop(drop_state, &replacement, sizeof replacement);
    return 0;
}}
"#
    );
    run_c_failure(
        "drop_reentrancy",
        &c,
        &harness,
        "reentrant ui state access during drop",
    );
}

#[test]
fn custom_impl_clone_uses_documented_field_wise_behavior() {
    let source = r#"use ui::State;
struct Payload {
    name: String,
    count: I32,
}
impl Clone for Payload {
    fn clone(borrow self) -> Payload {
        Payload { name: String::from("custom"), count: 99 }
    }
}
pub component CustomClone() {
    state payload: Payload = Payload { name: String::from("field"), count: 1 }
    let cloned: Payload = payload.get_clone()
    let cloned_name_length: Usize = cloned.name.len_bytes()
    let cloned_count: I32 = cloned.count
    view {
        Column(gap: 4.0) {
            if cloned_name_length == 5 && cloned_count == 1 {
                Text(text: "field-wise-clone-ok")
            }
        }
    }
}
"#;
    let c = run_component(
        "custom_clone_limitation",
        "CustomClone",
        source,
        &["field-wise-clone-ok"],
    );
    assert!(
        c.contains("nx_clone_"),
        "field-wise struct clone glue must be emitted:\n{c}"
    );
}

#[test]
fn get_clone_in_hook_compiles_runs_and_preserves_slot_value() {
    let source = r#"use ui::State;
pub component HookClone() {
    state title: String = String::from("a")
    on mount {
        let cloned: String = title.get_clone()
        let n: Usize = cloned.len_bytes()
        let set_result: () = title.set(String::from("hook"))
    }
    let direct: String = title.get_clone()
    let direct_n: Usize = direct.len_bytes()
    view {
        Column(gap: 4.0) {
            if direct_n == 1 { Text(text: "hook-clone-ok") }
        }
    }
}
"#;
    let compiled = compile_source("hook_clone", source);
    let (c, _) = emit_c11(&compiled.verified, &compiled.sources, &compiled.options)
        .expect("hook get_clone fixture must emit");
    assert!(c.contains("nx_ui_hook_set_erased("));
    assert!(
        !c.contains("\n    nx_ui_hook("),
        "legacy thunk is not emitted"
    );
    assert!(c.contains("nx_fn_closure_1") && c.contains("nx_cl_1"));
    assert!(
        c.matches("nx_clone_").count() >= 4,
        "direct and hook bodies should both contain clone call sites:\n{c}"
    );
    // The C lifecycle loop is still not wired. This test-only harness invokes
    // the generated closure directly after running the component, using the
    // fixture's sole State handle (1); it does not claim runtime dispatch.
    let harness = r#"
int main(void) {
    uint64_t root = nx_ui_context_root();
    uint64_t result = nx_u_HookClone(root);
    printf("count=%zu\n", nx_ui_node_count(result));
    nx_ui_dump(result);
    nx_cl_1 hook_env = { .f0 = 1 };
    nx_fn_closure_1(&hook_env);
    nx_string current = {0};
    nx_ui_state_read(1, &current, sizeof current);
    printf("hook-value=%.*s\n", (int)current.len, (const char *)current.ptr);
    return 0;
}
"#;
    let (full, output) = execute_c("hook_clone", &c, harness);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "hook get_clone harness failed:\n{stdout}\n{stderr}"
    );
    assert!(stdout.contains("hook-clone-ok"), "{stdout}");
    assert!(stdout.contains("hook-value=hook"), "{stdout}");
    assert!(full.contains("nx_ui_hook_set_erased("));
    assert!(!full.contains("\n    nx_ui_hook("));
}

#[test]
fn render_markers_are_emitted_only_for_component_functions() {
    let source = r#"use ui::State;
pub component Marker() {
    state flag: Bool = true
    let selected: Bool = flag.get()
    view {
        if selected { Text(text: "yes") } else { Text(text: "no") }
    }
}
pub fn ordinary() -> I32 { 1 }
"#;
    let (c, _) = emit_source("render_markers", source).expect("marker fixture must emit");
    assert!(
        c.contains("nx_u_ordinary"),
        "ordinary function was retained"
    );
    assert_eq!(
        c.matches("    nx_ui_render_begin(_l").count(),
        1,
        "only the component should push a render context:\n{c}"
    );
    assert_eq!(
        c.matches("    nx_ui_render_commit(_l").count(),
        1,
        "only the component should commit a render context:\n{c}"
    );
    assert!(c.contains("nx_ui_render_begin(_l1);"));
    assert!(c.contains("nx_ui_render_commit(_l1);"));
}

#[test]
fn generated_component_commits_and_replaces_dependency_reads() {
    let source = r#"use ui::State;
pub component DependencyComponent() {
    state cond: Bool = true
    state message: Bool = true
    let selected: Bool = cond.get() && message.get()
    view {
        if selected { Text(text: "yes") } else { Text(text: "no") }
    }
}
"#;
    let (c, _) =
        emit_source("dependency_component", source).expect("dependency component must emit");
    let harness = r#"
#include <assert.h>
int main(void) {
    uint64_t root = nx_ui_context_root();
    uint64_t first = nx_u_DependencyComponent(root);
    (void)first;
    uint64_t cond = nx_ui_state_slot(root, 0, sizeof(bool));
    uint64_t message = nx_ui_state_slot(root, 1, sizeof(bool));
    assert(nx_ui_dependency_read_count(root) == 2);
    assert(nx_ui_dependency_has_read(root, cond));
    assert(nx_ui_dependency_has_read(root, message));
    assert(nx_ui_dependency_has_reader(cond, root));
    assert(nx_ui_dependency_has_reader(message, root));

    /* Short-circuiting skips message.get() on the next render. */
    bool off = false;
    nx_ui_state_write(cond, &off, sizeof off);
    uint64_t second = nx_u_DependencyComponent(root);
    (void)second;
    assert(nx_ui_dependency_read_count(root) == 1);
    assert(nx_ui_dependency_has_read(root, cond));
    assert(!nx_ui_dependency_has_read(root, message));
    assert(!nx_ui_dependency_has_reader(message, root));
    return 0;
}
"#;
    let (_, output) = execute_c("dependency_component", &c, harness);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "generated dependency component failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}
