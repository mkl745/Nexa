//! P0.3 generated-C regressions for consumed State closure environments.
//!
//! The fixtures instrument owned String destruction inside nested `Probe`
//! captures and run with ASan, UBSan, and LSan enabled. Exact counters catch
//! missing cleanup as well as double drops when a whole capture moves out.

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
    probe_c_name: String,
    probe_text_field: usize,
    string_ty: u32,
}

fn compile(source: &str, output: PathBuf, opt_level: OptLevel) -> Compilation {
    let mut sources = SourceMap::new();
    let file = sources.add_file(
        PathBuf::from("state_one_shot_cleanup.nx"),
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
        .expect("MIR verification failed for State closure cleanup fixture");
    let (probe_c_name, probe_text_field) = {
        let probe = verified
            .program()
            .types
            .adts
            .iter()
            .find(|adt| adt.display_name == "Probe")
            .expect("Probe type must be present in monomorphized MIR");
        let text_field = probe
            .fields
            .iter()
            .position(|field| field.name == "text")
            .expect("Probe must contain its owned String field");
        (probe.c_name.clone(), text_field)
    };
    let string_ty = verified
        .program()
        .types
        .all_types()
        .iter()
        .position(|ty| matches!(ty, MirTy::String))
        .expect("String type must be present in monomorphized MIR") as u32;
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
        probe_c_name,
        probe_text_field,
        string_ty,
    }
}

fn probe_init(c_name: &str, field: usize, text: &str) -> String {
    format!(
        "{c_name} _probe = {{0}}; _probe.f{field} = nx_string_from_str((nx_str){{ (const uint8_t *)\"{text}\", {}u }});",
        text.len()
    )
}

fn instrument_string_drops(c: &mut String, string_ty: u32) {
    let signature = format!("static void nx_drop_{string_ty}(nx_string *p) {{");
    let original = format!("{signature}\n    if (p == NULL) return;\n    nx_string_drop(p);\n}}");
    let instrumented = format!(
        "{signature}\n    if (p == NULL) return;\n    if (p->ptr != NULL) {{\n        printf(\"DROP|%u\\n\", ++g_drop_count);\n        printf(\"STR|\");\n        fwrite(p->ptr, 1, p->len, stdout);\n        putchar('\\n');\n    }}\n    nx_string_drop(p);\n}}"
    );
    assert!(
        c.contains(&original),
        "String drop helper missing from generated C"
    );
    let helper_at = c.find(&signature).expect("String drop helper signature");
    c.insert_str(helper_at, "static unsigned g_drop_count = 0;\n");
    *c = c.replacen(&original, &instrumented, 1);
}

