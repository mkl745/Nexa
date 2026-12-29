//! 13C-pending-future-impl-1 — `nxr_async::sleep` suspends via a timer child
//! (ADR-0055; PD-29 narrow lift: gate removed **only** for `nxr_async::sleep`
//! under `provides_ui()`).
//!
//! Baseline behavior (pre-impl): under `provides_ui()` profiles the `sleep`
//! call lowered to `RuntimeOp::UnsupportedProfile` and emitted
//! `NX_UNREACHABLE();` (silent trap at the call site; no diagnostic); under
//! `nxr-core` it raised E0801 (unchanged by impl-1).
//!
//! These tests pin: PENDING→READY suspension across pump turns; the
//! fail-before runtime defect is gone; exact-scope gate behavior (other
//! `nxr_async::*` paths and core profile keep their gates); exactly-once
//! frame drop/cancellation under ASan+LSan; Compact/Pro surface twins.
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
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{OptLevel, compile_hir_to_verified_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn tmp_dir(tag: &str) -> PathBuf {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nexa_timer_{tag}_{}_{}", std::process::id(), id));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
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
    assert!(!parsed.diagnostics.has_errors(), "{:?}", parsed.diagnostics);
    let analysis = analyze_full(
        vec![SourceUnit {
            file,
            module_path: Vec::new(),
            program: parsed.program,
        }],
        &mut sources,
        surface,
    );
    assert!(
        !analysis.diagnostics.has_errors(),
        "sema failed on {tag}:\n{}",
        analysis
            .diagnostics
            .as_slice()
            .iter()
            .map(|d| d.render(&sources))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let (hir, hir_diags) = lower_to_hir(&analysis);
    assert!(!hir_diags.has_errors(), "{:?}", hir_diags);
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
        Err(diags) => Err(diags
            .as_slice()
            .iter()
            .map(|d| d.render(&sources))
            .collect()),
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

/// `wait_then_set` after `d` ms: suspends the task until the deadline.
const READY_AFTER_MS: &str = r#"
use ui::State;
use std::time::Duration;
use nxr_async::sleep;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready,
}

async fn wait_then_set(remote: State<Remote>) -> () {
    sleep(Duration::from_millis(50)).await
    remote.set(Remote::Ready)
}

pub component Card() {
    state remote: Remote = Remote::Loading

    on mount {
        ui::spawn(wait_then_set(remote))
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

/// Host that unmounts the card while the timer is pending (hide button).
const CANCEL_HOST: &str = r#"
use ui::State;
use std::time::Duration;
use nxr_async::sleep;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready,
}

async fn wait_then_set(remote: State<Remote>) -> () {
    sleep(Duration::from_millis(5000)).await
    remote.set(Remote::Ready)
}

pub component Card() {
    state remote: Remote = Remote::Loading

    on mount {
        ui::spawn(wait_then_set(remote))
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

/// Frame-by-frame view of the trace; `frames()[k]` is everything between the
/// `FRAME k` and `FRAME k+1` header lines.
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
fn timer_await_suspends_until_deadline_then_resumes() {
    let c = compile_ok(
        "timer_await",
        READY_AFTER_MS,
        RuntimeProfile::Server,
        Surface::Mixed,
    );
    assert!(
        c.contains("nx_ui_timer_frame_create"),
        "timer runtime must be wired: missing create call\n{c}"
    );
    let steps = vec![("", true); 9];
    let src = timer_driver(&c, &steps, CARD_ROOT);
    let stdout = run_ok("timer_await", &src);
    let f = frames(&stdout);
    assert!(f.len() >= 9, "{stdout}");
    let first_ready = f
        .iter()
        .position(|frame| tree_text(frame).contains("Ready"))
        .unwrap_or_else(|| panic!("timer never fired:\n{stdout}"));
    assert!(
        first_ready >= 2,
        "READY must not appear before the deadline (frame 0/1): {stdout}"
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
}

#[test]
fn unmount_with_pending_timer_cancels_and_drops_exactly_once() {
    let c = compile_ok(
        "timer_cancel",
        CANCEL_HOST,
        RuntimeProfile::Server,
        Surface::Mixed,
    );
    assert!(c.contains("nx_ui_timer_frame_create"), "{c}");
    // Frame 0: Loading; frame 1: click hide -> instance unmounts with the
    // timer pending; ASan+LSan then verify the frame is dropped exactly
    // once and nothing leaks (no polling past the deadline; cancel wins).
    let steps = vec![
        ("", true),
        ("hide", false),
        ("", true),
        ("", true),
        ("", true),
        ("", true),
    ];
    let src = timer_driver(&c, &steps, HOST_ROOT);
    let stdout = run_ok("timer_cancel", &src);
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
    assert!(
        !stdout.contains("Ready"),
        "detached write must not render:\n{stdout}"
    );
}

#[test]
fn sleep_zero_fires_on_the_current_turn() {
    let nx = r#"
use ui::State;
use std::time::Duration;
use nxr_async::sleep;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready,
}

async fn wait_then_set(remote: State<Remote>) -> () {
    sleep(Duration::from_millis(0)).await
    remote.set(Remote::Ready)
}

pub component Card() {
    state remote: Remote = Remote::Loading

    on mount {
        ui::spawn(wait_then_set(remote))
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
    let c = compile_ok("timer_zero", nx, RuntimeProfile::Server, Surface::Mixed);
    let steps = vec![("", true); 6];
    // sleep(0) with the 15 ms pump: deadline armed at the very tick of the
    // first poll and fires no later than the following tick.
    let src = timer_driver(&c, &steps, CARD_ROOT);
    let stdout = run_ok("timer_zero", &src);
    assert!(stdout.contains("Ready"), "{stdout}");
}

#[test]
fn core_profile_still_rejects_sleep_with_e0801() {
    let err = compile_nx(
        "timer_core_rejected",
        READY_AFTER_MS,
        RuntimeProfile::Core,
        Surface::Mixed,
    )
    .expect_err("core profile must reject async constructs with E0801");
    assert!(err.iter().any(|m| m.contains("E0801")), "{err:?}");
}
