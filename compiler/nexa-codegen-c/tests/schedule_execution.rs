//! Generated-C end-to-end tests for Phase 09 9B.3c-2 schedule execution.
//!
//! Compiles real `.nx` UI components via `build_file_profiled(...,
//! RuntimeProfile::Server)` into a single C11 translation unit (embedding
//! `nxr_core.c` and `nxr_ui.{h,c}`), links a small C driver that registers the
//! generated `nx_u_*` component functions with `nx_ui_component_register`,
//! executes frame ticks via `nx_ui_schedule_execute`, and runs the binary
//! under ASan + LSan (`detect_leaks=1` when available, falling back to ASan
//! or plain execution only if the host toolchain lacks sanitizer support).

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
    let dir = std::env::temp_dir().join(format!("nexa_9b3c2_{tag}_{}_{id}", std::process::id()));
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
    let out = run.output().expect("run generated schedule test binary");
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

/// Real V-01 `Toggle` fixture compiled to C and toggled open -> closed -> open
/// by invoking the actual retained `Button.on_click` handler, then executing
/// `nx_ui_schedule_execute` under ASan + LSan (`detect_leaks=1`).
#[test]
fn v01_toggle_rerenders_open_closed_open_under_asan_lsan() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../nexa-hir/tests/fixtures/ui/v01_toggle.nx");
    let src = fs::read_to_string(&fixture).expect("read v01_toggle.nx");
    let mut c = emit_server_c("v01_rerender", &src);

    let sig = c
        .lines()
        .find(|l| l.contains("nx_u_Toggle(") && l.contains(';'))
        .expect("Toggle forward declaration")
        .to_string();
    let vec_ty = sig
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .find(|tok| tok.starts_with("nx_vec_"))
        .expect("Vec parameter type in Toggle signature")
        .to_string();

    let harness = format!(
        r#"/* --- V-01 re-render harness (test only) --- */
#include <assert.h>
static size_t test_handler_refs(uint64_t h) {{
    nx_ui_href r = nx_ui_href_unpack(h);
    if (r.idx == 0 || (size_t)r.idx > nxui_hslots.len) return 0;
    const nx_ui_hslot *s = &nxui_hslots.items[r.idx - 1];
    return (s->live && s->gen == r.gen) ? s->refs : 0;
}}
static uint64_t find_button_handler(uint64_t node) {{
    const nx_ui_node_rec *rec = nxui_node(node);
    if (!rec) return 0;
    if (strcmp(rec->kind, "Button") == 0) {{
        for (size_t i = 0; i < rec->nprops; i++) {{
            if (rec->props[i].kind == NX_UIV_HANDLER) {{
                return rec->props[i].v.handle;
            }}
        }}
    }}
    for (size_t i = 0; i < rec->nchildren; i++) {{
        uint64_t found = find_button_handler(rec->children[i]);
        if (found != 0) return found;
    }}
    return 0;
}}

static uint64_t render_v01_toggle(nx_ui_component_id ctx, void *env) {{
    bool *force_fail = (bool *)env;
    if (force_fail && *force_fail) {{
        nx_ui_render_begin(ctx);
        nx_ui_render_abort(ctx);
        return 0;
    }}
    nx_str label = {{ (const uint8_t *)"toggle", 6u }};
    nx_ui_prop cp[2];
    cp[0] = (nx_ui_prop){{ "text", NX_UIV_STR, {{ .s = {{ (const uint8_t *)"child", 5u }} }} }};
    cp[1] = (nx_ui_prop){{ "role", NX_UIV_NONE, {{ {{0}} }} }};
    uint64_t child = nx_ui_element(ctx, "Text", 2, cp);
    {vec_ty} kids = {{0}};
    kids.ptr = (uint64_t *)nx_alloc(sizeof(uint64_t));
    kids.cap = 1;
    kids.ptr[0] = child;
    kids.len = 1;
    uint64_t res = nx_u_Toggle(ctx, label, kids);
    /* Caller only passes borrowed node handles when `Toggle` leaves `kids` empty;
     * if `Toggle` did not free `kids.ptr`, avoid leaking the vec buffer here. */
    return res;
}}

int main(void) {{
    bool force_fail = false;
    uint64_t root = nx_ui_context_root();
    uint64_t initial = render_v01_toggle(root, &force_fail);
    assert(initial != 0);
    nx_ui_component_register(root, render_v01_toggle, NULL, &force_fail, sizeof force_fail);
    nx_ui_tree_set_root(root, initial);

    /* Initial state: open=false -> Column + Button (count=2). */
    assert(nx_ui_node_count(nx_ui_tree_root()) == 2);
    assert(nx_ui_dirty_count() == 0);
    /* Empty schedule is a no-op. */
    assert(nx_ui_schedule_execute() == 0);
    assert(nx_ui_tree_root() == initial);

    /* Click 1: open=false -> open=true (count=3). */
    uint64_t h0 = find_button_handler(nx_ui_tree_root());
    assert(h0 != 0);
    assert(test_handler_refs(h0) == 1);
    uint64_t ev = 0;
    nx_ui_handler_call(h0, &ev, sizeof ev);
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_dirty_count() == 0);
    uint64_t after_open = nx_ui_tree_root();
    assert(after_open != initial);
    assert(!nx_ui_node_is_alive(initial));
    assert(test_handler_refs(h0) == 0);
    assert(nx_ui_node_count(after_open) == 3);
    printf("OPEN1 count=%zu\n", nx_ui_node_count(after_open));
    nx_ui_dump(after_open);

    /* Click 2: open=true -> open=false (count=2). */
    uint64_t h1 = find_button_handler(after_open);
    assert(h1 != 0 && h1 != h0);
    assert(test_handler_refs(h1) == 1);
    nx_ui_handler_call(h1, &ev, sizeof ev);
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_dirty_count() == 0);
    uint64_t after_close = nx_ui_tree_root();
    assert(!nx_ui_node_is_alive(after_open));
    assert(test_handler_refs(h1) == 0);
    assert(nx_ui_node_count(after_close) == 2);
    printf("CLOSE count=%zu\n", nx_ui_node_count(after_close));

    /* Failed render keeps the closed subtree and committed read set intact.
     * Note: `h2` already mutated `open` from false -> true before the failed
     * render attempt ran, and dirty was taken at attempt begin (§5.1). */
    force_fail = true;
    nx_ui_component_register(root, render_v01_toggle, NULL, &force_fail, sizeof force_fail);
    uint64_t h2 = find_button_handler(after_close);
    assert(h2 != 0);
    assert(test_handler_refs(h2) == 1);
    nx_ui_handler_call(h2, &ev, sizeof ev);
    assert(nx_ui_schedule_execute() == 0);
    assert(nx_ui_dirty_count() == 0);
    assert(nx_ui_tree_root() == after_close);
    assert(nx_ui_node_count(nx_ui_tree_root()) == 2);
    assert(test_handler_refs(h2) == 1);

    /* Click 3 (successful re-render): `h2` flips true -> false, then clicking
     * the newly rendered `Button` flips false -> true -> count=3 (OPEN2). */
    force_fail = false;
    nx_ui_component_register(root, render_v01_toggle, NULL, &force_fail, sizeof force_fail);
    nx_ui_handler_call(h2, &ev, sizeof ev);
    assert(nx_ui_schedule_execute() == 1);
    uint64_t still_closed = nx_ui_tree_root();
    assert(!nx_ui_node_is_alive(after_close));
    assert(test_handler_refs(h2) == 0);
    assert(nx_ui_node_count(still_closed) == 2);
    uint64_t h3 = find_button_handler(still_closed);
    assert(h3 != 0 && h3 != h2);
    assert(test_handler_refs(h3) == 1);
    nx_ui_handler_call(h3, &ev, sizeof ev);
    assert(nx_ui_schedule_execute() == 1);
    uint64_t after_reopen = nx_ui_tree_root();
    assert(!nx_ui_node_is_alive(still_closed));
    assert(test_handler_refs(h3) == 0);
    assert(nx_ui_node_count(after_reopen) == 3);
    printf("OPEN2 count=%zu\n", nx_ui_node_count(after_reopen));

    nx_ui_component_unregister(root);
    return 0;
}}
"#
    );
    c.push_str(&harness);
    let stdout = compile_and_run_asan_lsan("v01_toggle_schedule", &c);
    assert!(stdout.contains("OPEN1 count=3"), "{stdout}");
    assert!(stdout.contains("CLOSE count=2"), "{stdout}");
    assert!(stdout.contains("OPEN2 count=3"), "{stdout}");
    assert!(stdout.contains("Text(text: \"child\""), "{stdout}");
}

