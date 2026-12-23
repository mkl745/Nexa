//! Phase 10.5h / 9B.1g bounded non-Copy `State::update` lifecycle proof.
//!
//! This executes a whole `State<String>` replacement and one supported static
//! field replacement in a `State<Holder>` through the real generated adapter,
//! under ASan, UBSan, and LSan. The runtime `nx_ui_run` shutdown path tears down
//! both state slots, so exact drop traces prove the old values, replacements,
//! and retained sibling are each destroyed exactly once.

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
use nexa_mir::{MirTy, OptLevel, VerifiedMir, compile_hir_to_verified_mir};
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

fn compile(source: &str, output: PathBuf, opt_level: OptLevel) -> Compilation {
    let mut sources = SourceMap::new();
    let file = sources.add_file(PathBuf::from("state_update_noncopy.nx"), source.to_string());
    let parsed = parse(file, source, Surface::Mixed);
    assert!(
        !parsed.diagnostics.has_errors(),
        "parse failed:\n{:?}",
        parsed.diagnostics
    );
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
    let (hir, diagnostics) = lower_to_hir(&analysis);
    assert!(
        !diagnostics.has_errors(),
        "HIR lowering failed:\n{diagnostics:?}"
    );
    let diagnostics = verify_hir(&hir);
    assert!(
        !diagnostics.has_errors(),
        "HIR verification failed:\n{diagnostics:?}"
    );
    let (verified, stats) = compile_hir_to_verified_mir(&hir, opt_level)
        .expect("MIR verification failed for non-Copy State::update fixture");
    let mut options = CodegenOptions::for_host(output, BuildProfile::Debug);
    options.artifact_kind = ArtifactKind::Object;
    options.opt_level = opt_level;
    options.overflow = OverflowMode::Checked;
    options.opt_stats = stats;
    options.runtime_profile = RuntimeProfile::Server;
    Compilation {
        verified,
        sources,
        options,
    }
}

fn source() -> &'static str {
    r#"
struct Holder { active: String, retained: String }

fn rhs_whole() -> String { String::from("whole-new") }
fn rhs_field() -> String { String::from("field-new") }

pub component StateUpdateNonCopy() {
    state whole: String = String::from("whole-old")
    state holder: Holder = Holder {
        active: String::from("field-old"),
        retained: String::from("retained-old"),
    }
    on mount {
        let whole_result = whole.update(|value| { *value = rhs_whole(); })
        let field_result = holder.update(|value| { value.active = rhs_field(); })
    }
    let whole_ok: Bool = whole.with(|value| value.as_str() == "whole-new")
    let holder_ok: Bool = holder.with(|value| value.active.as_str() == "field-new" && value.retained.as_str() == "retained-old")
    view {
        Column(gap: 4.0) {
            if whole_ok && holder_ok {
                Text(text: "state-update-noncopy-ok")
            }
        }
    }
}
"#
}

fn function<'a>(compilation: &'a Compilation, source_name: &str) -> &'a nexa_mir::MirFn {
    compilation
        .verified
        .program()
        .functions
        .iter()
        .find(|function| function.source_name == source_name)
        .unwrap_or_else(|| panic!("missing generated function `{source_name}`"))
}

fn instrument_string_drops(c: &mut String, string_ty: u32) {
    let signature = format!("static void nx_drop_{string_ty}(nx_string *p) {{");
    let original = format!("{signature}\n    if (p == NULL) return;\n    nx_string_drop(p);\n}}");
    let instrumented = format!(
        "{signature}\n    if (p == NULL) return;\n    if (p->ptr != NULL) {{ printf(\"DROP|%.*s\\n\", (int)p->len, (const char *)p->ptr); fflush(stdout); }}\n    nx_string_drop(p);\n}}"
    );
    assert!(
        c.contains(&original),
        "String drop helper missing from generated C"
    );
    *c = c.replacen(&original, &instrumented, 1);
}

fn instrument_rhs_marker(c: &mut String, function: &nexa_mir::MirFn, marker: &str) {
    let definitions = c
        .find("/* === Function definitions === */")
        .expect("generated C function-definition marker missing");
    let definition_tail = &c[definitions..];
    let name = format!("{}(", function.mangled_name);
    let function_start = definition_tail.find(&name).unwrap_or_else(|| {
        panic!(
            "missing generated definition for `{}`",
            function.mangled_name
        )
    });
    let open_brace = definition_tail[function_start..]
        .find('{')
        .map(|offset| definitions + function_start + offset)
        .expect("generated function body missing opening brace");
    c.insert_str(
        open_brace + 1,
        &format!("\n    printf(\"RHS|{marker}\\n\"); fflush(stdout);"),
    );
}

