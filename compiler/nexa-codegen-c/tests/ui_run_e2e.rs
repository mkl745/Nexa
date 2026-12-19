//! Generated-C end-to-end reactive loop test for Phase 09 9B.4 (re-run) —
//! provisional `ui::run`, event dispatch, and lifecycle invocation.
//!
//! Compiles a real `.nx` UI component via `build_file_profiled(...,
//! RuntimeProfile::Server)` into a single C11 translation unit (embedding
//! `nxr_core.c` and `nxr_ui.{h,c}`), links a small C driver whose `main`
//! calls `nx_ui_run` with a scripted event pump, and runs the binary under
//! ASan + LSan (`detect_leaks=1` when available), following
//! `schedule_execution.rs`.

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
use nexa_mir::{OptLevel, compile_hir_to_verified_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn tmp_dir(tag: &str) -> PathBuf {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nexa_9b4_{tag}_{}_{}",
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn compile_and_run_asan_lsan(tag: &str, c_source: &str) -> String {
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
    let out = run.output().expect("run generated ui run test binary");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        out.status.success(),
        "{tag} failed (sanitized={used_sanitizers}, status={:?}):\nstdout={stdout}\nstderr={stderr}",
        out.status.code()
    );
    let _ = fs::remove_dir_all(&dir);
    stdout
}

fn emit_server_c(tag: &str, nx_source: &str) -> String {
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
    let (c, _link) = emit_c11(&verified, &sources, &options).expect("emit C11 for UI program");
    let _ = fs::remove_dir_all(&dir);
    c
}

/// Real end-to-end reactive loop: `nx_ui_run` renders the generated `Counter`
/// (state + `on_click` handler + mount/update/unmount hooks), a scripted pump
/// dispatches two clicks through `nx_ui_event_dispatch`, each click's state
/// write re-renders the tree (conditional `Text` appears), update hooks fire,
/// and shutdown unmounts — all under ASan + LSan (`detect_leaks=1`).
#[test]
fn counter_runs_reactively_end_to_end_under_asan_lsan() {
    let src = r#"use std::collections::Vec;
use ui::{State, ClickEvent};

pub component Counter() {
    state count: I32 = 0
    on mount { let ignored = std::console::write("M:counter\n"); }
    on update { let ignored = std::console::write("U:counter\n"); }
    on unmount { let ignored = std::console::write("X:counter\n"); }
    view {
        Column(gap: 1.0) {
            Button(label: "click", on_click: move |_| count.set(count.get() + 1))
            if count.get() > 0 {
                Text(text: "clicked")
            }
        }
    }
}
"#;
    let mut c = emit_server_c("counter_run", src);

    let harness = r#"/* --- Generated-C ui::run end-to-end harness (test only) --- */
#include <assert.h>

static size_t test_handler_refs(uint64_t h) {
    nx_ui_href r = nx_ui_href_unpack(h);
    if (r.idx == 0 || (size_t)r.idx > nxui_hslots.len) return 0;
    const nx_ui_hslot *s = &nxui_hslots.items[r.idx - 1];
    return (s->live && s->gen == r.gen) ? s->refs : 0;
}

static uint64_t find_node_kind(uint64_t node, const char *kind) {
    const nx_ui_node_rec *rec = nxui_node(node);
    if (!rec) return 0;
    if (strcmp(rec->kind, kind) == 0) return node;
    for (size_t i = 0; i < rec->nchildren; i++) {
        uint64_t found = find_node_kind(rec->children[i], kind);
        if (found != 0) return found;
    }
    return 0;
}

static uint64_t render_counter(nx_ui_component_id ctx, void *env) {
    (void)env;
    return nx_u_Counter(ctx);
}

typedef struct {
    int step;
    size_t counts[4];
    size_t count_len;
    size_t refs[4];
    size_t refs_len;
} pump_host;

static int pump(void *host, nx_ui_event *out) {
    pump_host *h = (pump_host *)host;
    if (h->count_len < 4) {
        h->counts[h->count_len++] = nx_ui_node_count(nx_ui_tree_root());
    }
    uint64_t btn = find_node_kind(nx_ui_tree_root(), "Button");
    if (btn != 0 && h->refs_len < 4) {
        const nx_ui_node_rec *rec = nxui_node(btn);
        for (size_t i = 0; i < rec->nprops; i++) {
            if (rec->props[i].kind == NX_UIV_HANDLER &&
                rec->props[i].v.handle != 0) {
                h->refs[h->refs_len++] = test_handler_refs(rec->props[i].v.handle);
                break;
            }
        }
    }
    if (h->step < 2) {
        h->step++;
        uint64_t zero = 0;
        *out = nx_ui_event_make(btn, "on_click", &zero, sizeof zero, NULL);
        return 1;
    }
    return 0;
}

int main(void) {
    uint64_t root = nx_ui_context_root();
    pump_host host;
    memset(&host, 0, sizeof host);
    int rc = nx_ui_run(root, render_counter, NULL, NULL, 0, pump, &host);
    assert(rc == 0);
    /* Initial tree: Column + Button (count=0); after each click the
     * conditional Text is present (count>0). */
    assert(host.count_len == 3);
    assert(host.counts[0] == 2);
    assert(host.counts[1] == 3);
    assert(host.counts[2] == 3);
    /* Each committed Button retains exactly one handler reference while
     * mounted (the node's own ref; generated code drops its local). */
    assert(host.refs_len == 3);
    assert(host.refs[0] == 1 && host.refs[1] == 1 && host.refs[2] == 1);
    /* Shutdown: the committed tree is gone. */
    assert(nx_ui_tree_root() == 0);
    printf("RUN_E2E_OK\n");
    return 0;
}
"#;
    c.push_str(harness);
    let stdout = compile_and_run_asan_lsan("counter_run_e2e", &c);
    assert!(stdout.contains("RUN_E2E_OK"), "{stdout}");
    // Lifecycle per §8.1/§13.2: mount after initial commit, one update per
    // re-render, unmount at shutdown.
    let mounts = stdout.matches("M:counter\n").count();
    let updates = stdout.matches("U:counter\n").count();
    let unmounts = stdout.matches("X:counter\n").count();
    assert_eq!(mounts, 1, "{stdout}");
    assert_eq!(updates, 2, "{stdout}");
    assert_eq!(unmounts, 1, "{stdout}");
    let m = stdout.find("M:counter\n").unwrap();
    let u1 = stdout.find("U:counter\n").unwrap();
    let u2 = stdout.rfind("U:counter\n").unwrap();
    let x = stdout.find("X:counter\n").unwrap();
    assert!(m < u1 && u1 < u2 && u2 < x, "lifecycle order:\n{stdout}");
}
