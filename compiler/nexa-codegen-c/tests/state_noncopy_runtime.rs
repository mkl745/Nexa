use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenOptions, OverflowMode, RuntimeProfile, TargetSpec,
    discover_toolchain,
};
use nexa_codegen_c::emit_c11;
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
    let mut sources = SourceMap::new();
    let file = sources.add_file(
        PathBuf::from("state_noncopy_runtime.nx"),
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
        .expect("MIR verification failed for non-Copy runtime fixture");
    let mut options = CodegenOptions::for_host(output, BuildProfile::Debug);
    options.artifact_kind = ArtifactKind::Object;
    options.opt_level = OptLevel::O0;
    options.overflow = OverflowMode::Checked;
    options.opt_stats = stats;
    options.runtime_profile = RuntimeProfile::Server;
    Compilation {
        verified,
        sources,
        options,
    }
}

/// Build and execute one component under ASan/UBSan. UI state arenas are
/// process-lifetime allocations, so leak checking is disabled; address and
/// undefined-behavior checks remain active. Returns the emitted C for emission
/// assertions such as hook registration.
fn run_component(tag: &str, component: &str, source: &str, marker: &str) -> String {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "nexa_state_noncopy_{tag}_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    let compilation = compile(source, directory.join("component.o"));
    let (mut c, _) = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect("non-Copy State component must emit");
    c.push_str(&format!(
        r#"
int main(void) {{
    uint64_t root = nx_ui_context_root();
    uint64_t first_result = nx_u_{component}(root);
    (void)first_result;
    /* Test driver invokes mount outside render, then manually observes the
     * immediate state writes in a second render. */
    nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);
    uint64_t result = nx_u_{component}(root);
    printf("count=%zu\n", nx_ui_node_count(result));
    nx_ui_dump(result);
    return 0;
}}
"#
    ));
    let c_path = directory.join("component.c");
    fs::write(&c_path, &c).unwrap();
    let binary = directory.join("component");
    let toolchain = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let compiled = Command::new(&toolchain.cc)
        .args([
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
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&binary)
        .arg("-lm")
        .output()
        .expect("failed to spawn sanitized C compiler");
    assert!(
        compiled.status.success(),
        "sanitized component build failed:\n{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let run = Command::new(&binary)
        .env("ASAN_OPTIONS", "detect_leaks=0:halt_on_error=1")
        .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
        .output()
        .expect("failed to run sanitized component");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "sanitized component {tag} failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.starts_with("count=2\n") && stdout.contains(&format!("Text(text: \"{marker}\"")),
        "unexpected component tree for {tag}:\n{stdout}\nstderr:\n{stderr}"
    );
    let _ = fs::remove_dir_all(directory);
    c
}