fn c_test_driver(component: &str) -> String {
    format!(
        r#"
static uint64_t _state_update_render(uint64_t ctx, void *env) {{
    (void)env;
    return nx_u_{component}(ctx);
}}

static int _state_update_pump(void *opaque, nx_ui_event *event) {{
    unsigned *calls = (unsigned *)opaque;
    memset(event, 0, sizeof(*event));
    if ((*calls)++ == 0) return 1;
    uint64_t root = nx_ui_tree_root();
    if (root == 0) return -1;
    nx_ui_dump(root);
    return 0;
}}

int main(void) {{
    unsigned calls = 0;
    int result = nx_ui_run(nx_ui_context_root(), _state_update_render,
                           NULL, NULL, 0, _state_update_pump, &calls);
    printf("RUN|%d\n", result);
    fflush(stdout);
    return result;
}}
"#
    )
}

fn run_at(opt_level: OptLevel) -> Result<(), String> {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let (optimization, c_opt) = match opt_level {
        OptLevel::O0 => ("o0", "-O0"),
        OptLevel::O2 => ("o2", "-O2"),
        _ => unreachable!("Phase 10.5h sanitizer matrix uses O0 and O2"),
    };
    let directory = std::env::temp_dir().join(format!(
        "nexa_state_update_noncopy_{optimization}_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();

    let compilation = compile(source(), directory.join("fixture.o"), opt_level);
    let (mut c, _) = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect("non-Copy State::update fixture must emit C");
    let string_ty = compilation
        .verified
        .program()
        .types
        .all_types()
        .iter()
        .position(|ty| matches!(ty, MirTy::String))
        .expect("String type must be interned") as u32;
    instrument_string_drops(&mut c, string_ty);
    instrument_rhs_marker(&mut c, function(&compilation, "rhs_whole"), "whole");
    instrument_rhs_marker(&mut c, function(&compilation, "rhs_field"), "field");
    c.push_str(&c_test_driver("StateUpdateNonCopy"));

    let c_path = directory.join("fixture.c");
    fs::write(&c_path, &c).unwrap();
    let binary = directory.join("fixture");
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
            c_opt,
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&binary)
        .arg("-lm")
        .output()
        .expect("failed to spawn sanitized C compiler");
    if !compiled.status.success() {
        let error = format!(
            "sanitized State::update C build failed at {optimization}:\n{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let _ = fs::remove_dir_all(&directory);
        return Err(error);
    }

    let run = Command::new(&binary)
        .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
        .env("LSAN_OPTIONS", "exitcode=23")
        .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
        .output()
        .expect("failed to run sanitized State::update fixture");
    let stdout = String::from_utf8_lossy(&run.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&run.stderr);
    let actual: Vec<String> = stdout
        .lines()
        .filter(|line| line.starts_with("RHS|") || line.starts_with("DROP|"))
        .map(str::to_owned)
        .collect();
    let expected = [
        "RHS|whole",
        "DROP|whole-old",
        "RHS|field",
        "DROP|field-old",
        "DROP|field-new",
        "DROP|retained-old",
        "DROP|whole-new",
    ];
    let mut failures = Vec::new();
    if !run.status.success() {
        failures.push(format!("process exit status: {}", run.status));
    }
    if actual.iter().map(String::as_str).collect::<Vec<_>>() != expected {
        failures.push(format!(
            "RHS/drop trace was {actual:?}; expected {expected:?}"
        ));
    }
    if !stdout.contains("Text(text: \"state-update-noncopy-ok\"") {
        failures.push("final replacement values were not usable in the rendered view".into());
    }
    if !stdout.contains("RUN|0\n") {
        failures.push("nx_ui_run did not complete cleanly through shutdown".into());
    }
    if !failures.is_empty() {
        return Err(format!(
            "sanitized State::update fixture failed at {optimization}: {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            failures.join("; ")
        ));
    }
    let _ = fs::remove_dir_all(&directory);
    eprintln!("sanitized {optimization} exact State::update trace: {actual:?}");
    Ok(())
}

#[test]
fn noncopy_state_update_reassignment_drops_exactly_once_at_o0_and_o2() {
    let mut failures = Vec::new();
    for opt_level in [OptLevel::O0, OptLevel::O2] {
        if let Err(error) = run_at(opt_level) {
            failures.push(error);
        }
    }
    assert!(
        failures.is_empty(),
        "non-Copy State::update sanitizer matrix failed:\n{}",
        failures.join("\n---\n")
    );
}
