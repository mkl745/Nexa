//! Phase 10.5f / P1.2 owned-reassignment cleanup regressions.
//!
//! The primary fail-before shape is the accepted `mut String` reassignment
//! recorded in `PHASE_09_9B1F_IMPL_B_REPORT.md` §12. The fixture also covers
//! bounded static-field replacements and the P1.1 leaf-ownership interaction.

use std::fmt::Write as _;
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
use nexa_mir::{MirTy, OptLevel, compile_hir_to_verified_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Compilation {
    verified: nexa_mir::VerifiedMir,
    sources: SourceMap,
    options: CodegenOptions,
}

fn compile(source: &str, output: PathBuf, opt_level: OptLevel) -> Compilation {
    let mut sources = SourceMap::new();
    let file = sources.add_file(PathBuf::from("owned_reassignment.nx"), source.to_string());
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
        .expect("MIR verification failed for owned-reassignment fixture");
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

fn writeln_c(main: &mut String, line: &str) {
    writeln!(main, "{line}").unwrap();
}

fn run_at(opt_level: OptLevel) -> Result<(), String> {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let (opt_name, c_opt) = match opt_level {
        OptLevel::O0 => ("o0", "-O0"),
        OptLevel::O2 => ("o2", "-O2"),
        _ => unreachable!("reassignment sanitizer matrix uses O0 and O2"),
    };
    let directory = std::env::temp_dir().join(format!(
        "nexa_owned_reassignment_{opt_name}_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();

    let source = r#"
struct Inner { first: String, second: String }
struct Holder { inner: Inner, tail: String }

fn rhs_for_deref() -> String { String::from("deref-new") }
fn rhs_for_nested() -> String { String::from("nested-new") }
fn rhs_for_local() -> String { String::from("local-new") }
fn rhs_for_partial() -> String { String::from("partial-new") }

fn overwrite_deref(mut target: String) -> Usize {
    *target = rhs_for_deref()
    (*target).len_bytes()
}

fn overwrite_nested(mut target: Holder) -> Usize {
    target.inner.first = rhs_for_nested()
    target.inner.first.len_bytes()
}

pub fn reassign_local_field() -> Usize {
    let mut target: Holder = Holder {
        inner: Inner {
            first: String::from("local-first"),
            second: String::from("local-old"),
        },
        tail: String::from("local-tail"),
    }
    target.inner.second = rhs_for_local()
    target.inner.second.len_bytes()
}

pub fn reassign_after_local_move() -> Usize {
    let mut value: String = String::from("local-move-old")
    let moved: String = value
    let moved_len: Usize = moved.len_bytes()
    value = String::from("local-move-new")
    value.len_bytes()
}

pub fn reassign_field_after_sibling_move() -> Usize {
    let mut target: Holder = Holder {
        inner: Inner {
            first: String::from("partial-moved"),
            second: String::from("partial-old"),
        },
        tail: String::from("partial-tail"),
    }
    let moved: String = target.inner.first
    let moved_len: Usize = moved.len_bytes()
    target.inner.second = rhs_for_partial()
    target.inner.second.len_bytes()
}

pub fn run_all() -> Usize {
    let mut deref_value: String = String::from("deref-old")
    let deref_len: Usize = overwrite_deref(deref_value)
    let mut nested_value: Holder = Holder {
        inner: Inner {
            first: String::from("nested-old"),
            second: String::from("nested-sibling"),
        },
        tail: String::from("nested-tail"),
    }
    let nested_len: Usize = overwrite_nested(nested_value)
    let local_len: Usize = reassign_local_field()
    let local_move_len: Usize = reassign_after_local_move()
    let partial_len: Usize = reassign_field_after_sibling_move()
    deref_len + nested_len + local_len + local_move_len + partial_len
}
"#;

    let compilation = compile(source, directory.join("fixture.o"), opt_level);
    let (mut c, _) = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect("owned-reassignment fixture must emit C");
    let string_ty = compilation
        .verified
        .program()
        .types
        .all_types()
        .iter()
        .position(|ty| matches!(ty, MirTy::String))
        .expect("String type must be interned") as u32;
    instrument_string_drops(&mut c, string_ty);
    for (name, marker) in [
        ("rhs_for_deref", "deref"),
        ("rhs_for_nested", "nested"),
        ("rhs_for_local", "local"),
        ("rhs_for_partial", "partial"),
    ] {
        instrument_rhs_marker(&mut c, function(&compilation, name), marker);
    }
    let mut main = String::from("\nint main(void) {\n");
    let run_all = function(&compilation, "run_all").mangled_name.clone();
    writeln_c(&mut main, &format!("    size_t observed = {run_all}();"));
    writeln_c(
        &mut main,
        "    printf(\"RESULT|%zu\\n\", observed); fflush(stdout);",
    );
    writeln_c(&mut main, "    return observed == 53u ? 0 : 1;");
    main.push_str("}\n");
    c.push_str(&main);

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
            "sanitized C build failed at {opt_name}:\n{}",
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
        .expect("failed to run sanitized C fixture");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    let actual: Vec<String> = stdout.lines().map(str::to_owned).collect();
    let expected = [
        "RHS|deref",
        "DROP|deref-old",
        "RHS|nested",
        "DROP|nested-old",
        "RHS|local",
        "DROP|local-old",
        "DROP|local-first",
        "DROP|local-new",
        "DROP|local-tail",
        "DROP|local-move-old",
        "DROP|local-move-new",
        "RHS|partial",
        "DROP|partial-old",
        "DROP|partial-moved",
        "DROP|partial-new",
        "DROP|partial-tail",
        "DROP|nested-new",
        "DROP|nested-sibling",
        "DROP|nested-tail",
        "DROP|deref-new",
        "RESULT|53",
    ];
    let _ = fs::remove_dir_all(&directory);
    if !run.status.success() || actual.iter().map(String::as_str).collect::<Vec<_>>() != expected {
        return Err(format!(
            "sanitized owned-reassignment fixture failed at {opt_name} ({}):\nexpected output: {expected:?}\nactual output: {actual:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            run.status
        ));
    }
    eprintln!("sanitized {opt_name} exact trace: {}", actual.join(" | "));
    Ok(())
}

#[test]
fn owned_reassignment_cleanup_is_exact_and_sanitizer_clean_at_o0_and_o2() {
    let mut failures = Vec::new();
    for opt_level in [OptLevel::O0, OptLevel::O2] {
        if let Err(error) = run_at(opt_level) {
            failures.push(error);
        }
    }
    assert!(
        failures.is_empty(),
        "owned-reassignment sanitizer matrix failed:\n{}",
        failures.join("\n---\n")
    );
}