/// Compile a component whose mount hook captures an owned String, then invoke
/// and clear the hook only after the render function has returned. This tests
/// the C ABI's heap-copy ownership and the generated closure drop glue under
/// ASan/UBSan.
fn run_captured_string_hook(tag: &str, component: &str, source: &str) -> String {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "nexa_hook_env_{tag}_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    let compilation = compile(source, directory.join("component.o"));
    let (mut c, _) = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect("capturing hook component must emit");
    c.push_str(&format!(
        r#"
int main(void) {{
    uint64_t root = nx_ui_context_root();
    (void)nx_u_{component}(root);
    nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);
    nx_ui_hook_clear(root, NX_UI_HOOK_MOUNT);
    return 0;
}}
"#
    ));
    let c_path = directory.join("component.c");
    fs::write(&c_path, &c).unwrap();
    let binary = directory.join("component");
    let toolchain = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let compiled = Command::new(&toolchain.cc)
        .args([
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
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&binary)
        .arg("-lm")
        .output()
        .expect("failed to spawn sanitized C compiler");
    assert!(
        compiled.status.success(),
        "capturing hook C build failed:\n{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let run = Command::new(&binary)
        .env(
            "ASAN_OPTIONS",
            "detect_leaks=0:halt_on_error=1:detect_stack_use_after_return=1",
        )
        .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
        .output()
        .expect("failed to run sanitized hook component");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "sanitized hook {tag} failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("hook-string-capture-ok"), "stdout={stdout}");
    let _ = fs::remove_dir_all(directory);
    c
}

#[test]
fn string_replace_and_with_are_sanitized() {
    run_component(
        "string",
        "StringNonCopy",
        r#"use ui::State;
pub component StringNonCopy() {
    state title: String = String::from("a")
    state saved_old_length: Usize = 0
    on mount {
        let old: String = title.replace(String::from("bb"))
        saved_old_length.set(old.len_bytes())
    }
    let old_length: Usize = saved_old_length.get()
    let bonus: Usize = 3
    let new_length: Usize = title.with(|v| v.len_bytes() + bonus)
    view {
        Column(gap: 4.0) {
            if old_length == 1 && new_length == 5 {
                Text(text: "string-noncopy-ok")
            }
        }
    }
}
"#,
        "string-noncopy-ok",
    );
}

#[test]
fn vec_i32_replace_and_with_are_sanitized() {
    run_component(
        "vec",
        "VecNonCopy",
        r#"use std::collections::Vec;
use ui::State;
fn initial_values() -> Vec<I32> {
    let mut values: Vec<I32> = Vec::new()
    values.push(1)
    values.push(2)
    values
}
fn replacement_values() -> Vec<I32> {
    let mut values: Vec<I32> = Vec::new()
    values.push(3)
    values.push(4)
    values.push(5)
    values
}
pub component VecNonCopy() {
    state values: Vec<I32> = initial_values()
    state saved_old_length: Usize = 0
    on mount {
        let old: Vec<I32> = values.replace(replacement_values())
        saved_old_length.set(old.len())
    }
    let old_length: Usize = saved_old_length.get()
    let new_length: Usize = values.with(|v| v.len())
    let bonus: Usize = 1
    let captured_length: Usize = values.with(|v| v.len() + bonus)
    view {
        Column(gap: 4.0) {
            if old_length == 2 && new_length == 3 && captured_length == 4 {
                Text(text: "vec-noncopy-ok")
            }
        }
    }
}
"#,
        "vec-noncopy-ok",
    );
}

#[test]
fn struct_replace_and_with_are_sanitized() {
    run_component(
        "struct",
        "StructNonCopy",
        r#"use ui::State;
struct Payload {
    name: String,
    count: I32,
}
pub component StructNonCopy() {
    state payload: Payload = Payload { name: String::from("a"), count: 1 }
    state saved_old_name_length: Usize = 0
    state saved_old_count: I32 = 0
    on mount {
        let old: Payload = payload.replace(Payload { name: String::from("bbb"), count: 2 })
        saved_old_name_length.set(old.name.len_bytes())
        saved_old_count.set(old.count)
    }
    let old_name_length: Usize = saved_old_name_length.get()
    let old_count: I32 = saved_old_count.get()
    let new_name_length: Usize = payload.with(|v| v.name.len_bytes())
    let new_count: I32 = payload.with(|v| v.count)
    view {
        Column(gap: 4.0) {
            if old_name_length == 1 && old_count == 1 && new_name_length == 3 && new_count == 2 {
                Text(text: "struct-noncopy-ok")
            }
        }
    }
}
"#,
        "struct-noncopy-ok",
    );
}

#[test]
fn string_set_moves_owner_and_drops_displaced_value() {
    let c = run_component(
        "string_set",
        "StringSet",
        r#"use ui::State;
pub component StringSet() {
    state title: String = String::from("first")
    on mount {
        let replacement: String = String::from("second")
        let set_result: () = title.set(replacement)
    }
    let current_length: Usize = title.with(|v| v.len_bytes())
    view {
        Column(gap: 4.0) {
            if current_length == 6 {
                Text(text: "string-set-ok")
            }
        }
    }
}
"#,
        "string-set-ok",
    );
    assert!(c.contains("    nx_ui_state_write_drop("));
    assert!(c.contains("nx_ui_state_slot_with_drop("));
}

#[test]
fn vec_set_moves_owner_and_drops_displaced_value() {
    run_component(
        "vec_set",
        "VecSet",
        r#"use std::collections::Vec;
use ui::State;
fn values_a() -> Vec<I32> {
    let mut values: Vec<I32> = Vec::new()
    values.push(1)
    values
}
fn values_b() -> Vec<I32> {
    let mut values: Vec<I32> = Vec::new()
    values.push(2)
    values.push(3)
    values
}
pub component VecSet() {
    state values: Vec<I32> = values_a()
    on mount {
        let replacement: Vec<I32> = values_b()
        let set_result: () = values.set(replacement)
    }
    let current_length: Usize = values.with(|v| v.len())
    view {
        Column(gap: 4.0) {
            if current_length == 2 {
                Text(text: "vec-set-ok")
            }
        }
    }
}
"#,
        "vec-set-ok",
    );
}

#[test]
fn struct_set_moves_owner_and_drops_displaced_fields() {
    run_component(
        "struct_set",
        "StructSet",
        r#"use ui::State;
struct Payload {
    name: String,
    count: I32,
}
pub component StructSet() {
    state payload: Payload = Payload { name: String::from("a"), count: 1 }
    on mount {
        let replacement: Payload = Payload { name: String::from("new"), count: 2 }
        let set_result: () = payload.set(replacement)
    }
    let current_name_length: Usize = payload.with(|v| v.name.len_bytes())
    let current_count: I32 = payload.with(|v| v.count)
    view {
        Column(gap: 4.0) {
            if current_name_length == 3 && current_count == 2 {
                Text(text: "struct-set-ok")
            }
        }
    }
}
"#,
        "struct-set-ok",
    );
}

#[test]
fn with_captures_and_owned_result_are_sanitized() {
    run_component(
        "captures",
        "CaptureNonCopy",
        r#"use ui::State;
pub component CaptureNonCopy() {
    state title: String = String::from("abcd")
    let borrowed: String = String::from("x")
    let moved: String = String::from("yz")
    let borrowed_total: Usize = title.with(|v| v.len_bytes() + borrowed.len_bytes())
    let moved_total: Usize = title.with(move |v| v.len_bytes() + moved.len_bytes())
    let owned: String = title.with(|_| String::from("result"))
    let owned_length: Usize = owned.len_bytes()
    view {
        Column(gap: 4.0) {
            if borrowed_total == 5 && moved_total == 6 && owned_length == 6 {
                Text(text: "captures-noncopy-ok")
            }
        }
    }
}
"#,
        "captures-noncopy-ok",
    );
}

#[test]
fn copy_state_operations_regress_under_sanitizers() {
    let c = run_component(
        "copy",
        "CopyRegression",
        r#"use ui::State;
pub component CopyRegression() {
    state n: I32 = 1
    state saved_old: I32 = 0
    state saved_observed: I32 = 0
    state saved_current: I32 = 0
    on mount {
        let set_result: () = n.set(2)
        let old: I32 = n.replace(3)
        let bonus: I32 = 2
        let observed: I32 = n.with(|v| *v + bonus)
        let update_result: () = n.update(|v| { *v += 1; })
        let current: I32 = n.get()
        saved_old.set(old)
        saved_observed.set(observed)
        saved_current.set(current)
    }
    let old: I32 = saved_old.get()
    let observed: I32 = saved_observed.get()
    let current: I32 = saved_current.get()
    view {
        Column(gap: 4.0) {
            if old == 2 && observed == 5 && current == 4 {
                Text(text: "copy-regression-ok")
            }
        }
    }
}
"#,
        "copy-regression-ok",
    );
    assert!(c.contains("nx_ui_state_write("));
    assert!(!c.contains("    nx_ui_state_write_drop("));
    assert!(!c.contains("    nx_ui_state_slot_with_drop("));
}

#[test]
fn all_lifecycle_hook_kinds_use_zero_argument_erased_adapters() {
    let c = run_component(
        "hook_kinds",
        "HookKinds",
        r#"pub component HookKinds() {
    on mount { }
    on update { }
    on unmount { }
    view {
        Column(gap: 4.0) {
            Text(text: "hook-kinds-ok")
        }
    }
}
"#,
        "hook-kinds-ok",
    );
    let registrations: Vec<&str> = c
        .lines()
        .filter(|line| line.trim_start().starts_with("nx_ui_hook_set_erased("))
        .collect();
    assert_eq!(registrations.len(), 3, "all three lifecycle hooks register");

    for (line, expected_kind) in registrations.iter().zip(["0", "1", "2"]) {
        let arguments = line
            .trim()
            .strip_prefix("nx_ui_hook_set_erased(")
            .and_then(|args| args.strip_suffix(");"))
            .expect("generated hook registration call");
        let args: Vec<&str> = arguments.split(',').map(str::trim).collect();
        assert_eq!(args.len(), 6, "{line}");
        assert_eq!(args[1], expected_kind, "mount/update/unmount kind: {line}");
        assert_eq!(
            args[3..],
            ["NULL", "NULL", "0u"],
            "capture-less env: {line}"
        );
        let adapter = args[2];
        let closure_id = adapter
            .strip_prefix("_nx_hook_adapter_")
            .expect("hook adapter name");
        assert!(c.contains(&format!("static void {adapter}(void *env)")));
        assert!(
            c.contains(&format!("(void)nx_fn_closure_{closure_id}();")),
            "capture-less adapter calls zero-arg closure {closure_id}"
        );
    }
}

