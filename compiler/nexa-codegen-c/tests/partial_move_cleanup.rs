//! P1.1 partial-move remainder cleanup regressions.
//!
//! The fail-before fixture mirrors the `Holder { name: String, ... }` move
//! from `PHASE_09_9B1E_IMPL_A_REPORT.md` §4.6, but triggers ordinary lexical
//! cleanup rather than `State::set`/`State::replace`, whose E0920 workaround
//! remains in place until all supported ownership cases pass.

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
    let file = sources.add_file(PathBuf::from("partial_move_cleanup.nx"), source.to_string());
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
        .expect("MIR verification failed for partial-move cleanup fixture");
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
        "{signature}\n    if (p == NULL) return;\n    if (p->ptr != NULL) printf(\"DROP|%.*s\\n\", (int)p->len, (const char *)p->ptr);\n    nx_string_drop(p);\n}}"
    );
    assert!(
        c.contains(&original),
        "String drop helper missing from generated C"
    );
    *c = c.replacen(&original, &instrumented, 1);
}

fn instrument_pending_await(c: &mut String, parent: &nexa_mir::MirFn) {
    let poll_signature = format!(
        "static int {}__poll(void *env, bool cancelled) {{",
        parent.mangled_name
    );
    let poll_start = c
        .find(&poll_signature)
        .unwrap_or_else(|| panic!("missing async poll `{poll_signature}`"));
    let await_assignment = c[poll_start..]
        .find("fr->await_0 = ")
        .map(|offset| poll_start + offset)
        .expect("async frame must store its first await future");
    let line_end = c[await_assignment..]
        .find('\n')
        .map(|offset| await_assignment + offset)
        .expect("await assignment must end with a newline");
    c.insert_str(line_end, "\n    fr->await_0.poll = nx_p1_pending_poll;");
    let definitions = "\nstatic int nx_p1_pending_poll(void *env, bool cancelled) {\n    (void)env;\n    (void)cancelled;\n    return NX_UI_TASK_PENDING;\n}\n";
    if !c.contains("static int nx_p1_pending_poll") {
        let marker = "/* === Function definitions === */";
        let helper_at = c
            .find(marker)
            .unwrap_or_else(|| panic!("missing generated function-definition marker `{marker}`"));
        c.insert_str(helper_at, definitions);
    }
}

