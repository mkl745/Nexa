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

#[test]
fn string_replace_and_with_are_sanitized() {
    run_component(
        "string",
        "StringNonCopy",
        r#"use ui::State;
pub component StringNonCopy() {
    state title: String = String::from("a")
    let old: String = title.replace(String::from("bb"))
    let old_length: Usize = old.len_bytes()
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
    let old: Vec<I32> = values.replace(replacement_values())
    let old_length: Usize = old.len()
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
    let old: Payload = payload.replace(Payload { name: String::from("bbb"), count: 2 })
    let old_name_length: Usize = old.name.len_bytes()
    let old_count: I32 = old.count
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
    let replacement: String = String::from("second")
    let set_result: () = title.set(replacement)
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
    let replacement: Vec<I32> = values_b()
    let set_result: () = values.set(replacement)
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
    let replacement: Payload = Payload { name: String::from("new"), count: 2 }
    let set_result: () = payload.set(replacement)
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
    let set_result: () = n.set(2)
    let old: I32 = n.replace(3)
    let bonus: I32 = 2
    let observed: I32 = n.with(|v| *v + bonus)
    let update_result: () = n.update(|v| { *v += 1; })
    let current: I32 = n.get()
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
fn non_copy_component_registers_hook_and_runs_body() {
    let c = run_component(
        "hook",
        "HookRegistration",
        r#"use ui::State;
pub component HookRegistration() {
    state title: String = String::from("a")
    let old: String = title.replace(String::from("bb"))
    let old_length: Usize = old.len_bytes()
    let direct_length: Usize = title.with(|v| v.len_bytes())
    on mount {
        let hook_result: () = title.set(String::from("ccc"))
        let hook_length: Usize = title.with(|v| v.len_bytes())
    }
    view {
        Column(gap: 4.0) {
            if old_length == 1 && direct_length == 2 {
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