fn run_c_at(
    tag: &str,
    source: &str,
    append_main: &impl Fn(&Compilation) -> String,
    expected_drops: usize,
    marker_order: Option<(&str, &str)>,
    opt_level: OptLevel,
) -> Result<(String, String), String> {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let optimization = match opt_level {
        OptLevel::O0 => "o0",
        OptLevel::O2 => "o2",
        _ => unreachable!("P0.3 sanitizer matrix uses O0 and O2"),
    };
    let directory = std::env::temp_dir().join(format!(
        "nexa_state_one_shot_{tag}_{optimization}_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    let compilation = compile(source, directory.join("component.o"), opt_level);
    let (mut c, _) = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect("P0.3 closure fixture must emit C");
    instrument_string_drops(&mut c, compilation.string_ty);
    c.push('\n');
    c.push_str(&append_main(&compilation));
    let c_path = directory.join("component.c");
    fs::write(&c_path, &c).unwrap();
    let binary = directory.join("component");
    let toolchain = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let c_opt = match opt_level {
        OptLevel::O0 => "-O0",
        OptLevel::O2 => "-O2",
        _ => unreachable!("P0.3 sanitizer matrix uses O0 and O2"),
    };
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
    assert!(
        compiled.status.success(),
        "sanitized {tag} {optimization} C build failed:\n{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let run = Command::new(&binary)
        .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
        .env("LSAN_OPTIONS", "exitcode=23")
        .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
        .output()
        .expect("failed to run sanitized C fixture");
    let stdout = String::from_utf8_lossy(&run.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&run.stderr);
    let drops: Vec<u32> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("DROP|")?.parse().ok())
        .collect();
    let expected: Vec<u32> = (1..=expected_drops as u32).collect();
    let mut failures = Vec::new();
    if !run.status.success() {
        failures.push(format!("process exit status: {}", run.status));
    }
    if drops != expected {
        failures.push(format!(
            "exact drop counter was {drops:?}; expected {expected:?}"
        ));
    }
    if let Some((before, after)) = marker_order {
        match (
            stdout.find(before),
            stdout.find("DROP|"),
            stdout.find(after),
        ) {
            (Some(before_at), Some(drop_at), Some(after_at))
                if before_at < drop_at && drop_at < after_at => {}
            _ => failures.push(format!(
                "drop was not between lifecycle markers {before:?} and {after:?}"
            )),
        }
    }
    if !failures.is_empty() {
        return Err(format!(
            "sanitized {tag} {optimization} failed: {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            failures.join("; ")
        ));
    }
    let _ = fs::remove_dir_all(directory);
    Ok((c, stdout))
}

fn run_c(
    tag: &str,
    source: &str,
    append_main: impl Fn(&Compilation) -> String,
    expected_drops: usize,
    marker_order: Option<(&str, &str)>,
) -> Vec<String> {
    let mut outputs = Vec::new();
    let mut failures = Vec::new();
    for opt_level in [OptLevel::O0, OptLevel::O2] {
        match run_c_at(
            tag,
            source,
            &append_main,
            expected_drops,
            marker_order,
            opt_level,
        ) {
            Ok((c, _)) => outputs.push(c),
            Err(error) => failures.push(error),
        }
    }
    assert!(
        failures.is_empty(),
        "P0.3 sanitizer matrix failed:\n{}",
        failures.join("\n---\n")
    );
    outputs
}

fn run_c_capture(
    tag: &str,
    source: &str,
    append_main: impl Fn(&Compilation) -> String,
    expected_drops: usize,
) -> (Vec<String>, Vec<String>) {
    let mut outputs = Vec::new();
    let mut stdouts = Vec::new();
    let mut failures = Vec::new();
    for opt_level in [OptLevel::O0, OptLevel::O2] {
        match run_c_at(tag, source, &append_main, expected_drops, None, opt_level) {
            Ok((c, stdout)) => {
                outputs.push(c);
                stdouts.push(stdout);
            }
            Err(error) => failures.push(error),
        }
    }
    assert!(
        failures.is_empty(),
        "P0.3 sanitizer matrix failed:\n{}",
        failures.join("\n---\n")
    );
    (outputs, stdouts)
}

const PROBE: &str = r#"
use ui::State;
pub struct Probe { text: String }
"#;

#[test]
fn one_shot_state_closures_drop_fresh_skipped_moved_and_remaining_captures() {
    let source = format!(
        r#"{PROBE}
fn run_with_capture_transfer(slot: State<I32>) -> () {{
    let left: Probe = Probe {{ text: String::from("with-left") }}
    let right: Probe = Probe {{ text: String::from("with-right") }}
    let selected: Probe = slot.with(move |v| {{
        if *v == 1 {{ left }} else {{ right }}
    }})
    let selected_length: Usize = selected.text.len_bytes()
    return;
}}

fn run_update_early_exit(slot: State<I32>) -> () {{
    let moved_capture: Probe = Probe {{ text: String::from("update-early-moved") }}
    let remaining_capture: Probe = Probe {{ text: String::from("update-early-remaining") }}
    let result: () = slot.update(move |v| {{
        let moved: Probe = moved_capture
        let moved_length: Usize = moved.text.len_bytes()
        let remaining_length: Usize = remaining_capture.text.len_bytes()
        if *v == 1 {{
            *v += 1;
        }} else {{
            *v += (moved_length + remaining_length) as I32;
        }}
    }})
    return;
}}

fn run_update_normal_return(slot: State<I32>) -> () {{
    let moved_capture: Probe = Probe {{ text: String::from("update-normal-moved") }}
    let remaining_capture: Probe = Probe {{ text: String::from("update-normal-remaining") }}
    let result: () = slot.update(move |v| {{
        let moved: Probe = moved_capture
        let moved_length: Usize = moved.text.len_bytes()
        let remaining_length: Usize = remaining_capture.text.len_bytes()
        *v += (moved_length + remaining_length) as I32
    }})
}}

pub component StateClosureCleanup(take seed: Probe) {{
    state n: I32 = seed.text.len_bytes() as I32
    let first_with: () = run_with_capture_transfer(n)
    on mount {{
        let early_update: () = run_update_early_exit(n)
        let normal_update: () = run_update_normal_return(n)
        let after_update_with: () = run_with_capture_transfer(n)
    }}
    view {{ Text(text: "one-shot-cleanup") }}
}}
"#
    );
    run_c(
        "state_ops",
        &source,
        |compilation| {
            format!(
                r#"
int main(void) {{
    uint64_t root = nx_ui_context_root();
    {{ {seed1} (void)nx_u_StateClosureCleanup(root, _probe); }}
    nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);
    nx_ui_hook_clear(root, NX_UI_HOOK_MOUNT);
    {{ {seed2} (void)nx_u_StateClosureCleanup(root, _probe); }}
    nx_ui_tree_shutdown();
    fflush(stdout);
    return 0;
}}
"#,
                seed1 = probe_init(&compilation.probe_c_name, compilation.probe_text_field, "x"),
                seed2 = probe_init(
                    &compilation.probe_c_name,
                    compilation.probe_text_field,
                    "second-seed"
                ),
            )
        },
        12,
        None,
    );
}

#[test]
fn static_submoves_from_captures_release_moved_and_remainder_exactly_once() {
    let source = format!(
        r#"{PROBE}
pub struct Bundle {{ destination: Probe, remainder: Probe }}
pub struct NestedBundle {{ inner: Bundle, tail: Probe }}

fn run_with_submove(slot: State<I32>) -> Usize {{
    let captured: Bundle = Bundle {{
        destination: Probe {{ text: String::from("with-destination") }},
        remainder: Probe {{ text: String::from("with-remainder") }},
    }}
    let moved: Probe = slot.with(move |v| {{
        let destination: Probe = captured.destination
        if *v == 1 {{ destination }} else {{ destination }}
    }})
    let moved_length: Usize = moved.text.len_bytes()
    moved_length
}}

fn run_update_submove_early_return(slot: State<I32>) -> () {{
    let captured: Bundle = Bundle {{
        destination: Probe {{ text: String::from("update-destination") }},
        remainder: Probe {{ text: String::from("update-remainder") }},
    }}
    let result: () = slot.update(move |v| {{
        let destination: Probe = captured.destination
        let destination_length: Usize = destination.text.len_bytes()
        if *v == 1 {{
            *v += 1;
            return;
        }}
        let remainder_length: Usize = captured.remainder.text.len_bytes()
        *v += (destination_length + remainder_length) as I32
    }})
    result
}}

fn run_nested_with_submove(slot: State<I32>) -> Usize {{
    let captured: NestedBundle = NestedBundle {{
        inner: Bundle {{
            destination: Probe {{ text: String::from("nested-destination") }},
            remainder: Probe {{ text: String::from("nested-remainder") }},
        }},
        tail: Probe {{ text: String::from("nested-tail") }},
    }}
    let moved: Probe = slot.with(move |_| {{
        let destination: Probe = captured.inner.destination
        destination
    }})
    let moved_length: Usize = moved.text.len_bytes()
    moved_length
}}

pub component CaptureSubmoveCleanup(take seed: Probe) {{
    state n: I32 = seed.text.len_bytes() as I32
    on mount {{
        let with_length: Usize = run_with_submove(n)
        let update_result: () = run_update_submove_early_return(n)
        let nested_length: Usize = run_nested_with_submove(n)
    }}
    view {{ Text(text: "capture-submove") }}
}}
"#
    );
    let (outputs, stdouts) = run_c_capture(
        "capture_submoves",
        &source,
        |compilation| {
            format!(
                r#"
int main(void) {{
    uint64_t root = nx_ui_context_root();
    {{ {seed1} (void)nx_u_CaptureSubmoveCleanup(root, _probe); }}
    nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);
    nx_ui_hook_clear(root, NX_UI_HOOK_MOUNT);
    {{ {seed2} (void)nx_u_CaptureSubmoveCleanup(root, _probe); }}
    nx_ui_tree_shutdown();
    fflush(stdout);
    return 0;
}}
"#,
                seed1 = probe_init(&compilation.probe_c_name, compilation.probe_text_field, "x"),
                seed2 = probe_init(
                    &compilation.probe_c_name,
                    compilation.probe_text_field,
                    "second-seed"
                ),
            )
        },
        9,
    );
    assert_eq!(outputs.len(), 2);
    for stdout in stdouts {
        for marker in [
            "STR|with-destination",
            "STR|update-destination",
            "STR|nested-destination",
        ] {
            assert_eq!(
                stdout.matches(marker).count(),
                1,
                "moved subtree {marker} must drop exactly once\n{stdout}"
            );
        }
        for marker in [
            "STR|with-remainder",
            "STR|update-remainder",
            "STR|nested-remainder",
            "STR|nested-tail",
        ] {
            assert_eq!(
                stdout.matches(marker).count(),
                1,
                "capture remainder {marker} must drop exactly once\n{stdout}"
            );
        }
    }
}

