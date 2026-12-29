//! 13C-pending-future-impl-2 — `Handler::new_async` dispatch spawns the
//! handler frame on the owning instance's task scope (ADR-0056; PD-30
//! applied, PD-32..PD-35).
//!
//! Baseline behavior (pre-impl): `Handler::new_async(closure)` lowered to
//! `RuntimeOp::UnsupportedProfile { feature: "nxr-async", symbol:
//! "Handler::new_async" }` and the closure's `async move { … }` body lowered
//! to `RuntimeOp::UnsupportedProfile { symbol: "async block" }`; codegen
//! emitted E0801 and nothing was produced.
//!
//! These tests pin: the fail-before E0801 route is lifted under
//! `provides_ui()`; dispatch spawns on the instance scope (never inline); the
//! positive !Send capture pin; second-event-while-pending spawns a second
//! task (no superseding); unmount cancels the pending handler frame exactly
//! once (ASan+LSan); the `ui::spawn(async-block-argument)` vehicle (PD-34);
//! the async-block vehicle boundary stays closed; Compact/Pro twins.
//!
//! `nxr-core` keeps E0801 verbatim (native_tests.rs L663-class pins stay
//! green untargeted).
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenOptions, OverflowMode, RuntimeProfile, TargetSpec,
    discover_toolchain,
};
use nexa_codegen_c::emit_c11;
use nexa_diag::Diagnostics;
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{OptLevel, compile_hir_to_verified_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn tmp_dir(tag: &str) -> PathBuf {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nexa_handler_async_{tag}_{}_{}",
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn render(d: &Diagnostics, sources: &SourceMap) -> Vec<String> {
    d.as_slice().iter().map(|d| d.render(sources)).collect()
}

fn compile_nx(
    tag: &str,
    nx_source: &str,
    profile: RuntimeProfile,
    surface: Surface,
) -> Result<String, Vec<String>> {
    let dir = tmp_dir(&format!("emit_{tag}"));
    let obj = dir.join("out.o");
    let mut sources = SourceMap::new();
    let file = sources.add_file(PathBuf::from(format!("{tag}.nx")), nx_source.to_string());
    let parsed = parse(file, nx_source, surface);
    if parsed.diagnostics.has_errors() {
        let _ = fs::remove_dir_all(&dir);
        return Err(render(&parsed.diagnostics, &sources));
    }
    let analysis = analyze_full(
        vec![SourceUnit {
            file,
            module_path: Vec::new(),
            program: parsed.program,
        }],
        &mut sources,
        surface,
    );
    if analysis.diagnostics.has_errors() {
        let _ = fs::remove_dir_all(&dir);
        return Err(render(&analysis.diagnostics, &sources));
    }
    let (hir, hir_diags) = lower_to_hir(&analysis);
    if hir_diags.has_errors() {
        let _ = fs::remove_dir_all(&dir);
        return Err(render(&hir_diags, &sources));
    }
    let hir_ver = verify_hir(&hir);
    assert!(!hir_ver.has_errors(), "{:?}", hir_ver);
    let (verified, stats) =
        compile_hir_to_verified_mir(&hir, OptLevel::O0).expect("MIR verification failed");
    let mut options = CodegenOptions::for_host(obj, BuildProfile::Debug);
    options.artifact_kind = ArtifactKind::Object;
    options.opt_level = OptLevel::O0;
    options.overflow = OverflowMode::Checked;
    options.opt_stats = stats;
    options.runtime_profile = profile;
    let result = match emit_c11(&verified, &sources, &options) {
        Ok((c, _link)) => Ok(c),
        Err(diags) => Err(render(&diags, &sources)),
    };
    let _ = fs::remove_dir_all(&dir);
    result
}

fn compile_ok(tag: &str, nx_source: &str, profile: RuntimeProfile, surface: Surface) -> String {
    match compile_nx(tag, nx_source, profile, surface) {
        Ok(c) => c,
        Err(diags) => panic!("emit failed for {tag}:\n{}", diags.join("\n")),
    }
}

fn compile_and_run(tag: &str, c_source: &str) -> Output {
    let dir = tmp_dir(tag);
    let c_path = dir.join(format!("{tag}.c"));
    let bin = dir.join(tag);
    fs::write(&c_path, c_source).unwrap();

    let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let base_flags = [
        "-std=c11",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-Wno-unused-function",
        "-Wno-unused-label",
        "-Wno-unused-but-set-variable",
        "-Wno-unused-variable",
        "-Wno-unused-parameter",
        "-g",
    ];
    let sanitized = Command::new(&tc.cc)
        .args(base_flags)
        .args(["-fsanitize=address,leak", "-fno-omit-frame-pointer"])
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .output()
        .expect("invoke cc with ASan+LSan");
    let used_sanitizers = if sanitized.status.success() {
        true
    } else {
        let stderr = String::from_utf8_lossy(&sanitized.stderr);
        assert!(
            stderr.contains("asan")
                || stderr.contains("lsan")
                || stderr.contains("sanitizer")
                || stderr.contains("cannot find"),
            "generated C failed to compile:\n{stderr}"
        );
        let plain = Command::new(&tc.cc)
            .args(base_flags)
            .arg(&c_path)
            .arg("-o")
            .arg(&bin)
            .output()
            .expect("invoke cc plain fallback");
        assert!(
            plain.status.success(),
            "generated C plain fallback failed:\n{}",
            String::from_utf8_lossy(&plain.stderr)
        );
        false
    };
    let mut run = Command::new(&bin);
    if used_sanitizers {
        run.env("ASAN_OPTIONS", "detect_leaks=1:abort_on_error=1");
        run.env("LSAN_OPTIONS", "exitcode=23");
    }
    let out = run.output().expect("run generated ui driver");
    let _ = fs::remove_dir_all(&dir);
    out
}

fn run_ok(tag: &str, c_source: &str) -> String {
    let out = compile_and_run(tag, c_source);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        out.status.success(),
        "{tag} failed (status={:?}):\nstdout={stdout}\nstderr={stderr}",
        out.status.code()
    );
    assert!(
        !stderr.contains("AddressSanitizer") && !stderr.contains("LeakSanitizer"),
        "{tag}: sanitizer reported a problem\n{stderr}"
    );
    stdout
}

fn frames(stdout: &str) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut cur: Option<Vec<String>> = None;
    for line in stdout.lines() {
        if line.starts_with("FRAME ") {
            if let Some(f) = cur.take() {
                out.push(f);
            }
            cur = Some(Vec::new());
            continue;
        }
        if let Some(f) = cur.as_mut() {
            f.push(mask_handlers(line));
        }
    }
    if let Some(f) = cur {
        out.push(f);
    }
    out
}