fn run_at(tag: &str, opt_level: OptLevel) -> Result<(), String> {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let (opt_name, c_opt) = match opt_level {
        OptLevel::O0 => ("o0", "-O0"),
        OptLevel::O2 => ("o2", "-O2"),
        _ => unreachable!("partial-move sanitizer matrix uses O0 and O2"),
    };
    let directory = std::env::temp_dir().join(format!(
        "nexa_partial_move_{tag}_{opt_name}_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();

    let source = r#"
use ui::State;

struct Holder { name: String, remainder: String }
struct Inner { first: String, second: String }
struct Nested { inner: Inner, tail: String }

    pub fn reinit_whole_local_after_partial_move() -> () {
        let mut holder: Holder = Holder {
            name: String::from("reinit-moved"),
            remainder: String::from("reinit-remainder"),
        }
        let moved: String = holder.name
        holder = Holder {
            name: String::from("reinit-new"),
            remainder: String::from("reinit-new-remainder"),
        }
        let moved_length: Usize = moved.len_bytes()
    }

    pub fn reinit_projected_moved_leaf() -> () {
        let mut holder: Holder = Holder {
            name: String::from("reinit-proj-moved"),
            remainder: String::from("reinit-proj-remainder"),
        }
        let moved: String = holder.name
        holder.name = String::from("reinit-proj-new")
        let moved_length: Usize = moved.len_bytes()
    }

    pub fn reinit_keeps_sibling_use() -> () {
        let mut holder: Holder = Holder {
            name: String::from("reinit-sib-moved"),
            remainder: String::from("reinit-sib-remainder"),
        }
        let moved: String = holder.name
        holder.name = String::from("reinit-sib-new")
        let sibling_length: Usize = holder.remainder.len_bytes()
        let moved_length: Usize = moved.len_bytes()
    }

    pub fn reinit_one_edge_only(borrow choose: Bool) -> () {
        let mut holder: Holder = Holder {
            name: String::from("reinit-branch-moved"),
            remainder: String::from("reinit-branch-remainder"),
        }
        let moved: String = holder.name
        if choose {
            holder.name = String::from("reinit-branch-new")
        }
        let moved_length: Usize = moved.len_bytes()
    }

    pub async fn cancel_after_reinit() -> () {
        let mut holder: Holder = Holder {
            name: String::from("async-reinit-moved"),
            remainder: String::from("async-reinit-remainder"),
        }
        let moved: String = holder.name
        holder.name = String::from("async-reinit-new")
        let moved_length: Usize = moved.len_bytes()
        let ignored: () = ready().await
    }

    pub fn move_then_drop_remainder() -> () {
    let holder: Holder = Holder {
        name: String::from("basic-moved"),
        remainder: String::from("basic-remainder"),
    }
    let moved: String = holder.name
    let observed: Usize = moved.len_bytes()
}

pub fn use_disjoint_sibling() -> () {
    let holder: Holder = Holder {
        name: String::from("sibling-moved"),
        remainder: String::from("sibling-remainder"),
    }
    let moved: String = holder.name
    let observed: Usize = holder.remainder.len_bytes()
    let moved_length: Usize = moved.len_bytes()
}

pub fn move_nested_field() -> () {
    let value: Nested = Nested {
        inner: Inner {
            first: String::from("nested-moved"),
            second: String::from("nested-sibling"),
        },
        tail: String::from("nested-tail"),
    }
    let moved: String = value.inner.first
    let observed: Usize = value.inner.second.len_bytes()
    let moved_length: Usize = moved.len_bytes()
}

pub fn move_nested_subtree() -> () {
    let value: Nested = Nested {
        inner: Inner {
            first: String::from("subtree-first"),
            second: String::from("subtree-second"),
        },
        tail: String::from("subtree-tail"),
    }
    let moved: Inner = value.inner
    let observed: Usize = moved.first.len_bytes()
}

pub fn branch_cleanup(borrow choose: Bool) -> () {
    let holder: Holder = Holder {
        name: String::from("branch-name"),
        remainder: String::from("branch-remainder"),
    }
    if choose {
        let moved: String = holder.name
        let observed: Usize = moved.len_bytes()
    }
}

async fn ready() -> () { }

pub async fn cancel_after_field_move() -> () {
    let holder: Holder = Holder {
        name: String::from("async-moved"),
        remainder: String::from("async-remainder"),
    }
    let moved: String = holder.name
    let observed: Usize = moved.len_bytes()
    let ignored: () = ready().await
}

pub component StateTransfer() {
    state text: String = String::from("state-initial")
    let set_holder: Holder = Holder {
        name: String::from("state-set-field"),
        remainder: String::from("state-set-remainder"),
    }
    let set_result: () = text.set(set_holder.name)
    let replace_holder: Holder = Holder {
        name: String::from("state-replace-field"),
        remainder: String::from("state-replace-remainder"),
    }
    let old: String = text.replace(replace_holder.name)
    view { Text(text: "not executed by this harness") }
}
"#;

    let compilation = compile(source, directory.join("fixture.o"), opt_level);
    let (mut c, _) = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect("partial-move fixture must emit C");
    assert!(
        c.contains("nx_ui_state_write_drop("),
        "supported partial-move State::set must use the drop-aware transfer path"
    );
    assert!(
        c.contains("nx_ui_state_read_untracked(") && c.contains("nx_ui_state_write("),
        "supported partial-move State::replace must preserve its read-then-write transfer"
    );
    let string_ty = compilation
        .verified
        .program()
        .types
        .all_types()
        .iter()
        .position(|ty| matches!(ty, MirTy::String))
        .expect("String type must be interned") as u32;
    instrument_string_drops(&mut c, string_ty);

    let async_parent = function(&compilation, "cancel_after_field_move");
    assert!(
        async_parent.async_frame.is_some(),
        "fixture must lower async"
    );
    instrument_pending_await(&mut c, async_parent);

    let branch = function(&compilation, "branch_cleanup");
    assert_eq!(branch.arg_count, 1, "branch helper takes one Bool");
    let branch_arg_ty = branch.locals[1].ty;
    let branch_arg_is_borrow = matches!(
        compilation.verified.program().types.get(branch_arg_ty),
        MirTy::Ref(_) | MirTy::MutRef(_)
    );
    let branch_false_arg = if branch_arg_is_borrow {
        "&branch_false"
    } else {
        "branch_false"
    };
    let branch_true_arg = if branch_arg_is_borrow {
        "&branch_true"
    } else {
        "branch_true"
    };
    let future_ty = async_parent
        .async_frame
        .as_ref()
        .expect("async frame")
        .future_ty;
    let future_c_name = format!("nx_fut_{}", future_ty.0);
    let future_drop = format!("nx_drop_{}", future_ty.0);
    let reinit_async_parent = function(&compilation, "cancel_after_reinit");
    assert!(
        reinit_async_parent.async_frame.is_some(),
        "reinit fixture must lower async"
    );
    instrument_pending_await(&mut c, reinit_async_parent);
    let reinit_future_ty = reinit_async_parent
        .async_frame
        .as_ref()
        .expect("reinit async frame")
        .future_ty;
    let reinit_future_c_name = format!("nx_fut_{}", reinit_future_ty.0);
    let reinit_future_drop = format!("nx_drop_{}", reinit_future_ty.0);
    let mut main = String::from("\nint main(void) {\n");
    for name in [
        "move_then_drop_remainder",
        "use_disjoint_sibling",
        "move_nested_field",
        "move_nested_subtree",
        "reinit_whole_local_after_partial_move",
        "reinit_projected_moved_leaf",
        "reinit_keeps_sibling_use",
    ] {
        let generated = &function(&compilation, name).mangled_name;
        let _ = writeln_main(&mut main, &format!("    {generated}();"));
    }
    main.push_str("    bool branch_false = false;\n    bool branch_true = true;\n");
    let _ = writeln_main(
        &mut main,
        &format!("    {}({branch_false_arg});", branch.mangled_name),
    );
    let _ = writeln_main(
        &mut main,
        &format!("    {}({branch_true_arg});", branch.mangled_name),
    );
    let reinit_branch = function(&compilation, "reinit_one_edge_only");
    assert_eq!(
        reinit_branch.arg_count, 1,
        "reinit branch helper takes one Bool"
    );
    let reinit_branch_arg_ty = reinit_branch.locals[1].ty;
    let reinit_branch_arg_is_borrow = matches!(
        compilation
            .verified
            .program()
            .types
            .get(reinit_branch_arg_ty),
        MirTy::Ref(_) | MirTy::MutRef(_)
    );
    let reinit_branch_false_arg = if reinit_branch_arg_is_borrow {
        "&branch_false"
    } else {
        "branch_false"
    };
    let reinit_branch_true_arg = if reinit_branch_arg_is_borrow {
        "&branch_true"
    } else {
        "branch_true"
    };
    let _ = writeln_main(
        &mut main,
        &format!(
            "    {}({reinit_branch_false_arg});",
            reinit_branch.mangled_name
        ),
    );
    let _ = writeln_main(
        &mut main,
        &format!(
            "    {}({reinit_branch_true_arg});",
            reinit_branch.mangled_name
        ),
    );
    main.push_str(&format!(
        "    {future_c_name} pending = {}();\n    if (pending.poll(pending.frame, false) != NX_UI_TASK_PENDING) return 11;\n    if (pending.poll(pending.frame, true) != NX_UI_TASK_READY) return 12;\n    {future_drop}(&pending);\n",
        async_parent.mangled_name
    ));
    main.push_str(&format!(
        "    {reinit_future_c_name} reinit_pending = {}();\n    if (reinit_pending.poll(reinit_pending.frame, false) != NX_UI_TASK_PENDING) return 13;\n    if (reinit_pending.poll(reinit_pending.frame, true) != NX_UI_TASK_READY) return 14;\n    {reinit_future_drop}(&reinit_pending);\n    return 0;\n}}\n",
        reinit_async_parent.mangled_name
    ));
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
    let drops: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("DROP|"))
        .collect();
    let expected = [
        "basic-moved",
        "basic-remainder",
        "sibling-moved",
        "sibling-remainder",
        "nested-moved",
        "nested-sibling",
        "nested-tail",
        "subtree-first",
        "subtree-second",
        "subtree-tail",
        "reinit-remainder",
        "reinit-moved",
        "reinit-new",
        "reinit-new-remainder",
        "reinit-proj-moved",
        "reinit-proj-new",
        "reinit-proj-remainder",
        "reinit-sib-moved",
        "reinit-sib-new",
        "reinit-sib-remainder",
        "branch-name",
        "branch-remainder",
        "branch-name",
        "branch-remainder",
        "reinit-branch-moved",
        "reinit-branch-remainder",
        "reinit-branch-moved",
        "reinit-branch-new",
        "reinit-branch-remainder",
        "async-moved",
        "async-remainder",
        "async-reinit-moved",
        "async-reinit-new",
        "async-reinit-remainder",
    ];
    let _ = fs::remove_dir_all(&directory);
    if !run.status.success() || drops != expected {
        return Err(format!(
            "sanitized partial-move fixture failed at {opt_name} ({}):\nexpected drops: {expected:?}\nactual drops: {drops:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            run.status
        ));
    }
    Ok(())
}

fn writeln_main(main: &mut String, line: &str) -> std::fmt::Result {
    use std::fmt::Write;
    writeln!(main, "{line}")
}

#[test]
fn partial_move_remainder_cleanup_is_exact_and_sanitizer_clean_at_o0_and_o2() {
    let mut failures = Vec::new();
    for opt_level in [OptLevel::O0, OptLevel::O2] {
        if let Err(error) = run_at("ownership_matrix", opt_level) {
            failures.push(error);
        }
    }
    assert!(
        failures.is_empty(),
        "partial-move remainder cleanup sanitizer matrix failed:\n{}",
        failures.join("\n---\n")
    );
}