#[test]
fn captured_string_hook_uses_erased_adapter_and_runtime_owned_env() {
    let component = "HookStringCapture";
    let c = run_captured_string_hook(
        "string_capture",
        component,
        r#"pub component HookStringCapture() {
    let label: String = String::from("hook-string-capture-ok")
    on mount { let ignored = std::console::write(label.as_str()); }
    view { Text(text: "hook-register-ok") }
}
"#,
    );

    let registration = c
        .lines()
        .find(|line| line.trim_start().starts_with("nx_ui_hook_set_erased("))
        .expect("generated component must register through the erased hook ABI");
    assert!(registration.contains("_nx_hook_adapter_"), "{registration}");
    assert!(
        registration.contains("nx_drop_"),
        "String capture needs drop glue"
    );
    assert!(registration.contains("(const void *)&(") && registration.contains("sizeof(nx_cl_"));
    assert!(
        !c.lines()
            .any(|line| line.trim_start().starts_with("nx_ui_hook(")),
        "codegen must not emit the legacy thunk call"
    );

    let adapter = registration
        .split(',')
        .nth(2)
        .expect("adapter argument")
        .trim();
    let drop_fn = registration
        .split(',')
        .nth(3)
        .expect("env drop argument")
        .trim();
    let closure_id = adapter
        .strip_prefix("_nx_hook_adapter_")
        .expect("generated hook adapter name")
        .trim_end_matches(';');
    let closure_fn = format!("nx_fn_closure_{closure_id}");
    let closure_ty = format!("nx_cl_{closure_id}");
    assert!(
        c.contains(&format!("static void {adapter}(void *env)")),
        "zero-argument adapter signature missing"
    );
    assert!(
        c.contains(&format!("{closure_fn}(({closure_ty} *)env)")),
        "adapter must call the typed zero-argument closure through its env"
    );
    assert!(
        c.contains(&format!("static void {drop_fn}(void *v)")),
        "the registered 9B.1e drop adapter must be defined"
    );

    let component_start = c
        .find(&format!("NX_EXPORT uint64_t nx_u_{component}("))
        .expect("component function definition");
    let closure_definition = c[component_start..]
        .find(&format!("static nx_unit {closure_fn}("))
        .map(|offset| component_start + offset)
        .expect("closure function definition after component body");
    let component_body = &c[component_start..closure_definition];
    let closure_drop = drop_fn.strip_suffix("_void").unwrap();
    assert!(
        !component_body.contains(&format!("{closure_drop}(")),
        "the render body must not drop the runtime-owned hook env"
    );
}