fn mask_handlers(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find("<handler#") {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        match after.find('>') {
            Some(j) => {
                out.push_str("<handler>");
                rest = &after[j + 1..];
            }
            None => {
                out.push_str(after);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn tree_text(frame: &[String]) -> String {
    frame.join("\n")
}

/// Click "go": handler suspends 50 ms, then flips `remote` to `Ready`.
const READY_AFTER_CLICK: &str = r#"
use ui::State;
use std::time::Duration;
use nxr_async::sleep;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready,
}

pub component Card() {
    state remote: Remote = Remote::Loading

    view {
        Column(gap: 2.0) {
            match remote.get() {
                Remote::Loading => Text(text: "Loading"),
                Remote::Ready => Text(text: "Ready"),
            }
            Button(label: "go", on_click: move |_| async move {
                sleep(Duration::from_millis(50)).await
                remote.set(Remote::Ready)
            })
        }
    }
}
"#;

/// Pro twin of READY_AFTER_CLICK (STATE_MODEL §12).
const READY_AFTER_CLICK_PRO: &str = r#"
use ui::{State, ClickEvent};
use std::time::Duration;
use nxr_async::sleep;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready,
}

pub component Card() {
    state remote: Remote = Remote::Loading;

    view {
        Column(gap: 2.0) {
            match remote.get() {
                Remote::Loading => Text(text: "Loading"),
                Remote::Ready => Text(text: "Ready"),
            };
            Button(label: "go", on_click: move |e: ClickEvent| async move {
                let event_value: ClickEvent = e;
                sleep(Duration::from_millis(50)).await;
                remote.set(Remote::Ready);
            });
        };
    };
}
"#;

/// The handler advances `remote` one step per invocation, parking each task
/// on a `sleep(0)` so two clicks in consecutive frames both run.
const STEP_HANDLER: &str = r#"
use ui::State;
use std::time::Duration;
use nxr_async::sleep;

#[derive(Clone, Copy)]
enum Steps {
    Zero,
    One,
    Two,
}

pub component Card() {
    state steps: Steps = Steps::Zero

    view {
        Column(gap: 2.0) {
            match steps.get() {
                Steps::Zero => Text(text: "Zero"),
                Steps::One => Text(text: "One"),
                Steps::Two => Text(text: "Two"),
            }
            Button(label: "step", on_click: move |_| async move {
                sleep(Duration::from_millis(0)).await
                match steps.get() {
                    Steps::Zero => steps.set(Steps::One),
                    Steps::One => steps.set(Steps::Two),
                    Steps::Two => steps.set(Steps::Two),
                }
            })
        }
    }
}
"#;

/// Host that unmounts the card while a handler task is pending (hide button).
const CANCEL_HOST: &str = r#"
use ui::State;
use std::time::Duration;
use nxr_async::sleep;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready,
}

pub component Card() {
    state remote: Remote = Remote::Loading

    view {
        Column(gap: 2.0) {
            match remote.get() {
                Remote::Loading => Text(text: "Loading"),
                Remote::Ready => Text(text: "Ready"),
            }
            Button(label: "go", on_click: move |_| async move {
                sleep(Duration::from_millis(5000)).await
                remote.set(Remote::Ready)
            })
        }
    }
}

pub component Host() {
    state show: Bool = true

    view {
        Column(gap: 2.0) {
            Button(label: "hide", on_click: move |_| show.set(false))
            if show.get() {
                Card()
            }
        }
    }
}
"#;

/// Direct async-block argument to `ui::spawn` (PD-34 vehicle 2).
const SPAWN_BLOCK_DIRECT: &str = r#"
use ui::State;
use std::time::Duration;
use nxr_async::sleep;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready,
}