#[test]
fn partial_moves_inside_nested_captures_remain_fenced() {
    let source = format!(
        r#"{PROBE}
use std::memory::Box;

pub struct BoxedProbe {{ boxed: Box<String> }}
pub struct Wrapper {{ inner: BoxedProbe }}

pub fn keep_probe_monomorphic(take seed: Probe) -> Usize {{
    seed.text.len_bytes()
}}

fn reject_partial_move(slot: State<I32>) -> Usize {{
    let captured: Wrapper = Wrapper {{
        inner: BoxedProbe {{ boxed: Box::new(String::from("partial-capture")) }},
    }}
    let result: Usize = slot.with(move |_| {{
        let text: String = *captured.inner.boxed
        text.len_bytes()
    }})
    result
}}
"#
    );
    let directory = std::env::temp_dir().join(format!(
        "nexa_state_one_shot_partial_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).unwrap();
    let compilation = compile(&source, directory.join("partial.o"), OptLevel::O0);
    let diagnostics = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect_err("moving a nested field out of a capture must remain fenced");
    assert!(
        diagnostics.as_slice().iter().any(|diagnostic| {
            diagnostic.message.contains(
                "E0920: partial moves from a closure-environment capture remain unsupported",
            )
        }),
        "{diagnostics:?}"
    );
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn persistent_hook_environment_remains_owned_until_runtime_clear() {
    let source = format!(
        r#"{PROBE}
pub component PersistentHook(take probe: Probe) {{
    on mount {{
        let seen: Usize = probe.text.len_bytes()
    }}
    view {{ Text(text: "persistent-hook") }}
}}
"#
    );
    let outputs = run_c(
        "persistent_hook",
        &source,
        |compilation| {
            format!(
                r#"
int main(void) {{
    uint64_t root = nx_ui_context_root();
    {probe}
    (void)nx_u_PersistentHook(root, _probe);
    puts("BEFORE_HOOK_CLEAR");
    nx_ui_hook_clear(root, NX_UI_HOOK_MOUNT);
    puts("AFTER_HOOK_CLEAR");
    nx_ui_tree_shutdown();
    fflush(stdout);
    return 0;
}}
"#,
                probe = probe_init(
                    &compilation.probe_c_name,
                    compilation.probe_text_field,
                    "persistent-hook",
                ),
            )
        },
        1,
        Some(("BEFORE_HOOK_CLEAR", "AFTER_HOOK_CLEAR")),
    );
    assert_eq!(outputs.len(), 2);
}

#[test]
fn persistent_handler_environment_remains_owned_until_handle_release() {
    let source = format!(
        r#"{PROBE}
use ui::Handler;
pub fn make_persistent_handler(take probe: Probe) -> Handler<()> {{
    Handler::new(move |_| {{
        let seen: Usize = probe.text.len_bytes()
    }})
}}
"#
    );
    let outputs = run_c(
        "persistent_handler",
        &source,
        |compilation| {
            let function = compilation
                .verified
                .program()
                .functions
                .iter()
                .find(|function| function.source_name == "make_persistent_handler")
                .expect("persistent Handler factory function");
            format!(
                r#"
int main(void) {{
    {probe}
    uint64_t handle = {function_name}(_probe);
    puts("BEFORE_HANDLER_DROP");
    nx_ui_handler_drop(handle);
    puts("AFTER_HANDLER_DROP");
    fflush(stdout);
    return 0;
}}
"#,
                probe = probe_init(
                    &compilation.probe_c_name,
                    compilation.probe_text_field,
                    "persistent-handler",
                ),
                function_name = function.mangled_name,
            )
        },
        1,
        Some(("BEFORE_HANDLER_DROP", "AFTER_HANDLER_DROP")),
    );
    assert_eq!(outputs.len(), 2);
}
