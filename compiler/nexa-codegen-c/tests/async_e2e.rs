//! Phase 09 9B.5b — generated-code async end-to-end (UI_LANGUAGE §7.4,
//! STATE_MODEL §13, `docs/runtime/RUNTIME_API.md` "Async function lowering").
//!
//! Each test compiles real `.nx` source with RuntimeProfile::Server through
//! the full pipeline (`emit_c11`), links a C driver that calls `nx_ui_run`
//! with a scripted pump, and runs the binary under ASan + LSan. The helper
//! block is shared in shape with `sync_reactive_e2e.rs`.
//!
//! Scope: async fns with `await` and `ui::spawn` in a component `on mount`
//! (and in a synchronous handler). Every async fn in the Nexa-source samples
//! completes on its first poll: no Nexa-visible awaitable returns PENDING in
//! 9B.5b, so suspension is covered by the generated-code structure tests
//! below, not by a source sample. See `reports/PHASE_09_9B5B_REPORT.md`.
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
    let dir = std::env::temp_dir().join(format!("nexa_9b6a_{tag}_{}_{}", std::process::id(), id));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Compile the generated C with ASan+LSan (falling back to plain C only when
/// the sanitizer runtime is unavailable) and run it.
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

/// Like [`compile_and_run`], but requires success and returns stdout.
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

fn emit_server_c(tag: &str, nx_source: &str) -> String {
    emit_server_result(tag, nx_source)
        .unwrap_or_else(|diags| panic!("emit failed for {tag}:\n{}", diags.join("\n")))
}

/// Same pipeline as [`emit_server_c`]; returns the rendered diagnostics when
/// C emission fails (the Q1 gate reports here).
fn emit_server_result(tag: &str, nx_source: &str) -> Result<String, Vec<String>> {
    let dir = tmp_dir(&format!("emit_{tag}"));
    let obj = dir.join("out.o");
    let mut sources = SourceMap::new();
    let file = sources.add_file(PathBuf::from(format!("{tag}.nx")), nx_source.to_string());
    let parsed = parse(file, nx_source, Surface::Mixed);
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
    options.runtime_profile = RuntimeProfile::Server;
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

/// Shared C driver pieces: a scripted pump that prints a frame marker and a
/// tree dump before every input. A step may also set the harness-owned
/// `page_count` cell first (for the Pager roots), so the change is visible to
/// the borrow the component reads.
const DRIVER_COMMON: &str = r#"
#include <assert.h>

/* Harness-owned cell borrowed by the Pager root (static storage, so the
 * component's borrow stays valid for the whole run). */
static int32_t g_page_count = 3;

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

typedef struct { const char *label; int noop; int32_t set_count; } step_t;
static const step_t *g_steps;
static size_t g_nsteps;
static size_t g_frame;

static int pump(void *host, nx_ui_event *out) {
    (void)host;
    printf("FRAME %zu\n", g_frame);
    nx_ui_dump(nx_ui_tree_root());
    printf("DIRTY %zu\n", nx_ui_dirty_count());
    if (g_frame >= g_nsteps) return 0;
    const step_t *s = &g_steps[g_frame++];
    if (s->set_count >= 0) g_page_count = s->set_count;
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

/// Steps: (button label, is discarded/no-op event, page_count to set first or -1).
type Step = (&'static str, bool, i32);

/// Build a driver `main` that runs `root_render` through `nx_ui_run`.
fn driver(c: &str, extra: &str, steps: &[Step], root_render: &str, main_body: &str) -> String {
    let mut step_lines = String::new();
    for (label, noop, set) in steps {
        step_lines.push_str(&format!(
            "    {{ \"{}\", {}, {} }},\n",
            label,
            if *noop { 1 } else { 0 },
            set
        ));
    }
    let mut out = String::from(c);
    out.push_str(DRIVER_COMMON);
    out.push_str(extra);
    out.push_str(&format!(
        "static const step_t g_script[] = {{\n{step_lines}}};\n"
    ));
    out.push_str(root_render);
    out.push_str(&format!(
        "int main(void) {{\n    g_steps = g_script;\n    g_nsteps = sizeof g_script / sizeof g_script[0];\n{main_body}\n    printf(\"DRIVER_OK\\n\");\n    return 0;\n}}\n"
    ));
    out
}

const RUN_NX_UI_RUN: &str = "    uint64_t root = nx_ui_context_root();\n    int rc = nx_ui_run(root, render_root, NULL, NULL, 0, pump, NULL);\n    assert(rc == 0);";

/// Frame-by-frame view of a trace. `frames()[k]` holds everything printed
/// between `FRAME k` and `FRAME k+1`: the tree dump taken at `FRAME k` and the
/// render/callback markers produced by step `k`. Handler ids are masked.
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

/// Tree dump visible at `FRAME k` (the state after step `k-1`).
fn tree_at(f: &[Vec<String>], k: usize) -> String {
    f[k].iter()
        .filter(|s| {
            !(s.starts_with("U:")
                || s.starts_with("M:")
                || s.starts_with("R:")
                || s.starts_with("P:"))
                && !s.starts_with("DIRTY ")
                && s.as_str() != "DRIVER_OK"
        })
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}

/// Async card: `load` awaits `fetch_value` (completes on its first poll) and
/// writes the state. A negative id fails. `Failed` offers a retry, spawned
/// from a synchronous handler, that asks for the positive id instead.
const ASYNC_CARD: &str = r#"
use ui::State;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready(I32),
    Failed(I32),
}

async fn fetch_value(id: I32) -> Result<I32, I32> {
    if id > 0 {
        Ok(id * 10)
    } else {
        Err(0 - id)
    }
}

async fn load(id: I32, remote: State<Remote>) -> () {
    let outcome = fetch_value(id).await;
    match outcome {
        Ok(v) => remote.set(Remote::Ready(v)),
        Err(e) => remote.set(Remote::Failed(e)),
    }
}

pub component Card(take id: I32) {
    state remote: Remote = Remote::Loading

    on mount {
        ui::spawn(load(id, remote))
    }

    view {
        Column(gap: 6.0) {
            match remote.get_clone() {
                Remote::Loading => Text(text: "Loading"),
                Remote::Ready(v) => Text(text: "Ready"),
                Remote::Failed(e) => {
                    Text(text: "Failed")
                    Button(label: "Retry", on_click: move |_| {
                        remote.set(Remote::Loading)
                        ui::spawn(load(0 - id, remote))
                    })
                },
            }
        }
    }
}
"#;

/// Owned argument: the `String` is moved into the task frame. It is dropped on
/// normal return (`Ready`) or by the frame drop glue when cancelled before the
/// first poll.
const ASYNC_OWNED_CARD: &str = r#"
use ui::State;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready(I32),
}

async fn hold(take text: String, remote: State<Remote>) -> () {
    if text.is_empty() {
        remote.set(Remote::Ready(0))
    } else {
        remote.set(Remote::Ready(1))
    }
}

pub component Card() {
    state remote: Remote = Remote::Loading

    on mount {
        let name = String::from("card")
        ui::spawn(hold(name, remote))
    }

    view {
        Column(gap: 6.0) {
            match remote.get_clone() {
                Remote::Loading => Text(text: "Loading"),
                Remote::Ready(v) => Text(text: "Ready"),
            }
        }
    }
}
"#;

/// Host that mounts the owned-argument card under a conditional, so a
/// scripted click unmounts it before its task is first polled.
const ASYNC_OWNED_HOST: &str = r#"
use ui::State;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready(I32),
}

async fn hold(take text: String, remote: State<Remote>) -> () {
    if text.is_empty() {
        remote.set(Remote::Ready(0))
    } else {
        remote.set(Remote::Ready(1))
    }
}

pub component Card() {
    state remote: Remote = Remote::Loading

    on mount {
        let name = String::from("card")
        ui::spawn(hold(name, remote))
    }

    view {
        Column(gap: 6.0) {
            match remote.get_clone() {
                Remote::Loading => Text(text: "Loading"),
                Remote::Ready(v) => Text(text: "Ready"),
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

const CARD_ROOT_ID3: &str = r#"
static uint64_t render_root(nx_ui_component_id ctx, void *env) {
    (void)env;
    return nx_u_Card(ctx, 3);
}
"#;

const CARD_ROOT_ID_NEG4: &str = r#"
static uint64_t render_root(nx_ui_component_id ctx, void *env) {
    (void)env;
    return nx_u_Card(ctx, -4);
}
"#;

const OWNED_CARD_ROOT: &str = r#"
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

/// Text of every `Text(text: "...")` node in one frame's tree dump.
fn texts(frame: &str) -> Vec<String> {
    frame
        .split("Text(text: \"")
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap_or("").to_string())
        .collect()
}

#[test]
fn async_card_source_compiles_past_e0801_and_emits_frame_protocol() {
    let c = emit_server_c("async_card_src", ASYNC_CARD);
    assert!(c.contains("__poll(void *env, bool cancelled)"), "{c}");
    assert!(c.contains("__drop(void *env)"), "{c}");
    assert!(c.contains("struct nx_afr_"), "{c}");
    assert!(c.contains("sus_0:;"), "await must emit a resume label: {c}");
    // `ui::spawn` lowers to `nx_ui_spawn(ctx, poll, drop, env, env_size)`:
    // one call in `on mount` and one in the retry handler.
    let spawn_calls = c
        .lines()
        .filter(|l| l.trim_start().starts_with("nx_ui_spawn("))
        .count();
    assert_eq!(spawn_calls, 2, "{c}");
    // Copy parameters are copied into the frame and re-pointed on every poll.
    assert!(c.contains("fr->_v1 = *_l1;"), "{c}");
    assert!(c.contains("fr->_l1 = &fr->_v1;"), "{c}");
}

#[test]
fn async_card_loading_to_ready_end_to_end_under_asan_lsan() {
    let c = emit_server_c("async_loading_ready", ASYNC_CARD);
    let steps: [Step; 2] = [("", true, -1), ("", true, -1)];
    let src = driver(&c, "", &steps, CARD_ROOT_ID3, RUN_NX_UI_RUN);
    let stdout = run_ok("async_loading_ready", &src);
    let f = frames(&stdout);
    assert_eq!(f.len(), 3, "{stdout}");
    assert_eq!(
        texts(&tree_at(&f, 0)),
        vec!["Loading".to_string()],
        "{stdout}"
    );
    assert_eq!(
        texts(&tree_at(&f, 1)),
        vec!["Ready".to_string()],
        "{stdout}"
    );
    assert_eq!(
        tree_at(&f, 1),
        tree_at(&f, 2),
        "no-op frame leaves the tree unchanged"
    );
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

#[test]
fn async_card_loading_to_error_renders_failed_branch_with_retry() {
    let c = emit_server_c("async_loading_error", ASYNC_CARD);
    let steps: [Step; 2] = [("", true, -1), ("", true, -1)];
    let src = driver(&c, "", &steps, CARD_ROOT_ID_NEG4, RUN_NX_UI_RUN);
    let stdout = run_ok("async_loading_error", &src);
    let f = frames(&stdout);
    assert_eq!(
        texts(&tree_at(&f, 0)),
        vec!["Loading".to_string()],
        "{stdout}"
    );
    assert_eq!(
        texts(&tree_at(&f, 1)),
        vec!["Failed".to_string()],
        "{stdout}"
    );
    assert!(tree_at(&f, 1).contains("label: \"Retry\""), "{stdout}");
    assert!(!tree_at(&f, 0).contains("Retry"), "{stdout}");
}

#[test]
fn async_retry_handler_spawns_task_that_completes_and_rerenders() {
    let c = emit_server_c("async_retry", ASYNC_CARD);
    // Frame 0 shows Loading, frame 1 shows Failed; the click at frame 1
    // spawns the retry from a synchronous handler; frame 2 shows Ready.
    let steps: [Step; 2] = [("", true, -1), ("Retry", false, -1)];
    let src = driver(&c, "", &steps, CARD_ROOT_ID_NEG4, RUN_NX_UI_RUN);
    let stdout = run_ok("async_retry", &src);
    let f = frames(&stdout);
    assert_eq!(f.len(), 3, "{stdout}");
    assert_eq!(
        texts(&tree_at(&f, 1)),
        vec!["Failed".to_string()],
        "{stdout}"
    );
    assert_eq!(
        texts(&tree_at(&f, 2)),
        vec!["Ready".to_string()],
        "{stdout}"
    );
}

#[test]
fn async_owned_argument_is_dropped_on_normal_completion() {
    let c = emit_server_c("async_owned_ready", ASYNC_OWNED_CARD);
    let steps: [Step; 2] = [("", true, -1), ("", true, -1)];
    let src = driver(&c, "", &steps, OWNED_CARD_ROOT, RUN_NX_UI_RUN);
    let stdout = run_ok("async_owned_ready", &src);
    let f = frames(&stdout);
    assert_eq!(
        texts(&tree_at(&f, 0)),
        vec!["Loading".to_string()],
        "{stdout}"
    );
    assert_eq!(
        texts(&tree_at(&f, 1)),
        vec!["Ready".to_string()],
        "{stdout}"
    );
}

#[test]
fn async_unmount_cancels_unstarted_task_and_drops_owned_argument() {
    let c = emit_server_c("async_cancel_owned", ASYNC_OWNED_HOST);
    // Frame 0: Card is mounted and its task is spawned but not yet polled.
    // The click unmounts Card before the task turn, so the task is cancelled
    // and its frame drop frees the owned `String`. No task writes state.
    let steps: [Step; 2] = [("hide", false, -1), ("", true, -1)];
    let src = driver(&c, "", &steps, HOST_ROOT, RUN_NX_UI_RUN);
    let stdout = run_ok("async_cancel_owned", &src);
    let f = frames(&stdout);
    assert!(
        texts(&tree_at(&f, 0)).contains(&"Loading".to_string()),
        "{stdout}"
    );
    assert!(!tree_at(&f, 1).contains("Text("), "card removed: {stdout}");
    assert!(
        !stdout.contains("Ready"),
        "cancelled task must not write: {stdout}"
    );
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

#[test]
fn async_fn_with_non_copy_borrow_parameter_is_rejected() {
    let nx = r#"
async fn bad(s: borrow String) -> () {
    let n = s.len_bytes()
}
pub fn main() -> () {
    let s = String::from("a")
    let f = bad(s)
}
"#;
    let err = emit_server_result("async_borrow_param", nx).expect_err("must be rejected");
    assert!(
        err.iter().any(|m| m.contains("borrow of a non-Copy type")),
        "{err:?}"
    );
}

#[test]
fn async_handler_stays_e0801_documented_limitation() {
    let nx = r#"
use ui::{State, ClickEvent};
pub component Btn() {
    state n: I32 = 0
    view {
        Button(label: "go", on_click: move |_| async move { n.set(n.get() + 1) })
    }
}
"#;
    let err = emit_server_result("async_handler", nx).expect_err("async handler is out of scope");
    assert!(err.iter().any(|m| m.contains("E0801")), "{err:?}");
}

/// Pre-existing 9B.5a-era bug fixed alongside 9B.5b: a sync helper receiving
/// `State<T>` must pass the handle value to the runtime, not a pointer to it.
/// The generated C is compiled with `-Werror` and run under ASan+LSan.
#[test]
fn sync_state_handle_parameter_compiles_under_werror_and_runs() {
    let nx = r#"
use ui::State;
fn helper(s: State<I32>) -> () {
    s.set(5)
}
pub component C() {
    state n: I32 = 0
    on mount {
        helper(n)
    }
    view {
        Text(text: "x")
    }
}
"#;
    let c = emit_server_c("sync_state_param", nx);
    assert!(
        c.contains("nx_ui_state_write((*"),
        "receiver read through the borrow: {c}"
    );
    const ROOT: &str = r#"
static uint64_t render_root(nx_ui_component_id ctx, void *env) {
    (void)env;
    return nx_u_C(ctx);
}
"#;
    let steps: [Step; 1] = [("", true, -1)];
    let src = driver(&c, "", &steps, ROOT, RUN_NX_UI_RUN);
    let stdout = run_ok("sync_state_param", &src);
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

/// Text between `start` and the next occurrence of `end` after it.
fn between(c: &str, start: &str, end: &str) -> String {
    let i = c
        .find(start)
        .unwrap_or_else(|| panic!("missing `{start}` in:\n{c}"));
    let rest = &c[i + start.len()..];
    let j = rest.find(end).unwrap_or_else(|| panic!("missing `{end}`"));
    rest[..j].to_string()
}

/// C-level check of the suspended-cancel drop path. Nexa source cannot make a
/// pending future, so the test builds the `nx_u_load` frame by hand at state 1
/// (suspended at its await) with a pending child. Cancellation must (a) return
/// PENDING while not cancelled, (b) return READY when cancelled, and (c) drop
/// the awaited child exactly once. ASan+LSan catch any leak or double free.
#[test]
fn suspended_frame_cancel_drops_awaited_child_once_under_asan_lsan() {
    let c = emit_server_c("async_suspended_cancel", ASYNC_CARD);
    let frame = between(
        &c,
        "static void nx_u_load__drop(void *env) {\n    struct ",
        " *fr",
    );
    let decl = c
        .lines()
        .find(|l| l.starts_with("static nx_fut_") && l.contains(" nx_u_load("))
        .expect("nx_u_load constructor declaration");
    let fut_name = decl
        .split_whitespace()
        .nth(1)
        .expect("future type")
        .to_string();
    let extra = r#"
static int pend_polls = 0;
static int pend_drops = 0;
static int pend_poll(void *env, bool cancelled) {
    (void)env; (void)cancelled;
    pend_polls++;
    return NX_UI_TASK_PENDING;
}
static void pend_drop(void *env) {
    (void)env;
    pend_drops++;
}
"#;
    let main_body = format!(
        r#"    int32_t idv = 3;
    uint64_t hv = 0;
    {fut_name} f = nx_u_load(&idv, &hv);
    struct {frame} *fr = (struct {frame} *)f.frame;
    fr->state = 1u;
    fr->await_0.poll = pend_poll;
    fr->await_0.drop = pend_drop;
    fr->await_0.frame = nx_alloc(8);
    fr->await_0.out = NULL;
    fr->await_0.size = 8;
    if (f.poll(f.frame, false) != NX_UI_TASK_PENDING) {{ fprintf(stderr, "expected PENDING\n"); return 1; }}
    if (pend_polls != 1) {{ fprintf(stderr, "child polls = %d\n", pend_polls); return 1; }}
    if (f.poll(f.frame, true) != NX_UI_TASK_READY) {{ fprintf(stderr, "cancelled poll must be READY\n"); return 1; }}
    if (pend_polls != 1) {{ fprintf(stderr, "cancelled poll must not poll the child\n"); return 1; }}
    f.drop(f.frame);
    nx_free(f.frame);
    if (pend_drops != 1) {{ fprintf(stderr, "child drops = %d\n", pend_drops); return 1; }}"#
    );
    let src = driver(
        &c,
        extra,
        &[("", true, -1)],
        CARD_ROOT_ID3_RENDER,
        &main_body,
    );
    let stdout = run_ok("async_suspended_cancel", &src);
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

const CARD_ROOT_ID3_RENDER: &str = r#"
static uint64_t render_root(nx_ui_component_id ctx, void *env) {
    (void)env;
    return nx_u_Card(ctx, 3);
}
"#;