pub component Card() {
    state remote: Remote = Remote::Loading

    on mount {
        ui::spawn(async move {
            sleep(Duration::from_millis(50)).await
            remote.set(Remote::Ready)
        })
    }

    view {
        Column(gap: 2.0) {
            match remote.get() {
                Remote::Loading => Text(text: "Loading"),
                Remote::Ready => Text(text: "Ready"),
            }
        }
    }
}
"#;

/// Async blocks that are *not* a lowering vehicle stay rejected (PD-34):
/// the inner block is framed only under the vehicle rule, and an async fn
/// body is not one.
const BLOCK_OUTSIDE_VEHICLE: &str = r#"
use std::time::Duration;
use nxr_async::sleep;

async fn probe() -> I32 {
    let x = async move {
        sleep(Duration::from_millis(1)).await
        7
    };
    x.await
}

fn entry() -> I32 {
    0
}
"#;

const CARD_ROOT: &str = r#"
static uint64_t render_root(nx_ui_component_id ctx, void *env) {
    (void)env;
    return nx_u_Card(ctx);
}
"#;

const HOST_ROOT: &str = r#"
static uint64_t render_root(nx_ui_component_id ctx, void *env) {
    (void)env;
    return nx_u_Host(ctx);
}
"#;

/// Scripted pump: ~15 ms per frame so the 50 ms timer fires mid-run, and
/// no-op events keep `nx_ui_run` alive for a fixed number of frames.
const PUMP_15MS: &str = r#"
#include <assert.h>
#include <time.h>
static uint64_t find_button(uint64_t node, const char *label);
typedef struct { const char *label; int noop; } step_t;
static const step_t *g_steps;
static size_t g_nsteps;
static size_t g_frame;
static uint64_t find_button(uint64_t node, const char *label) {
    const nx_ui_node_rec *rec = nxui_node(node);
    if (!rec) return 0;
    if (strcmp(rec->kind, "Button") == 0) {
        for (size_t i = 0; i < rec->nprops; i++) {
            const nx_ui_prop *p = &rec->props[i];
            if (p->kind == NX_UIV_STR && strcmp(p->name, "label") == 0 &&
                p->v.s.len == strlen(label) &&
                memcmp(p->v.s.ptr, label, p->v.s.len) == 0) {
                return node;
            }
        }
    }
    for (size_t i = 0; i < rec->nchildren; i++) {
        uint64_t f = find_button(rec->children[i], label);
        if (f != 0) return f;
    }
    return 0;
}
static int pump(void *host, nx_ui_event *out) {
    struct timespec ts = { 0, 15000000 };
    (void)host;
    nanosleep(&ts, NULL);
    printf("FRAME %zu\n", g_frame);
    nx_ui_dump(nx_ui_tree_root());
    printf("DIRTY %zu\n", nx_ui_dirty_count());
    if (g_frame >= g_nsteps) return 0;
    const step_t *s = &g_steps[g_frame++];
    uint64_t zero = 0;
    if (s->noop) {
        *out = nx_ui_event_make(0, "on_click", &zero, sizeof zero, NULL);
        return 1;
    }
    uint64_t btn = find_button(nx_ui_tree_root(), s->label);
    assert(btn != 0);
    *out = nx_ui_event_make(btn, "on_click", &zero, sizeof zero, NULL);
    return 1;
}
"#;