#[test]
fn non_copy_component_registers_hook_and_runs_body() {
    let c = run_component(
        "hook",
        "HookRegistration",
        r#"use ui::State;
pub component HookRegistration() {
    state title: String = String::from("a")
    state saved_old_length: Usize = 0
    state saved_direct_length: Usize = 0
    state saved_hook_length: Usize = 0
    on mount {
        let old: String = title.replace(String::from("bb"))
        saved_old_length.set(old.len_bytes())
        saved_direct_length.set(title.with(|v| v.len_bytes()))
        let hook_result: () = title.set(String::from("ccc"))
        saved_hook_length.set(title.with(|v| v.len_bytes()))
    }
    let old_length: Usize = saved_old_length.get()
    let direct_length: Usize = saved_direct_length.get()
    let hook_length: Usize = saved_hook_length.get()
    view {
        Column(gap: 4.0) {
            if old_length == 1 && direct_length == 2 && hook_length == 3 {
                Text(text: "hook-registration-ok")
            }
        }
    }
}
"#,
        "hook-registration-ok",
    );
    assert!(
        c.contains("nx_ui_hook_set_erased("),
        "component must emit erased-env on-mount registration"
    );
    assert!(
        !c.contains("\n    nx_ui_hook("),
        "codegen must not emit legacy thunks"
    );
    assert!(c.contains("    nx_ui_state_write_drop("));
    // This test claims component-body execution and registration only; the
    // generated-C lifecycle loop is still a separate runtime integration task.
}
