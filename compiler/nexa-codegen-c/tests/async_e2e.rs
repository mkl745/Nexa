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
    emit_server_surface(tag, nx_source, Surface::Mixed)
        .unwrap_or_else(|diags| panic!("emit failed for {tag}:\n{}", diags.join("\n")))
}

/// Compact/Pro pair helper (STATE_MODEL §12): the same pipeline with an
/// explicit surface.
fn emit_server_surface(
    tag: &str,
    nx_source: &str,
    surface: Surface,
) -> Result<String, Vec<String>> {
    emit_server_result_with(tag, nx_source, surface)
}

/// Same pipeline as [`emit_server_c`]; returns the rendered diagnostics when
/// C emission fails (the Q1 gate reports here).
fn emit_server_result(tag: &str, nx_source: &str) -> Result<String, Vec<String>> {
    emit_server_result_with(tag, nx_source, Surface::Mixed)
}

fn emit_server_result_with(
    tag: &str,
    nx_source: &str,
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
    let outcome: Result<I32, I32> = fetch_value(id).await;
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
    // Residual 9B.5b (c): the spawn ctx is the captured `__ctx`, not a constant.
    // Each `nx_ui_spawn` takes its ctx from a local that is loaded from the
    // mount/handler closure environment (`((*(_l1))).fN`) immediately before the
    // call, so the instance a task belongs to is the one the closure captured.
    for (k, line) in c.lines().enumerate() {
        let t = line.trim_start();
        if !t.starts_with("nx_ui_spawn(") {
            continue;
        }
        let arg = t
            .trim_start_matches("nx_ui_spawn(")
            .split(',')
            .next()
            .expect("ctx arg")
            .trim()
            .to_string();
        assert!(arg.starts_with("_a"), "ctx must be a temp: {line}");
        let lines: Vec<&str> = c.lines().collect();
        let window = lines[k.saturating_sub(12)..k].join("\n");
        let def = format!("uint64_t {arg} = ");
        let def_line = window
            .lines()
            .find(|l| l.trim_start().starts_with(&def))
            .unwrap_or_else(|| panic!("no ctx definition for {arg} before: {line}\n{window}"));
        assert!(
            def_line.contains("_l") && def_line.trim_end().ends_with(';'),
            "ctx must come from a local: {def_line}"
        );
    }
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

/// Owned `String` argument, removed in the tick after it was spawned. The
/// task takes its first turn before the removal commits (see
/// `async_hide_after_first_poll_completes_then_unmounts_without_visible_write`),
/// so the body completes and the frame drop frees the moved `String`. The
/// write is not rendered. The unpolled-cancel case is the root-exit test.
#[test]
fn async_hide_next_tick_owned_argument_is_freed_without_visible_write() {
    let c = emit_server_c("async_hide_owned", ASYNC_OWNED_HOST);
    let steps: [Step; 2] = [("hide", false, -1), ("", true, -1)];
    let src = driver(&c, "", &steps, HOST_ROOT, RUN_NX_UI_RUN);
    let stdout = run_ok("async_hide_owned", &src);
    let f = frames(&stdout);
    assert!(
        texts(&tree_at(&f, 0)).contains(&"Loading".to_string()),
        "{stdout}"
    );
    assert!(!tree_at(&f, 1).contains("Text("), "card removed: {stdout}");
    assert!(
        !stdout.contains("Ready"),
        "completed write is not rendered: {stdout}"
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
fn async_handler_e0801_lifted_by_impl2() {
    // PD-32 / ADR-0056 (13C-pending-future-impl-2): the rule-H async-handler
    // vehicle is no longer E0801 under `provides_ui()`; `ui::spawn` copies the
    // frame and the handler task runs on the instance task scope. The async
    // block is framed through the impl-2 vehicle lowering. Fail-before
    // posture: this program was rejected with E0801 at the impl-2 docs-gate
    // baseline; the vehicle boundary stays closed and is pinned by
    // `async_block_outside_vehicle_rejected_e0801` in handler_async_e2e.rs.
    let nx = r#"
use ui::{State, ClickEvent};
pub component Btn() {
    state n: I32 = 0
    view {
        Button(label: "go", on_click: move |_| async move { n.set(n.get() + 1) })
    }
}
"#;
    let c = emit_server_c("async_handler", nx);
    assert!(
        c.contains("= nx_ui_handler_new_erased_async(_nx_handler_spawn_async_"),
        "async handler must register through the async entry:\n{c}"
    );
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

// ---------------------------------------------------------------------------
// 9B.6b: async reactive end-to-end sample (sequences, unmount, consistency).
// ---------------------------------------------------------------------------

/// Sequence card: every completion writes `Remote` and a `String` note slot.
/// Refresh starts a load for the next round (ready); Break starts a load for
/// the negated round (failed). Each click sets `Loading` before spawning, so
/// every frame shows exactly one branch and the value of the latest request.
const SEQ_CARD: &str = r#"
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

async fn load(id: I32, remote: State<Remote>, note: State<String>) -> () {
    let outcome: Result<I32, I32> = fetch_value(id).await;
    match outcome {
        Ok(v) => remote.set(Remote::Ready(v)),
        Err(e) => remote.set(Remote::Failed(e)),
    }
    note.set(String::from("loaded"))
}

pub component Card(take id: I32) {
    state remote: Remote = Remote::Loading
    state round: I32 = 0
    state note: String = String::from("idle")

    on mount {
        ui::spawn(load(id, remote, note))
    }

    view {
        Column(gap: 6.0) {
            match remote.get_clone() {
                Remote::Loading => Text(text: "Loading"),
                Remote::Ready(10) => Text(text: "ready 10"),
                Remote::Ready(20) => Text(text: "ready 20"),
                Remote::Ready(30) => Text(text: "ready 30"),
                Remote::Ready(v) => Text(text: "ready other"),
                Remote::Failed(e) => Text(text: "failed"),
            }
            Button(label: "Refresh", on_click: move |_| {
                round.set(round.get() + 1)
                remote.set(Remote::Loading)
                ui::spawn(load(round.get(), remote, note))
            })
            Button(label: "Break", on_click: move |_| {
                round.set(round.get() + 1)
                remote.set(Remote::Loading)
                ui::spawn(load(0 - round.get(), remote, note))
            })
        }
    }
}
"#;

/// Host with a card that can be unmounted and remounted. `Card` prints from
/// its task body (`BODY`) and from its `on unmount` hook (`UNMOUNT`), so the
/// test can see whether a cancelled task ever ran its body.
const CANCEL_HOST: &str = r#"
use ui::State;

#[derive(Clone, Copy)]
enum Remote {
    Loading,
    Ready(I32),
}

async fn hold(take text: String, remote: State<Remote>, note: State<String>) -> () {
    let ignored = std::console::write("BODY\n");
    if text.is_empty() {
        remote.set(Remote::Ready(0))
    } else {
        remote.set(Remote::Ready(1))
    }
    note.set(String::from("loaded"))
}

pub component Card() {
    state remote: Remote = Remote::Loading
    state note: String = String::from("idle")

    on mount {
        let name = String::from("card")
        ui::spawn(hold(name, remote, note))
    }

    on unmount {
        let ignored = std::console::write("UNMOUNT\n")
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
            Button(label: "show", on_click: move |_| show.set(true))
            if show.get() {
                Card()
            }
        }
    }
}
"#;

const SEQ_ROOT: &str = r#"
static uint64_t render_root(nx_ui_component_id ctx, void *env) {
    (void)env;
    return nx_u_Card(ctx, 3);
}
"#;

const CANCEL_HOST_ROOT: &str = r#"
static uint64_t render_root(nx_ui_component_id ctx, void *env) {
    (void)env;
    return nx_u_Host(ctx);
}
"#;

/// Mount (id 3) → Loading → ready 30 → Refresh (round 1) → ready 10 → Break
/// (round 2) → failed → Refresh (round 3) → ready 30 → Refresh (round 4) →
/// ready 40. Each frame shows exactly one branch whose value matches the
/// latest request, and the owned `note` slot is rewritten by every completion.
#[test]
fn async_sequence_completions_keep_state_consistent() {
    let c = emit_server_c("async_sequence", SEQ_CARD);
    let steps: [Step; 5] = [
        ("", true, -1),
        ("Refresh", false, -1),
        ("Break", false, -1),
        ("Refresh", false, -1),
        ("Refresh", false, -1),
    ];
    let src = driver(&c, "", &steps, SEQ_ROOT, RUN_NX_UI_RUN);
    let stdout = run_ok("async_sequence", &src);
    let f = frames(&stdout);
    assert_eq!(f.len(), 6, "{stdout}");
    let expected = [
        "Loading",
        "ready 30",
        "ready 10",
        "failed",
        "ready 30",
        "ready other",
    ];
    for (k, want) in expected.iter().enumerate() {
        let t = texts(&tree_at(&f, k));
        assert_eq!(t, vec![want.to_string()], "frame {k}:\n{stdout}");
    }
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

/// Regression (9B.6b): a `State::get()` result passed directly to a `borrow`
/// parameter, of a user fn or a builtin, must read the payload `T`, not a
/// pointer to it. Before the fix the read used `sizeof(const int32_t *)` and
/// the runtime panicked with "ui state read with mismatched size".
#[test]
fn state_get_as_borrow_argument_reads_payload_value() {
    let nx = r#"
use ui::State;
fn twice(x: I32) -> I32 {
    x * 2
}
fn show(x: I32) -> () {
    let y = x
}
pub component Card() {
    state round: I32 = 1
    view {
        Column(gap: 6.0) {
            Text(text: "x")
            Button(label: "Refresh", on_click: move |_| {
                show(round.get())
                show(twice(round.get()))
                round.set(round.get() + 1)
            })
        }
    }
}
"#;
    let c = emit_server_c("state_get_arg", nx);
    let steps: [Step; 2] = [("", true, -1), ("Refresh", false, -1)];
    let src = driver(&c, "", &steps, OWNED_CARD_ROOT, RUN_NX_UI_RUN);
    let stdout = run_ok("state_get_arg", &src);
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

/// Hide after the first task turn. The runtime order per input tick is
/// event dispatch → task turn → schedule execute, and the instance leaves the
/// committed tree at schedule execute. So the spawned task is polled once
/// before the removal commits: its body runs, its write lands in the live slot
/// and marks it dirty, and the removal then retires the slot. The write has no
/// visible effect, and `on unmount` runs after the body.
#[test]
fn async_hide_after_first_poll_completes_then_unmounts_without_visible_write() {
    let c = emit_server_c("async_hide_after_poll", CANCEL_HOST);
    let steps: [Step; 2] = [("hide", false, -1), ("", true, -1)];
    let src = driver(&c, "", &steps, CANCEL_HOST_ROOT, RUN_NX_UI_RUN);
    let stdout = run_ok("async_hide_after_poll", &src);
    assert_eq!(stdout.matches("BODY").count(), 1, "{stdout}");
    assert_eq!(stdout.matches("UNMOUNT").count(), 1, "{stdout}");
    let body = stdout.find("BODY").expect("body ran");
    let unmount = stdout.find("UNMOUNT").expect("unmount ran");
    assert!(
        body < unmount,
        "body runs before the removal commits:\n{stdout}"
    );
    let f = frames(&stdout);
    assert!(texts(&tree_at(&f, 1)).is_empty(), "card removed: {stdout}");
    assert!(
        !stdout.contains("Ready"),
        "completed write is not rendered: {stdout}"
    );
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

/// Unmount before the first poll, through root exit. The pump ends at its
/// first call, so `nx_ui_run` never takes a task turn. The mount-spawned task
/// is cancelled by tree shutdown and drained with `cancelled = true`: its body
/// never runs, `on unmount` runs, and the owned `String` argument and the
/// `note` slot are freed by the drop glue (ASan+LSan).
#[test]
fn async_root_exit_before_first_poll_cancels_task_and_drops_slots() {
    let c = emit_server_c("async_root_exit", CANCEL_HOST);
    let steps: [Step; 1] = [("", true, -1)];
    const END_PUMP_RUN: &str = "    uint64_t root = nx_ui_context_root();\n    int rc = nx_ui_run(root, render_root, NULL, NULL, 0, end_pump, NULL);\n    assert(rc == 0);";
    let extra = "static int end_pump(void *host, nx_ui_event *out) {\n    (void)host;\n    (void)out;\n    return 0;\n}\n";
    let src = driver(&c, extra, &steps, CANCEL_HOST_ROOT, END_PUMP_RUN);
    let stdout = run_ok("async_root_exit", &src);
    assert!(
        !stdout.contains("BODY"),
        "cancelled task must not run its body:\n{stdout}"
    );
    assert_eq!(stdout.matches("UNMOUNT").count(), 1, "{stdout}");
    assert!(!stdout.contains("Ready"), "{stdout}");
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

/// Hide, then remount. The first instance's task ran once before the removal;
/// the remounted instance gets fresh slots and its own task, which runs its
/// body once and completes to `Ready`. Two bodies, two slots, no shared state.
#[test]
fn async_remount_gets_fresh_slots_and_its_own_task() {
    let c = emit_server_c("async_remount", CANCEL_HOST);
    let steps: [Step; 4] = [
        ("hide", false, -1),
        ("show", false, -1),
        ("", true, -1),
        ("", true, -1),
    ];
    let src = driver(&c, "", &steps, CANCEL_HOST_ROOT, RUN_NX_UI_RUN);
    let stdout = run_ok("async_remount", &src);
    assert_eq!(
        stdout.matches("BODY").count(),
        2,
        "one body per instance:\n{stdout}"
    );
    // One unmount for the hide, and one for the remounted card at root exit.
    assert_eq!(stdout.matches("UNMOUNT").count(), 2, "{stdout}");
    let f = frames(&stdout);
    assert!(texts(&tree_at(&f, 1)).is_empty(), "card hidden: {stdout}");
    assert_eq!(
        texts(&tree_at(&f, 2)),
        vec!["Loading".to_string()],
        "{stdout}"
    );
    assert_eq!(
        texts(&tree_at(&f, 3)),
        vec!["Ready".to_string()],
        "{stdout}"
    );
    assert!(stdout.contains("DRIVER_OK"), "{stdout}");
}

/// Pro twin of `ASYNC_CARD` (STATE_MODEL §12: every Compact/Pro pair must have
/// equivalent observable traces). Same states, same `load`/`fetch_value`
/// semantics, and the same `Retry` path. Pro requires explicit local types,
/// `;`-terminated statements, `,` between match arms, and no `;` on a block's
/// tail expression.
const ASYNC_CARD_PRO: &str = r#"
use ui::{State, ClickEvent};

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
    let outcome: Result<I32, I32> = fetch_value(id).await;
    match outcome {
        Ok(v) => remote.set(Remote::Ready(v)),
        Err(e) => remote.set(Remote::Failed(e)),
    }
}

pub component Card(take id: I32) {
    state remote: Remote = Remote::Loading;

    on mount {
        ui::spawn(load(id, remote));
    }

    view {
        Column(gap: 6.0) {
            match remote.get_clone() {
                Remote::Loading => Text(text: "Loading"),
                Remote::Ready(v) => Text(text: "Ready"),
                Remote::Failed(e) => {
                    Text(text: "Failed");
                    Button(label: "Retry", on_click: move |e: ClickEvent| {
                        remote.set(Remote::Loading);
                        ui::spawn(load(0 - id, remote));
                    });
                };
            };
        };
    };
}
"#;

/// Compact/Pro equivalence (STATE_MODEL §12): the Pro twin of the loading→ready
/// sample produces the same observable trace as the Compact source.
#[test]
fn async_loading_ready_compact_and_pro_traces_are_equivalent() {
    let steps: [Step; 2] = [("", true, -1), ("", true, -1)];
    let cc = emit_server_c("pair_ready_compact", ASYNC_CARD);
    let cp = emit_server_surface("pair_ready_pro", ASYNC_CARD_PRO, Surface::Pro)
        .unwrap_or_else(|d| panic!("pro emit failed:\n{}", d.join("\n")));
    let oc = run_ok(
        "pair_ready_compact",
        &driver(&cc, "", &steps, CARD_ROOT_ID3, RUN_NX_UI_RUN),
    );
    let op = run_ok(
        "pair_ready_pro",
        &driver(&cp, "", &steps, CARD_ROOT_ID3, RUN_NX_UI_RUN),
    );
    assert_eq!(frames(&oc), frames(&op), "compact:\n{oc}\npro:\n{op}");
    assert!(op.contains("DRIVER_OK"), "{op}");
}

/// Compact/Pro equivalence for the loading→error sample, including the Retry
/// path (`id = -4` fails, then the Retry handler reloads with `4`).
#[test]
fn async_loading_error_compact_and_pro_traces_are_equivalent() {
    let steps: [Step; 3] = [("", true, -1), ("", true, -1), ("Retry", false, -1)];
    let cc = emit_server_c("pair_err_compact", ASYNC_CARD);
    let cp = emit_server_surface("pair_err_pro", ASYNC_CARD_PRO, Surface::Pro)
        .unwrap_or_else(|d| panic!("pro emit failed:\n{}", d.join("\n")));
    let oc = run_ok(
        "pair_err_compact",
        &driver(&cc, "", &steps, CARD_ROOT_ID_NEG4, RUN_NX_UI_RUN),
    );
    let op = run_ok(
        "pair_err_pro",
        &driver(&cp, "", &steps, CARD_ROOT_ID_NEG4, RUN_NX_UI_RUN),
    );
    assert_eq!(frames(&oc), frames(&op), "compact:\n{oc}\npro:\n{op}");
    assert!(op.contains("DRIVER_OK"), "{op}");
}