fn timer_driver(c: &str, steps: &[(&'static str, bool)], root_render: &str) -> String {
    let mut step_lines = String::new();
    for (label, noop) in steps {
        step_lines.push_str(&format!(
            "    {{ \"{}\", {} }},\n",
            label,
            if *noop { 1 } else { 0 }
        ));
    }
    let mut out = String::from(c);
    out.push_str(PUMP_15MS);
    out.push_str(&format!(
        "static const step_t g_script[] = {{\n{step_lines}}};\n"
    ));
    out.push_str(root_render);
    out.push_str("int main(void) {\n    g_steps = g_script;\n    g_nsteps = sizeof g_script / sizeof g_script[0];\n    uint64_t root = nx_ui_context_root();\n    int rc = nx_ui_run(root, render_root, NULL, NULL, 0, pump, NULL);\n    assert(rc == 0);\n    printf(\"DRIVER_OK\\n\");\n    return 0;\n}\n");
    out
}

#[test]
fn e2e_click_async_handler_sets_state() {
    let c = compile_ok(
        "click_async",
        READY_AFTER_CLICK,
        RuntimeProfile::Server,
        Surface::Mixed,
    );
    assert!(
        c.contains("nx_ui_handler_new_erased_async"),
        "async handler registration must be wired:\n{c}"
    );
    assert!(
        c.contains("nx_ui_spawn("),
        "async handler must spawn on the instance scope:\n{c}"
    );
    let steps = vec![("", true); 9];
    let mut scripted = vec![("", true)];
    scripted.push(("go", false));
    scripted.extend(steps);
    let src = timer_driver(&c, &scripted, CARD_ROOT);
    let stdout = run_ok("click_async", &src);
    let f = frames(&stdout);
    let first_ready = f
        .iter()
        .position(|frame| tree_text(frame).contains("Ready"))
        .unwrap_or_else(|| panic!("async handler never fired:\n{stdout}"));
    assert!(
        first_ready >= 1,
        "Ready must not appear before the click is dispatched:\n{stdout}"
    );
    for (i, frame) in f.iter().enumerate().take(first_ready) {
        let t = tree_text(frame);
        assert!(
            t.contains("Loading") && !t.contains("Ready"),
            "frame {i} must still show Loading:\n{t}"
        );
    }
    assert!(
        tree_text(&f[f.len() - 1]).contains("Ready"),
        "final frame must show Ready:\n{stdout}"
    );
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

#[test]
fn async_handler_dispatch_spawns_on_instance_scope() {
    let c = compile_ok(
        "dispatch_spawn",
        READY_AFTER_CLICK,
        RuntimeProfile::Server,
        Surface::Mixed,
    );
    // Spawn-only registration: the async entry is a spawn adapter and the
    // dispatcher hands it the event (never an inline call).  The embedded
    // C runtime text is part of `c`, so checks here must match the exact
    // emitted call-site shapes rather than plain identifiers.
    assert!(c.contains("_nx_handler_spawn_async_"), "{c}");
    assert!(
        c.contains("= nx_ui_handler_new_erased_async(_nx_handler_spawn_async_"),
        "async handler must register through the async entry:\n{c}"
    );
    // The async entry must not route through the synchronous call ABI
    // (emitted call sites carry the `(void *)&(` argument form; the C
    // runtime's own dispatch text does not).
    assert!(
        !c.contains("nx_ui_handler_call((void *)&("),
        "async handler must not be invoked inline:\n{c}"
    );
    assert!(
        !c.contains("nx_ui_handler_call_with_drop((void *)&("),
        "async handler must not be invoked inline:\n{c}"
    );
}

#[test]
fn async_handler_capture_state_ok() {
    // Positive !Send pin: the handler captures `State<Remote>` (a !Send
    // handle) and dispatches fine on the UI executor (ADR-0057 / PD-31
    // Option A extended). If this compiles and runs, the capture rule holds.
    let c = compile_ok(
        "capture_state",
        READY_AFTER_CLICK,
        RuntimeProfile::Server,
        Surface::Mixed,
    );
    let steps = vec![
        ("go", false),
        ("", true),
        ("", true),
        ("", true),
        ("", true),
        ("", true),
    ];
    let src = timer_driver(&c, &steps, CARD_ROOT);
    let stdout = run_ok("capture_state", &src);
    assert!(stdout.contains("Ready"), "{stdout}");
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

#[test]
fn second_event_while_pending_spawns_second_task() {
    // Re-entrancy (PD-33): a click dispatched while an earlier handler task
    // is pending spawns a second task; nothing is serialized or superseded.
    let c = compile_ok(
        "second_task",
        STEP_HANDLER,
        RuntimeProfile::Server,
        Surface::Mixed,
    );
    // Double-click: two frames dispatch two clicks before either task runs.
    let steps = vec![
        ("step", false),
        ("step", false),
        ("", true),
        ("", true),
        ("", true),
        ("", true),
        ("", true),
        ("", true),
    ];
    let src = timer_driver(&c, &steps, CARD_ROOT);
    let stdout = run_ok("second_task_double", &src);
    assert!(
        tree_text(&frames(&stdout)[frames(&stdout).len() - 1]).contains("Two"),
        "two pending handler tasks must both run:\n{stdout}"
    );
    // Single click control: exactly one task runs.
    let steps = vec![
        ("step", false),
        ("", true),
        ("", true),
        ("", true),
        ("", true),
        ("", true),
    ];
    let src = timer_driver(&c, &steps, CARD_ROOT);
    let stdout = run_ok("second_task_single", &src);
    let last = tree_text(&frames(&stdout)[frames(&stdout).len() - 1]);
    assert!(
        last.contains("One"),
        "single click must advance exactly one step:\n{stdout}"
    );
    assert!(
        !last.contains("Two"),
        "single click must not advance twice:\n{stdout}"
    );
}

#[test]
fn unmount_cancels_pending_handler_frame_once() {
    let c = compile_ok(
        "handler_cancel",
        CANCEL_HOST,
        RuntimeProfile::Server,
        Surface::Mixed,
    );
    assert!(
        c.contains("= nx_ui_handler_new_erased_async(_nx_handler_spawn_async_"),
        "{c}"
    );
    // Frame 0: click go (handler suspends 5 s); frame 1: hide -> the card
    // unmounts with the handler task pending; ASan+LSan then verify the
    // frame is dropped exactly once and nothing leaks.
    let steps = vec![
        ("go", false),
        ("hide", false),
        ("", true),
        ("", true),
        ("", true),
        ("", true),
    ];
    let src = timer_driver(&c, &steps, HOST_ROOT);
    let stdout = run_ok("handler_cancel", &src);
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
    assert!(
        !stdout.contains("Ready"),
        "detached write must not render:\n{stdout}"
    );
}

#[test]
fn spawn_async_block_argument_vehicle_compiles_and_runs() {
    // PD-34 vehicle 2: `ui::spawn(async move { … })` framed by impl-2.
    let c = compile_ok(
        "spawn_block",
        SPAWN_BLOCK_DIRECT,
        RuntimeProfile::Server,
        Surface::Mixed,
    );
    let steps = vec![("", true); 9];
    let src = timer_driver(&c, &steps, CARD_ROOT);
    let stdout = run_ok("spawn_block", &src);
    assert!(stdout.contains("Ready"), "{stdout}");
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

const ASYNC_CLOSURE_OUTSIDE_VEHICLE: &str = r#"
use ui::State;
use std::time::Duration;
use nxr_async::sleep;

fn apply<T>(f: T) -> () {
    ()
}

pub component Card() {
    state n: I32 = 0

    on mount {
        apply(move |_| async move {
            sleep(Duration::from_millis(1)).await
            n.set(n.get() + 1)
        })
    }

    view {
        Text(text: "x")
    }
}
"#;

/// PD-34: an async closure outside the two vehicles is not a lowering
/// vehicle. Inexpressible at the source level today: the unconstrained
/// generic call is rejected with E0901 at HIR lowering (E0202 for the bare
/// `let` form; `Future` is unnameable, so no parameter annotation can
/// express it either). The MIR additionally refuses to frame async blocks
/// inside any non-rule-H `Future`-returning closure (the `rule_h` gate), as
/// defense in depth.
#[test]
fn async_closure_outside_vehicles_rejected() {
    let err = compile_nx(
        "async_closure_outside_vehicle",
        ASYNC_CLOSURE_OUTSIDE_VEHICLE,
        RuntimeProfile::Server,
        Surface::Mixed,
    )
    .expect_err("an async closure outside a PD-34 vehicle must stay rejected");
    assert!(
        err.iter()
            .any(|m| m.contains("E0901") || m.contains("E0202") || m.contains("E0801")),
        "{err:?}"
    );
}

#[test]
fn async_block_outside_vehicle_rejected_e0801() {
    let err = compile_nx(
        "block_outside_vehicle",
        BLOCK_OUTSIDE_VEHICLE,
        RuntimeProfile::Server,
        Surface::Mixed,
    )
    .expect_err("an async block outside a PD-34 vehicle must stay E0801");
    assert!(err.iter().any(|m| m.contains("E0801")), "{err:?}");
}

#[test]
fn core_profile_still_rejects_async_handler_with_e0801() {
    let err = compile_nx(
        "handler_core_rejected",
        READY_AFTER_CLICK,
        RuntimeProfile::Core,
        Surface::Mixed,
    )
    .expect_err("core profile must reject the async-handler path with E0801");
    assert!(err.iter().any(|m| m.contains("E0801")), "{err:?}");
}

#[test]
fn sync_handler_program_has_no_async_spawn_glue() {
    // Control: a synchronous handler program's C contains no async-handler
    // glue (sync dispatch is byte-identical by construction).
    const SYNC_HANDLER: &str = r#"
use ui::State;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready,
}

pub component Card() {
    state remote: Remote = Remote::Loading

    view {
        Column(gap: 2.0) {
            match remote.get() {
                Remote::Loading => Text(text: "Loading"),
                Remote::Ready => Text(text: "Ready"),
            }
            Button(label: "go", on_click: move |_| remote.set(Remote::Ready))
        }
    }
}
"#;
    let c = compile_ok(
        "sync_control",
        SYNC_HANDLER,
        RuntimeProfile::Server,
        Surface::Mixed,
    );
    assert!(
        !c.contains("= nx_ui_handler_new_erased_async(_nx_handler_spawn_async_"),
        "sync program must not register an async entry:\n{c}"
    );
    assert!(!c.contains("_nx_handler_spawn_async_"), "{c}");
}

#[test]
fn async_handler_compact_and_pro_traces_are_equivalent() {
    // STATE_MODEL §12: the Pro twin of the async-handler sample produces the
    // same observable trace as the Compact source.
    let steps = vec![
        ("go", false),
        ("", true),
        ("", true),
        ("", true),
        ("", true),
        ("", true),
    ];
    let cc = compile_ok(
        "twin_compact",
        READY_AFTER_CLICK,
        RuntimeProfile::Server,
        Surface::Mixed,
    );
    let cp = compile_ok(
        "twin_pro",
        READY_AFTER_CLICK_PRO,
        RuntimeProfile::Server,
        Surface::Pro,
    );
    let oc = run_ok("twin_compact", &timer_driver(&cc, &steps, CARD_ROOT));
    let op = run_ok("twin_pro", &timer_driver(&cp, &steps, CARD_ROOT));
    assert_eq!(frames(&oc), frames(&op), "compact:\n{oc}\npro:\n{op}");
    assert!(op.contains("DRIVER_OK"), "{op}");
}