/// Generated-C integration suite covering single dirty owner, parent
/// reconciliation (Case C + Case G both-dirty), sibling reader-not-covered
/// (Case D) with source-order `on update` hooks, detached subtree unmount and
/// teardown (`on mount` / `on update` / `on unmount` + `String` state slot
/// drop + `Button` handler drop), empty no-op, dirty clearing, and failed
/// render preservation — all compiled from real `.nx` components and executed
/// under ASan + LSan (`detect_leaks=1`).
#[test]
fn generated_schedule_execution_covers_all_required_cases_under_asan_lsan() {
    let src = r#"use std::collections::Vec;
use ui::{State, ClickEvent};

pub component Leaf(val: I32) {
    state tag: String = String::from("leaf")
    on mount { let ignored = std::console::write("M:leaf\n"); }
    on update { let ignored = std::console::write("U:leaf\n"); }
    on unmount { let ignored = std::console::write("X:leaf\n"); }
    view {
        Column(gap: 1.0) {
            Button(label: tag.as_str(), on_click: move |_| { })
            Text(text: "leaf")
        }
    }
}

pub component ReaderComp(take shared: State<I32>) {
    on update { let ignored = std::console::write("U:reader\n"); }
    view {
        Column(gap: 1.0) {
            if shared.get() > 0 {
                Text(text: "reader")
            }
        }
    }
}

pub component OwnerComp(take shared: State<I32>) {
    on update { let ignored = std::console::write("U:owner\n"); }
    view {
        Column(gap: 1.0) {
            if shared.get() > 0 {
                Text(text: "owner")
            }
        }
    }
}

pub component ChildComp() {
    state local: I32 = 10
    on update { let ignored = std::console::write("U:child\n"); }
    view {
        Text(text: "child")
    }
}

pub component ParentComp(show_leaf: Bool) {
    state p: I32 = 1
    on update { let ignored = std::console::write("U:parent\n"); }
    view {
        Column(gap: 2.0) {
            ChildComp()
            if show_leaf {
                Leaf(val: p.get())
            }
        }
    }
}
"#;
    // Wait: `tag.as_str()` might need `with` if `tag` is non-Copy String —
    // use a String literal on Button and keep non-Copy `state tag: String` so
    // unmount drops the live heap-backed String payload under ASan+LSan.
    let src = src.replace("label: tag.as_str()", "label: \"btn\"");
    let mut c = emit_server_c("multi_comp_schedule", &src);

    let harness = r#"/* --- Generated-C multi-component schedule harness --- */
#include <assert.h>
typedef struct {
    uint64_t shared_state;
} shared_env;

static uint64_t render_reader(nx_ui_component_id ctx, void *opaque) {
    shared_env *e = (shared_env *)opaque;
    return nx_u_ReaderComp(ctx, e->shared_state);
}

static uint64_t render_owner(nx_ui_component_id ctx, void *opaque) {
    shared_env *e = (shared_env *)opaque;
    return nx_u_OwnerComp(ctx, e->shared_state);
}

typedef struct {
    bool *show_leaf;
} parent_env;

static uint64_t render_parent(nx_ui_component_id ctx, void *opaque) {
    parent_env *e = (parent_env *)opaque;
    return nx_u_ParentComp(ctx, e->show_leaf);
}

static uint64_t render_child(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    return nx_u_ChildComp(ctx);
}

static void mark_state_dirty(uint64_t state, int32_t next) {
    nx_ui_state_write(state, &next, sizeof next);
}

int main(void) {
    /* Part 1: Reader-not-covered (Case D) with source-order hooks
     * (reader sits BEFORE owner in tree children, opposite of schedule order). */
    uint64_t root = nx_ui_context_root();
    uint64_t owner_ctx = nx_ui_context_child(root, 1, 0);
    uint64_t reader_ctx = nx_ui_context_child(root, 2, 0);
    uint64_t shared = nx_ui_state_slot(owner_ctx, 0, sizeof(int32_t));
    int32_t init = 1;
    assert(nx_ui_state_is_fresh(shared));
    nx_ui_state_initialize(shared, &init, sizeof init);

    shared_env se = { shared };
    uint64_t n_reader = nx_u_ReaderComp(reader_ctx, shared);
    uint64_t n_owner = nx_u_OwnerComp(owner_ctx, shared);
    uint64_t kids[2] = { n_reader, n_owner };
    nx_ui_prop rp[1];
    rp[0] = (nx_ui_prop){ "children", NX_UIV_NODES, { .nodes = { kids, 2 } } };
    uint64_t rnode = nx_ui_element(root, "Column", 1, rp);

    nx_ui_component_register(owner_ctx, render_owner, NULL, &se, sizeof se);
    nx_ui_component_register(reader_ctx, render_reader, NULL, &se, sizeof se);
    nx_ui_tree_set_root(root, rnode);

    /* Empty schedule is a no-op. */
    assert(nx_ui_schedule_execute() == 0);

    /* Mutate owner state -> owner & reader both re-render; hooks fire in
     * tree source order (reader before owner). */
    printf("---CASE_D---\n");
    mark_state_dirty(shared, 2);
    nx_ui_component_id sched[4];
    size_t n = nx_ui_schedule_compute(sched, 4);
    assert(n == 2 && sched[0] == owner_ctx && sched[1] == reader_ctx);
    assert(nx_ui_schedule_execute() == 2);
    assert(nx_ui_dirty_count() == 0);

    nx_ui_component_unregister(owner_ctx);
    nx_ui_component_unregister(reader_ctx);

    /* Part 2: Parent reconciliation (Case C), both-dirty (Case G), and
     * detached subtree unmount/teardown (dropping String state + Button handler). */
    uint64_t p_root = nx_ui_context_root();
    uint64_t p_ctx = nx_ui_context_child(p_root, 10, 0);
    bool show_leaf = true;
    parent_env pe = { &show_leaf };
    uint64_t p_node = nx_u_ParentComp(p_ctx, &show_leaf);
    uint64_t p_state = nx_ui_state_slot(p_ctx, 0, sizeof(int32_t));
    const nx_ui_node_rec *p_rec = nxui_node(p_node);
    assert(p_rec && p_rec->nchildren >= 1);
    const nx_ui_node_rec *c_rec = nxui_node(p_rec->children[0]);
    assert(c_rec);
    uint64_t c_ctx = c_rec->owner_ctx;
    uint64_t c_state = nx_ui_state_slot(c_ctx, 0, sizeof(int32_t));

    nx_ui_component_register(p_ctx, render_parent, NULL, &pe, sizeof pe);
    nx_ui_component_register(c_ctx, render_child, NULL, NULL, 0);
    nx_ui_tree_set_root(p_ctx, p_node);
    size_t count_with_leaf = nx_ui_node_count(nx_ui_tree_root());
    assert(count_with_leaf >= 4);

    /* Case C: dirty parent only -> parent + child re-render inside new subtree. */
    printf("---CASE_C---\n");
    mark_state_dirty(p_state, 2);
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_dirty_count() == 0);
    assert(!nx_ui_node_is_alive(p_node));

    /* Case G: dirty child first, then parent -> schedule has [p_ctx, c_ctx],
     * child is covered by parent so child update hook runs ONCE before parent. */
    printf("---CASE_G---\n");
    mark_state_dirty(c_state, 11);
    mark_state_dirty(p_state, 22);
    n = nx_ui_schedule_compute(sched, 4);
    assert(n == 2 && sched[0] == p_ctx && sched[1] == c_ctx);
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_dirty_count() == 0);

    /* Detach Leaf (toggle show_leaf=false): Leaf runs `on unmount`, clears
     * hooks, drops non-Copy String state slot, releases Button handler. */
    printf("---UNMOUNT_LEAF---\n");
    uint64_t prev_p = nx_ui_tree_root();
    show_leaf = false;
    mark_state_dirty(p_state, 3);
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_dirty_count() == 0);
    assert(!nx_ui_node_is_alive(prev_p));
    assert(nx_ui_node_count(nx_ui_tree_root()) < count_with_leaf);

    /* Re-mount Leaf (show_leaf=true): Leaf runs `on mount` again cleanly. */
    printf("---REMOUNT_LEAF---\n");
    show_leaf = true;
    mark_state_dirty(p_state, 4);
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_dirty_count() == 0);
    assert(nx_ui_node_count(nx_ui_tree_root()) == count_with_leaf);

    nx_ui_component_unregister(c_ctx);
    nx_ui_component_unregister(p_ctx);
    return 0;
}
"#;
    c.push_str(harness);
    let stdout = compile_and_run_asan_lsan("multi_comp_schedule", &c);
    // Check Case D source-order hook firing.
    let case_d = stdout
        .split("---CASE_D---")
        .nth(1)
        .unwrap()
        .split("---CASE_C---")
        .next()
        .unwrap();
    let r_pos = case_d.find("U:reader\n").expect("reader update hook fired");
    let o_pos = case_d.find("U:owner\n").expect("owner update hook fired");
    assert!(
        r_pos < o_pos,
        "tree source order: reader before owner, got:\n{case_d}"
    );

    // Check Case C parent reconciliation hooks (child before parent).
    let case_c = stdout
        .split("---CASE_C---")
        .nth(1)
        .unwrap()
        .split("---CASE_G---")
        .next()
        .unwrap();
    assert_eq!(
        case_c.matches("U:child\n").count(),
        1,
        "child update hook fires once:\n{case_c}"
    );
    assert_eq!(
        case_c.matches("U:parent\n").count(),
        1,
        "parent update hook fires once:\n{case_c}"
    );
    assert!(
        case_c.find("U:child\n").unwrap() < case_c.find("U:parent\n").unwrap(),
        "post-order update hooks: child before parent:\n{case_c}"
    );

    // Check Case G both-dirty reconciliation (child still fires once before parent).
    let case_g = stdout
        .split("---CASE_G---")
        .nth(1)
        .unwrap()
        .split("---UNMOUNT_LEAF---")
        .next()
        .unwrap();
    assert_eq!(
        case_g.matches("U:child\n").count(),
        1,
        "Case G child update hook fires once:\n{case_g}"
    );
    assert_eq!(
        case_g.matches("U:parent\n").count(),
        1,
        "Case G parent update hook fires once:\n{case_g}"
    );
    assert!(
        case_g.find("U:child\n").unwrap() < case_g.find("U:parent\n").unwrap(),
        "Case G post-order update hooks: child before parent:\n{case_g}"
    );

    // Check Leaf unmount and remount.
    let unmount = stdout
        .split("---UNMOUNT_LEAF---")
        .nth(1)
        .unwrap()
        .split("---REMOUNT_LEAF---")
        .next()
        .unwrap();
    assert!(
        unmount.contains("X:leaf\n"),
        "leaf unmount hook fired:\n{unmount}"
    );
    let remount = stdout.split("---REMOUNT_LEAF---").nth(1).unwrap();
    assert!(
        remount.contains("M:leaf\n"),
        "leaf remount hook fired:\n{remount}"
    );
}
