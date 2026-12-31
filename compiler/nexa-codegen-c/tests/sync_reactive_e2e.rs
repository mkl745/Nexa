//! Phase 09 9B.6a — sync reactive end-to-end samples (UI_LANGUAGE §10 V-01,
//! V-12, V-13; STATE_MODEL §5, §11).
//!
//! Each test compiles real `.nx` source through `build_file_profiled`-equivalent
//! codegen (`emit_c11`, RuntimeProfile::Server), links a C driver that calls
//! `nx_ui_run` with a scripted pump, and runs the binary under ASan + LSan.
//! Render counts are observed through the component's own `on mount` /
//! `on update` hooks (one `update` per re-render after mount, STATE_MODEL §11.6)
//! and through a root render probe for standalone roots. The pump prints a
//! `FRAME n` marker and a tree dump before every input, so each test asserts the
//! exact per-frame trace.
//!
//! Scope (9B.6a and 9B.6a-fix; see `reports/PHASE_09_9B6A_REPORT.md` and
//! `reports/PHASE_09_9B6A_FIX_REPORT.md`): the samples are exercised verbatim as
//! root components. Composed children with scalar or `take Handler` props are
//! registered per parent call, re-render alone on their own writes, and read
//! `borrow` scalars from runtime-owned storage. The composed shapes that are
//! still blocked (non-Copy borrow props, non-Copy take props and children) are
//! `#[ignore]`d with the exact reason. The guarded Pager variant is a
//! documented test-only deviation.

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
    emit_with_surface(tag, nx_source, Surface::Mixed)
}

/// Same pipeline as [`emit_server_result`] with an explicit source surface.
fn emit_with_surface(tag: &str, nx_source: &str, surface: Surface) -> Result<String, Vec<String>> {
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

fn fixture(name: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../nexa-hir/tests/fixtures/ui")
        .join(name);
    fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()))
}

/// Vec parameter type name for a generated component (`nx_vec_N`), parsed from
/// the forward declaration the way the existing V-01 harnesses do.
fn vec_type(c: &str, component: &str) -> String {
    let needle = format!("nx_u_{component}(");
    let sig = c
        .lines()
        .find(|l| l.contains(&needle) && l.contains(';'))
        .unwrap_or_else(|| panic!("forward declaration of {component}"));
    sig.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .find(|tok| tok.starts_with("nx_vec_"))
        .unwrap_or_else(|| panic!("Vec parameter of {component}"))
        .to_string()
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

/// Output printed before `FRAME 0`: the initial render and mount markers.
fn prelude(stdout: &str) -> Vec<&str> {
    stdout
        .lines()
        .take_while(|l| !l.starts_with("FRAME "))
        .collect()
}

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

/// Render and callback markers of one step (`R:` root render, `U:`/`M:` hook
/// prints, `P:` handler prints). Tree-dump lines are excluded.
fn markers(frame: &[String]) -> Vec<&str> {
    frame
        .iter()
        .map(|s| s.as_str())
        .filter(|s| {
            s.starts_with("U:") || s.starts_with("M:") || s.starts_with("R:") || s.starts_with("P:")
        })
        .collect()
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

/// Harness-side counterpart of the Pager's `on_page` handler: a C handler that
/// prints every value it receives.
const ON_PAGE_PROBE: &str = r#"
static uint64_t g_on_page;

static void on_page_call(void *env, void *event_ptr, size_t event_size) {
    (void)env;
    assert(event_size == sizeof(int32_t));
    printf("P:%d\n", (int)*(int32_t *)event_ptr);
}

static uint64_t render_pager_root(nx_ui_component_id ctx, void *env) {
    (void)env;
    printf("R:pager\n");
    uint64_t h = nx_ui_handler_retain(g_on_page);
    return nx_u_Pager(ctx, &g_page_count, h);
}
"#;

const PAGER_MAIN: &str = "    g_on_page = nx_ui_handler_new_erased(on_page_call, NULL, NULL, 0);\n    uint64_t root = nx_ui_context_root();\n    int rc = nx_ui_run(root, render_pager_root, NULL, NULL, 0, pump, NULL);\n    assert(rc == 0);\n    nx_ui_handler_drop(g_on_page);";

/// Pager with its update guard changed to require `page > 0`. This is a
/// test-only deviation from the verbatim sample; see the runaway test.
/// The V-13 sample with the previous (pre-§10 correction) clamp guard, which
/// has no `page_count > 0` term. Used only to show the §8.5 diagnostic.
fn pager_previous_wording() -> String {
    let src = fixture("v13_pager_compact.nx");
    let corrected = "if page_count > 0 && page.get() >= page_count { page.set(0) }";
    assert_eq!(
        src.matches(corrected).count(),
        1,
        "Pager clamp guard not found"
    );
    src.replace(corrected, "if page.get() >= page_count { page.set(0) }")
}

// ---------------------------------------------------------------------------
// V-01 / V-12 — standalone verbatim roots.
// ---------------------------------------------------------------------------

/// V-01 `Toggle` (verbatim fixture), root component. Scripted: open, close,
/// open, then one discarded event (no input). Each input renders once; the
/// discarded event renders nothing (STATE_MODEL §11.1–11.2).
#[test]
fn v01_toggle_verbatim_end_to_end_through_ui_run() {
    let c = emit_server_c("v01_e2e", &fixture("v01_toggle.nx"));
    let vt = vec_type(&c, "Toggle");
    let root = format!(
        r#"
static uint64_t render_root(nx_ui_component_id ctx, void *env) {{
    (void)env;
    printf("R:toggle\n");
    nx_str label = {{ (const uint8_t *)"toggle", 6u }};
    nx_ui_prop cp[1];
    cp[0] = (nx_ui_prop){{ "text", NX_UIV_STR, {{ .s = {{ (const uint8_t *)"child", 5u }} }} }};
    uint64_t child = nx_ui_element(ctx, "Text", 1, cp);
    {vt} kids = {{0}};
    kids.ptr = (uint64_t *)nx_alloc(sizeof(uint64_t));
    kids.cap = 1;
    kids.ptr[0] = child;
    kids.len = 1;
    return nx_u_Toggle(ctx, label, kids);
}}
"#
    );
    let steps: [Step; 4] = [
        ("toggle", false, -1),
        ("toggle", false, -1),
        ("toggle", false, -1),
        ("", true, -1),
    ];
    let src = driver(&c, "", &steps, &root, RUN_NX_UI_RUN);
    let stdout = run_ok("v01_e2e", &src);

    assert_eq!(prelude(&stdout), vec!["R:toggle"], "{stdout}");
    let f = frames(&stdout);
    assert_eq!(f.len(), 5, "{stdout}");
    assert_eq!(
        markers(&f[0]),
        vec!["R:toggle"],
        "open renders once\n{stdout}"
    );
    assert_eq!(
        markers(&f[1]),
        vec!["R:toggle"],
        "close renders once\n{stdout}"
    );
    assert_eq!(
        markers(&f[2]),
        vec!["R:toggle"],
        "reopen renders once\n{stdout}"
    );
    assert!(
        markers(&f[3]).is_empty(),
        "discarded event renders nothing\n{stdout}"
    );
    // Tree reflects state: child absent while closed, present while open.
    assert!(!tree_at(&f, 0).contains("\"child\""), "{stdout}");
    assert!(tree_at(&f, 1).contains("Text(text: \"child\")"), "{stdout}");
    assert!(!tree_at(&f, 2).contains("\"child\""), "{stdout}");
    assert!(tree_at(&f, 3).contains("Text(text: \"child\")"), "{stdout}");
    assert_eq!(
        tree_at(&f, 3),
        tree_at(&f, 4),
        "no-op frame leaves the tree unchanged"
    );
}

/// V-12 `Card` (verbatim fixture), root component. Scripted: collapse, expand,
/// then one discarded event. The fallback `Text(title_len)` branch shows only
/// while collapsed, and `title_len` is the byte length of "Card" (4).
#[test]
fn v12_card_verbatim_end_to_end_through_ui_run() {
    let c = emit_server_c("v12_e2e", &fixture("v12_card_compact.nx"));
    let vt = vec_type(&c, "Card");
    let root = format!(
        r#"
static uint64_t render_root(nx_ui_component_id ctx, void *env) {{
    (void)env;
    printf("R:card\n");
    nx_str title = {{ (const uint8_t *)"Card", 4u }};
    nx_ui_prop cp[1];
    cp[0] = (nx_ui_prop){{ "text", NX_UIV_STR, {{ .s = {{ (const uint8_t *)"body", 4u }} }} }};
    uint64_t child = nx_ui_element(ctx, "Text", 1, cp);
    {vt} kids = {{0}};
    kids.ptr = (uint64_t *)nx_alloc(sizeof(uint64_t));
    kids.cap = 1;
    kids.ptr[0] = child;
    kids.len = 1;
    return nx_u_Card(ctx, title, kids);
}}
"#
    );
    let steps: [Step; 3] = [("toggle", false, -1), ("toggle", false, -1), ("", true, -1)];
    let src = driver(&c, "", &steps, &root, RUN_NX_UI_RUN);
    let stdout = run_ok("v12_e2e", &src);

    let f = frames(&stdout);
    assert_eq!(f.len(), 4, "{stdout}");
    assert_eq!(markers(&f[0]), vec!["R:card"], "{stdout}");
    assert_eq!(markers(&f[1]), vec!["R:card"], "{stdout}");
    assert!(
        markers(&f[2]).is_empty(),
        "discarded event renders nothing\n{stdout}"
    );
    // Expanded: children shown, no fallback text.
    assert!(tree_at(&f, 0).contains("Text(text: \"body\")"), "{stdout}");
    assert!(!tree_at(&f, 0).contains("Text(text: 4"), "{stdout}");
    // Collapsed: fallback `Text(title_len)` = 4, children hidden.
    assert!(tree_at(&f, 1).contains("Text(text: 4"), "{stdout}");
    assert!(!tree_at(&f, 1).contains("\"body\""), "{stdout}");
    // Expanded again.
    assert!(tree_at(&f, 2).contains("Text(text: \"body\")"), "{stdout}");
}

// ---------------------------------------------------------------------------
// V-13 — standalone verbatim Pager root.
// ---------------------------------------------------------------------------

/// V-13 `Pager` (verbatim), root with `page_count` fixed at 3: `next`, `next`,
/// `prev`, then a discarded event. Each callback arrives with the page value,
/// `next` is disabled on the last page, and each input renders once.
#[test]
fn v13_pager_verbatim_next_prev_end_to_end_through_ui_run() {
    let c = emit_server_c("v13_e2e", &fixture("v13_pager_compact.nx"));
    let steps: [Step; 4] = [
        ("next", false, -1),
        ("next", false, -1),
        ("prev", false, -1),
        ("", true, -1),
    ];
    let src = driver(&c, ON_PAGE_PROBE, &steps, "", PAGER_MAIN);
    let stdout = run_ok("v13_e2e", &src);

    let f = frames(&stdout);
    assert_eq!(f.len(), 5, "{stdout}");
    assert_eq!(markers(&f[0]), vec!["P:1", "R:pager"], "{stdout}");
    assert_eq!(markers(&f[1]), vec!["P:2", "R:pager"], "{stdout}");
    assert_eq!(markers(&f[2]), vec!["P:1", "R:pager"], "{stdout}");
    assert!(
        markers(&f[3]).is_empty(),
        "discarded event renders nothing\n{stdout}"
    );
    assert_eq!(prelude(&stdout), vec!["R:pager"], "{stdout}");
    // Payload mapping: `on_page` receives the 0-based index (`page.get()` after
    // the update), while the label shows `page + 1`. After the first `next`
    // the callback gets 1 and the label reads 2.
    assert!(tree_at(&f, 1).contains("Text(text: 2,"), "{stdout}");
    assert_eq!(markers(&f[0]), vec!["P:1", "R:pager"], "{stdout}");
    // Page 0 at start: prev disabled, next enabled, label 1.
    assert!(
        tree_at(&f, 0).contains("Button(label: \"prev\", on_click: <handler>, enabled: false"),
        "{stdout}"
    );
    assert!(tree_at(&f, 0).contains("Text(text: 1,"), "{stdout}");
    // Page 2 of 3 is the last page: next disabled.
    assert!(tree_at(&f, 2).contains("Text(text: 3,"), "{stdout}");
    assert!(
        tree_at(&f, 2).contains("Button(label: \"next\", on_click: <handler>, enabled: false"),
        "{stdout}"
    );
    // Back to page 1 of 3.
    assert!(tree_at(&f, 3).contains("Text(text: 2,"), "{stdout}");
}

/// Conditional branch and Fragment ordinal (V-13, §5.2): the `page_count`
/// changes from 3 to 5 while the Row branch stays the same. The user's page
/// (2, after one `next`) must survive that re-render, and the next button must
/// become enabled again.
#[test]
fn v13_pager_page_count_change_keeps_row_branch_state() {
    let c = emit_server_c("v13_count", &fixture("v13_pager_compact.nx"));
    let steps: [Step; 3] = [("next", false, -1), ("next", false, 5), ("", true, -1)];
    let src = driver(&c, ON_PAGE_PROBE, &steps, "", PAGER_MAIN);
    let stdout = run_ok("v13_count", &src);

    let f = frames(&stdout);
    assert_eq!(f.len(), 4, "{stdout}");
    // Step 1 sets page_count to 5, then clicks next (page 1 -> 2).
    assert_eq!(markers(&f[1]), vec!["P:2", "R:pager"], "{stdout}");
    assert!(
        tree_at(&f, 2).contains("Text(text: 3,"),
        "page survives the count change\n{stdout}"
    );
    assert!(
        tree_at(&f, 2).contains("Button(label: \"next\", on_click: <handler>, enabled: true"),
        "{stdout}"
    );
    assert!(markers(&f[2]).is_empty(), "{stdout}");
}

/// Verbatim V-13 with `page_count` set to 0 — finding. The update hook guard
/// `page >= page_count` is true on every render when the count is 0, and
/// `set()` always marks dirty (STATE_MODEL §3.2, §11.5), so the hook keeps
/// scheduling itself. The §5.3 guard must abort with the runaway diagnostic.
/// The "No pages" branch is rendered first.
/// Q3 (UI_LANGUAGE §10 V-13, §8.5): the corrected verbatim sample at count 0.
/// Step 1 sets the count to 0 and clicks the `next` button that was rendered at
/// count 3 (page 2). The empty branch renders "No pages"; the update hook's
/// guard `page_count > 0` is false, so it performs no write and the tree
/// settles without a runaway report.
#[test]
fn v13_pager_verbatim_zero_count_settles_on_no_pages_without_write() {
    let c = emit_server_c("v13_zero", &fixture("v13_pager_compact.nx"));
    let steps: [Step; 2] = [("next", false, -1), ("next", false, 0)];
    let src = driver(&c, ON_PAGE_PROBE, &steps, "", PAGER_MAIN);
    let stdout = run_ok("v13_zero", &src);
    assert!(!stdout.contains("runaway"), "{stdout}");
    let f = frames(&stdout);
    assert_eq!(f.len(), 3, "{stdout}");
    assert!(stdout.contains("P:2"), "{stdout}");
    assert!(
        tree_at(&f, 2).contains("Text(text: \"No pages\""),
        "{stdout}"
    );
    assert!(!tree_at(&f, 2).contains("Button"), "{stdout}");
    assert!(
        markers(&f[2]).is_empty(),
        "the empty render performs no write, so the next frame is a no-op\n{stdout}"
    );
}

/// The previous wording (no `page_count > 0` term) is not a terminating
/// update hook at count 0: `0 >= 0` stays true, every render writes 0, and the
/// §5.3 / §8.5 detector reports the runaway with the component's context.
/// This pins the diagnostic that the corrected guard avoids.
#[test]
fn v13_pager_previous_wording_at_zero_count_is_diagnosed_as_runaway() {
    let c = emit_server_c("v13_prev", &pager_previous_wording());
    // step 1: set count 0, then click next; the render takes the "No pages" branch.
    let steps: [Step; 2] = [("next", false, -1), ("next", false, 0)];
    let src = driver(&c, ON_PAGE_PROBE, &steps, "", PAGER_MAIN);
    let out = compile_and_run("v13_prev", &src);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        !out.status.success(),
        "previous wording with count 0 must not settle\n{stdout}"
    );
    assert!(stderr.contains("runaway update loop"), "{stderr}");
    assert!(stderr.contains("pending component ctx"), "{stderr}");
    assert!(stdout.contains("P:2"), "{stdout}");
}

/// Several writes in one frame coalesce to one render, and the final state is
/// consistent (STATE_MODEL §5.1, §11.2). Two `next` handler calls land before one
/// schedule execution: the page goes 0 -> 2, both callbacks see their own page,
/// the owner renders once, and an empty frame renders nothing.
#[test]
fn v13_pager_two_writes_in_one_frame_render_once() {
    let c = emit_server_c("v13_coalesce", &fixture("v13_pager_compact.nx"));
    let extra = format!(
        "{ON_PAGE_PROBE}\n{}",
        r#"
static uint64_t find_on_click(uint64_t node, const char *label) {
    uint64_t btn = find_button(node, label);
    if (btn == 0) return 0;
    const nx_ui_node_rec *rec = nxui_node(btn);
    for (size_t i = 0; i < rec->nprops; i++) {
        if (rec->props[i].kind == NX_UIV_HANDLER && strcmp(rec->props[i].name, "on_click") == 0) {
            return rec->props[i].v.handle;
        }
    }
    return 0;
}
"#
    );
    let main_body = r#"    g_on_page = nx_ui_handler_new_erased(on_page_call, NULL, NULL, 0);
    uint64_t root = nx_ui_context_root();
    nx_ui_component_register(root, render_pager_root, NULL, NULL, 0);
    uint64_t initial = render_pager_root(root, NULL);
    nx_ui_tree_set_root(root, initial);
    uint64_t h = find_on_click(nx_ui_tree_root(), "next");
    assert(h != 0);
    uint64_t ev = 0;
    printf("TICK 1\n");
    nx_ui_handler_call(h, &ev, sizeof ev);
    nx_ui_handler_call(h, &ev, sizeof ev);
    nx_ui_schedule_execute();
    nx_ui_dump(nx_ui_tree_root());
    printf("TICK 2\n");
    nx_ui_schedule_execute();
    nx_ui_tree_shutdown();
    nx_ui_handler_drop(g_on_page);"#;
    let src = driver(&c, &extra, &[("", true, -1)], "", main_body);
    let stdout = run_ok("v13_coalesce", &src);

    let after_tick1 = stdout
        .split("TICK 1\n")
        .nth(1)
        .unwrap()
        .split("TICK 2\n")
        .next()
        .unwrap();
    let tick1: Vec<&str> = after_tick1
        .lines()
        .filter(|l| l.starts_with("P:") || l.starts_with("R:"))
        .collect();
    assert_eq!(tick1, vec!["P:1", "P:2", "R:pager"], "{stdout}");
    assert!(
        after_tick1.contains("Text(text: 3,"),
        "final page is 2 (label 3 is page+1)\n{stdout}"
    );
    let after_tick2 = stdout.split("TICK 2\n").nth(1).unwrap();
    assert!(
        !after_tick2.contains("R:pager") && !after_tick2.contains("P:"),
        "{stdout}"
    );
}

// ---------------------------------------------------------------------------
// Composition (9B.6a-fix): child components are registered with the scheduler,
// re-render alone on their own writes, and keep state across parent renders.
// ---------------------------------------------------------------------------

/// A named child with a scalar state and a render-count print (`let` runs
/// once per render of the instance, §11.6). Its button label is `label`.
fn tally_component(name: &str, label: &str) -> String {
    format!(
        r#"
pub component {name}() {{
    state count: I32 = 0
    let ignored = std::console::write("R:{name}\n")
    view {{
        Row(gap: 2.0) {{
            Button(label: "{label}", on_click: move |_| count.set(count.get() + 1))
            Text(text: count.get())
        }}
    }}
}}
"#
    )
}

/// Root render for a `Host` root that counts its own renders.
const HOST_ROOT_RENDER: &str = r#"
static uint64_t render_root(nx_ui_component_id ctx, void *env) {
    (void)env;
    printf("R:host\n");
    return nx_u_Host(ctx);
}
"#;

fn compile_composed(tag: &str, nx: &str) -> String {
    let src_nx = format!("use ui::{{State, Handler, ClickEvent}};\n{nx}");
    emit_server_c(tag, &src_nx)
}

/// Host with a `Tally` child. (1) The child's own write re-renders only the
/// child: the parent prints no `R:host`, the child prints `R:Tally` once, and
/// the tree shows the new value. (2) A parent write re-renders the parent and
/// the child (child of a dirty parent, §6.6); the child keeps its state
/// (identity preserved, §4.6). (3) A no-op frame renders nothing. The dirty
/// count is zero at every input boundary (no runaway).
#[test]
fn composed_child_self_write_rerenders_only_the_child_and_keeps_state() {
    let host = r#"
pub component Host() {
    state flag: I32 = 0
    view {
        Column(gap: 2.0) {
            Button(label: "host", on_click: move |_| flag.set(flag.get() + 1))
            Tally()
        }
    }
}
"#;
    let nx = format!("{}\n{host}", tally_component("Tally", "tally"));
    let c = compile_composed("child_self", &nx);
    let steps: [Step; 4] = [
        ("tally", false, -1),
        ("tally", false, -1),
        ("host", false, -1),
        ("", true, -1),
    ];
    let src = driver(&c, "", &steps, HOST_ROOT_RENDER, RUN_NX_UI_RUN);
    let stdout = run_ok("child_self", &src);

    assert_eq!(
        prelude(&stdout),
        vec!["R:host", "R:Tally"],
        "mount: parent then child\n{stdout}"
    );
    let f = frames(&stdout);
    assert_eq!(f.len(), 5, "{stdout}");
    for (k, frame) in f.iter().enumerate() {
        assert!(
            frame.iter().any(|l| l == "DIRTY 0"),
            "no pending dirty work at input boundary {k}\n{stdout}"
        );
    }
    // Step 0: child write only.
    assert_eq!(
        markers(&f[0]),
        vec!["R:Tally"],
        "child renders once, parent does not\n{stdout}"
    );
    assert!(tree_at(&f, 1).contains("Text(text: 1"), "{stdout}");
    // Step 1: child write only again.
    assert_eq!(markers(&f[1]), vec!["R:Tally"], "{stdout}");
    assert!(tree_at(&f, 2).contains("Text(text: 2"), "{stdout}");
    // Step 2: parent write re-renders the parent and the child; child keeps 2.
    assert_eq!(markers(&f[2]), vec!["R:host", "R:Tally"], "{stdout}");
    assert!(
        tree_at(&f, 3).contains("Text(text: 2"),
        "child state preserved across parent render\n{stdout}"
    );
    // Step 3: no-op frame renders nothing.
    assert!(markers(&f[3]).is_empty(), "{stdout}");
    assert_eq!(tree_at(&f, 3), tree_at(&f, 4), "{stdout}");
}

/// Two clean siblings under a clean parent. Writing one child re-renders that
/// child alone: the clean sibling gets zero renders and the clean parent is
/// not rendered (§11.3, §11.4). Distinct labels select the child to click.
#[test]
fn composed_clean_sibling_gets_zero_renders() {
    let host = r#"
pub component Host() {
    view {
        Column(gap: 2.0) {
            TallyA()
            TallyB()
        }
    }
}
"#;
    let nx = format!(
        "{}\n{}\n{host}",
        tally_component("TallyA", "a"),
        tally_component("TallyB", "b")
    );
    let c = compile_composed("clean_sibling", &nx);
    let steps: [Step; 2] = [("a", false, -1), ("", true, -1)];
    let src = driver(&c, "", &steps, HOST_ROOT_RENDER, RUN_NX_UI_RUN);
    let stdout = run_ok("clean_sibling", &src);

    let f = frames(&stdout);
    assert_eq!(f.len(), 3, "{stdout}");
    assert_eq!(
        markers(&f[0]),
        vec!["R:TallyA"],
        "only the written child renders\n{stdout}"
    );
    assert!(markers(&f[1]).is_empty(), "{stdout}");
    assert!(
        f.iter().all(|fr| fr.iter().any(|l| l == "DIRTY 0")),
        "{stdout}"
    );
}

/// Host with a `Pager` child (scalar `borrow` prop + `take Handler`). `next`
/// re-renders only the Pager. `less` shrinks `page_count` to the current page
/// count, so the Pager's `on update` hook must read the current `borrow` prop
/// and clamp the page. The runtime runs one schedule tick per pump-served input
/// (OQ-UI-21 keeps that contract open), so the hook's follow-up render is
/// applied at the next input tick: pending at the `less` frame and applied at
/// the following no-op frame. A stale or dangling prop would leave page 3
/// displayed; ASan covers any read of a freed env.
#[test]
fn composed_pager_under_host_reads_current_borrowed_prop_in_update_hook() {
    let host = r#"
pub component Host() {
    state count: I32 = 3
    view {
        Column(gap: 2.0) {
            Button(label: "more", on_click: move |_| count.set(count.get() + 1))
            Button(label: "less", on_click: move |_| count.set(count.get() - 1))
            Pager(page_count: count.get(), on_page: Handler::new(move |p: I32| { }))
        }
    }
}
"#;
    let nx = format!("{}\n{host}", fixture("v13_pager_compact.nx"));
    let c = compile_composed("host_pager", &nx);
    let steps: [Step; 4] = [
        ("next", false, -1),
        ("next", false, -1),
        ("less", false, -1),
        ("", true, -1),
    ];
    let src = driver(&c, "", &steps, HOST_ROOT_RENDER, RUN_NX_UI_RUN);
    let stdout = run_ok("host_pager", &src);

    let f = frames(&stdout);
    assert_eq!(f.len(), 5, "{stdout}");
    // Child-only renders: no R:host on the two `next` clicks.
    assert!(!markers(&f[0]).contains(&"R:host"), "{stdout}");
    assert!(!markers(&f[1]).contains(&"R:host"), "{stdout}");
    assert!(tree_at(&f, 2).contains("Text(text: 3,"), "{stdout}");
    // Parent write: the parent renders, the Pager re-renders with count 2 and
    // its hook schedules the clamp (page 2 >= 2) for the next tick.
    assert!(markers(&f[2]).contains(&"R:host"), "{stdout}");
    assert!(
        f[3].iter().any(|l| l == "DIRTY 1"),
        "the update-hook clamp is pending at the less frame\n{stdout}"
    );
    assert!(
        tree_at(&f, 3).contains("Text(text: 3,"),
        "pre-clamp display\n{stdout}"
    );
    // Next tick applies the clamp: page 0, label 1, no pending work left.
    assert!(f[4].iter().any(|l| l == "DIRTY 0"), "{stdout}");
    assert!(
        tree_at(&f, 4).contains("Text(text: 1,"),
        "update hook read the current borrowed count and clamped\n{stdout}"
    );
    assert!(
        tree_at(&f, 4).contains("Button(label: \"next\", on_click: <handler>, enabled: true"),
        "{stdout}"
    );
}

/// Ignored. A composed child with a non-Copy `borrow str` property is not a
/// registrable shape in this step, so it keeps the direct call and is not
/// re-renderable. Expected behavior once the spec question is answered: the
/// child re-renders alone on its own write. Observed: the runaway diagnostic.
/// Q1 (UI_LANGUAGE §4.2, STATE_MODEL §5.4): a `borrow str` property receives a
/// string literal written directly as the element argument. Its bytes are
/// static, so the child stores the `nx_str` value and re-renders alone on its
/// own write.
#[test]
fn composed_borrow_str_literal_child_rerenders_on_self_write() {
    let child = r#"
pub component Labeled(label: borrow str) {
    state count: I32 = 0
    view {
        Row(gap: 2.0) {
            Button(label: "lab", on_click: move |_| count.set(count.get() + 1))
            Text(text: count.get())
        }
    }
}
"#;
    let host = r#"
pub component Host() {
    view {
        Column(gap: 2.0) {
            Labeled(label: "x")
        }
    }
}
"#;
    let nx = format!("{child}\n{host}");
    let c = compile_composed("borrow_str_child", &nx);
    let steps: [Step; 1] = [("lab", false, -1)];
    let src = driver(&c, "", &steps, HOST_ROOT_RENDER, RUN_NX_UI_RUN);
    let stdout = run_ok("borrow_str_child", &src);
    let f = frames(&stdout);
    assert!(tree_at(&f, 1).contains("Text(text: 1"), "{stdout}");
}

// ---------------------------------------------------------------------------
// 9B.6a-spec (Q1–Q3): composed-prop lifetime and empty-collection pager.
// ---------------------------------------------------------------------------

/// The `Labeled` child used by the Q1 tests (a scalar state and one `borrow str`).
const LABELED_CHILD: &str = r#"
pub component Labeled(label: borrow str) {
    state count: I32 = 0
    view {
        Row(gap: 2.0) {
            Button(label: "lab", on_click: move |_| count.set(count.get() + 1))
            Text(text: count.get())
        }
    }
}
"#;

/// Q1 (UI_LANGUAGE §4.2, §9.6, STATE_MODEL §5.4): a `borrow str` property that
/// is forwarded to a child is rejected with E0412. The forwarded view came
/// from the caller of the middle component, and the child could read it after
/// that frame returns. The consequence is that such forwarding needs `take`.
#[test]
fn composed_forwarded_borrow_str_prop_is_rejected_e0412() {
    let middle = r#"
pub component Middle(title: borrow str) {
    view {
        Column(gap: 2.0) {
            Labeled(label: title)
        }
    }
}
"#;
    let host = r#"
pub component Host() {
    view {
        Column(gap: 2.0) {
            Middle(title: "x")
        }
    }
}
"#;
    let nx = format!("use ui::{{State, Handler, ClickEvent}};\n{LABELED_CHILD}\n{middle}\n{host}");
    let err = emit_server_result("borrow_forward", &nx)
        .expect_err("a forwarded borrow str argument must be rejected");
    let joined = err.join("\n");
    assert!(joined.contains("E0412"), "{joined}");
    assert!(
        joined.contains("`label`") && joined.contains("Labeled"),
        "{joined}"
    );
}

/// Q1 (UI_LANGUAGE §4.2): a non-Copy aggregate passed by `borrow` is rejected
/// with E0412, for the same reason as a non-literal view: the child cannot
/// keep a borrow of a caller-frame value. The `take` spelling is the fix.
#[test]
fn composed_non_copy_struct_borrow_is_rejected_e0412() {
    let nx = r#"
pub struct Bag { n: I32 }

pub component Bagged(b: borrow Bag) {
    view {
        Text(text: b.n)
    }
}

pub component Host() {
    view {
        Column(gap: 2.0) {
            Bagged(b: Bag { n: 3 })
        }
    }
}
"#;
    let err = emit_server_result("non_copy_borrow", nx)
        .expect_err("a non-Copy borrow argument must be rejected");
    let joined = err.join("\n");
    assert!(joined.contains("E0412"), "{joined}");
    assert!(
        joined.contains("`b`") && joined.contains("Bagged"),
        "{joined}"
    );
}

/// Q1 (STATE_MODEL §5.4): a `str` local assigned once from a string literal is
/// still a literal (static bytes), so the element site is accepted.
#[test]
fn composed_borrow_str_let_bound_literal_is_accepted() {
    let host = r#"
pub component Host() {
    let t = "x"
    view {
        Column(gap: 2.0) {
            Labeled(label: t)
        }
    }
}
"#;
    let nx = format!("use ui::{{State, Handler, ClickEvent}};\n{LABELED_CHILD}\n{host}");
    emit_server_result("borrow_let_literal", &nx)
        .unwrap_or_else(|d| panic!("let-bound literal must be accepted:\n{}", d.join("\n")));
}

/// Q1 (STATE_MODEL §5.4): a `Copy` aggregate passed by `borrow` is stored in
/// child-owned storage by value. The child re-renders alone on its own write
/// and reads the stored value (`p.x` = 5, count 1 after one click).
#[test]
fn composed_copy_struct_borrow_child_rerenders_on_self_write() {
    let nx = r#"
use ui::{State, ClickEvent};

#[derive(Clone, Copy)]
pub struct Dot { x: I32, y: I32 }

pub component Dotted(p: borrow Dot) {
    state count: I32 = 0
    view {
        Row(gap: 2.0) {
            Button(label: "dot", on_click: move |_| count.set(count.get() + 1))
            Text(text: count.get() + p.x)
        }
    }
}

pub component Host() {
    view {
        Column(gap: 2.0) {
            Dotted(p: Dot { x: 5, y: 6 })
        }
    }
}
"#;
    let c = emit_server_c("copy_struct_borrow", nx);
    // The child's env stores the Copy struct by value (not a pointer into the
    // caller's frame): the env struct for `Dotted` has a `Dot`-typed field.
    let env_at = c
        .find("typedef struct nx_cenv_")
        .unwrap_or_else(|| panic!("no composed env struct emitted\n{c}"));
    let env_block = &c[env_at..env_at + c[env_at..].find("} nx_cenv_").unwrap_or(200)];
    assert!(
        env_block
            .lines()
            .any(|l| l.trim_start().starts_with("nx_t_Dot") && l.trim_end().ends_with(" f0;")),
        "env does not hold Dot by value:\n{env_block}"
    );
    let steps: [Step; 1] = [("dot", false, -1)];
    let src = driver(&c, "", &steps, HOST_ROOT_RENDER, RUN_NX_UI_RUN);
    let stdout = run_ok("copy_struct_borrow", &src);
    let f = frames(&stdout);
    assert!(tree_at(&f, 0).contains("Text(text: 5"), "{stdout}");
    assert!(tree_at(&f, 1).contains("Text(text: 6"), "{stdout}");
    assert!(
        !markers(&f[1]).contains(&"R:host"),
        "the child's own write must not render the parent\n{stdout}"
    );
}

/// Composed `Toggle` with `take children` (V-01 shape, UI_LANGUAGE §4.3, §8.2):
/// `children` are attached only while `open`. Its own writes re-render the
/// child alone; the children are retained in the env across those renders
/// (STATE_MODEL §5.4, 9B.6a Q2).
fn toggle_with_children_component() -> &'static str {
    r#"
use std::collections::Vec;
use ui::{State, ClickEvent};

pub component Toggle(take children: Vec<ui::Node>) {
    state open: Bool = false
    let ignored = std::console::write("R:Toggle\n")
    view {
        Column(gap: 4.0) {
            Button(label: "toggle", on_click: move |_| open.set(!open.get()))
            if open.get() {
                { children }
            }
        }
    }
}
"#
}

/// Child-only render of a `take children` component keeps the children
/// (the pending Q2 gap, now closed). Each click re-renders `Wrap` alone; the
/// retained `Text` stays in the tree across renders.
#[test]
fn composed_take_children_child_only_render_keeps_children() {
    let child = r#"
use std::collections::Vec;
use ui::{State, ClickEvent};

pub component Wrap(take children: Vec<ui::Node>) {
    state count: I32 = 0
    let ignored = std::console::write("R:Wrap\n")
    view {
        Column(gap: 2.0) {
            Button(label: "wrap", on_click: move |_| count.set(count.get() + 1))
            Text(text: count.get())
            { children }
        }
    }
}
"#;
    let host = r#"
pub component Host() {
    view {
        Column(gap: 2.0) {
            Wrap { Text(text: "inner") }
        }
    }
}
"#;
    let nx = format!("{child}\n{host}");
    let c = compile_composed("wrap_children", &nx);
    let steps: [Step; 3] = [("wrap", false, -1), ("wrap", false, -1), ("", true, -1)];
    let src = driver(&c, "", &steps, HOST_ROOT_RENDER, RUN_NX_UI_RUN);
    let stdout = run_ok("wrap_children", &src);

    assert_eq!(prelude(&stdout), vec!["R:host", "R:Wrap"], "{stdout}");
    let f = frames(&stdout);
    assert_eq!(f.len(), 4, "{stdout}");
    for (k, frame) in f.iter().enumerate() {
        assert!(
            frame.iter().any(|l| l == "DIRTY 0"),
            "dirty at {k}\n{stdout}"
        );
    }
    assert_eq!(
        markers(&f[0]),
        vec!["R:Wrap"],
        "child-only render\n{stdout}"
    );
    assert!(tree_at(&f, 1).contains("inner"), "children kept\n{stdout}");
    assert!(tree_at(&f, 1).contains("Text(text: 1"), "{stdout}");
    assert_eq!(markers(&f[1]), vec!["R:Wrap"], "{stdout}");
    assert!(tree_at(&f, 2).contains("inner"), "children kept\n{stdout}");
    assert!(tree_at(&f, 2).contains("Text(text: 2"), "{stdout}");
    assert!(
        markers(&f[2]).is_empty(),
        "no-op frame renders nothing\n{stdout}"
    );
    assert_eq!(tree_at(&f, 2), tree_at(&f, 3), "{stdout}");
}

/// Parent re-delivery replaces the retained children (new handles, old pins
/// released after the parent commits) while the child keeps its state. The
/// detached children are pinned and survive until the next delivery or the
/// unmount; the reattached children show the latest delivery (9B.6a Q2).
#[test]
fn composed_take_children_parent_redelivery_replaces_retained_children() {
    let host = r#"
pub component Host() {
    state flag: I32 = 0
    view {
        Column(gap: 2.0) {
            Button(label: "host", on_click: move |_| flag.set(flag.get() + 1))
            Toggle { Text(text: flag.get() + 100) }
        }
    }
}
"#;
    let nx = format!("{}\n{host}", toggle_with_children_component());
    let c = compile_composed("redeliver_children", &nx);
    let steps: [Step; 6] = [
        ("toggle", false, -1), // open: child T0 (100) attached
        ("host", false, -1),   // parent re-delivers T1 (101); open kept
        ("toggle", false, -1), // close: T1 detached but pinned
        ("host", false, -1),   // parent re-delivers T2 (102) while closed
        ("toggle", false, -1), // open: T2 attached
        ("", true, -1),
    ];
    let src = driver(&c, "", &steps, HOST_ROOT_RENDER, RUN_NX_UI_RUN);
    let stdout = run_ok("redeliver_children", &src);

    assert_eq!(prelude(&stdout), vec!["R:host", "R:Toggle"], "{stdout}");
    let f = frames(&stdout);
    assert_eq!(f.len(), 7, "{stdout}");
    for (k, frame) in f.iter().enumerate() {
        assert!(
            frame.iter().any(|l| l == "DIRTY 0"),
            "dirty at {k}\n{stdout}"
        );
    }
    assert!(tree_at(&f, 1).contains("Text(text: 100"), "{stdout}");
    assert_eq!(markers(&f[1]), vec!["R:host", "R:Toggle"], "{stdout}");
    assert!(tree_at(&f, 2).contains("Text(text: 101"), "{stdout}");
    assert!(!tree_at(&f, 2).contains("Text(text: 100"), "{stdout}");
    assert_eq!(markers(&f[2]), vec!["R:Toggle"], "{stdout}");
    assert!(!tree_at(&f, 3).contains("Text(text: 101"), "{stdout}");
    assert_eq!(markers(&f[3]), vec!["R:host", "R:Toggle"], "{stdout}");
    assert!(
        !tree_at(&f, 4).contains("Text(text: 10"),
        "closed: nothing shown\n{stdout}"
    );
    assert_eq!(markers(&f[4]), vec!["R:Toggle"], "{stdout}");
    assert!(tree_at(&f, 5).contains("Text(text: 102"), "{stdout}");
    assert!(!tree_at(&f, 5).contains("Text(text: 101"), "{stdout}");
}

/// A pinned child detached by the child's own render is not swept (no
/// use-after-free when it is reattached), and an unmount releases the pins so
/// the nodes are collected (no leak under LSan). `children` are attached only
/// while `open`: closing detaches them, reopening reattaches the same nodes.
#[test]
fn composed_take_children_detached_then_reattached_is_not_swept() {
    let host = r#"
pub component Host() {
    view {
        Column(gap: 2.0) {
            Toggle { Text(text: "inner") }
        }
    }
}
"#;
    let nx = format!("{}\n{host}", toggle_with_children_component());
    let c = compile_composed("detach_reattach", &nx);
    let steps: [Step; 4] = [
        ("toggle", false, -1), // open
        ("toggle", false, -1), // close: detached, pinned, not swept
        ("toggle", false, -1), // reopen: reattached
        ("", true, -1),
    ];
    let src = driver(&c, "", &steps, HOST_ROOT_RENDER, RUN_NX_UI_RUN);
    let stdout = run_ok("detach_reattach", &src);

    let f = frames(&stdout);
    assert_eq!(f.len(), 5, "{stdout}");
    assert!(tree_at(&f, 1).contains("inner"), "{stdout}");
    assert!(!tree_at(&f, 2).contains("inner"), "{stdout}");
    assert!(tree_at(&f, 3).contains("inner"), "{stdout}");
    assert_eq!(tree_at(&f, 3), tree_at(&f, 4), "{stdout}");
}

/// Unmounting the composed component releases its env pins, so the retained
/// children are collected (LSan reports no leak). Remounting builds a new
/// instance with its own children.
#[test]
fn composed_take_children_unmount_releases_pinned_nodes() {
    let host = r#"
pub component Host() {
    state show: Bool = true
    view {
        Column(gap: 2.0) {
            Button(label: "hide", on_click: move |_| show.set(!show.get()))
            if show.get() {
                Toggle { Text(text: "inner") }
            }
        }
    }
}
"#;
    let nx = format!("{}\n{host}", toggle_with_children_component());
    let c = compile_composed("unmount_children", &nx);
    let steps: [Step; 4] = [
        ("toggle", false, -1), // open: children in the tree
        ("hide", false, -1),   // unmount Toggle: pins released, nodes freed
        ("hide", false, -1),   // remount: new instance, closed
        ("", true, -1),
    ];
    let src = driver(&c, "", &steps, HOST_ROOT_RENDER, RUN_NX_UI_RUN);
    let stdout = run_ok("unmount_children", &src);

    let f = frames(&stdout);
    assert_eq!(f.len(), 5, "{stdout}");
    assert!(tree_at(&f, 1).contains("inner"), "{stdout}");
    assert!(!tree_at(&f, 2).contains("inner"), "unmounted\n{stdout}");
    assert!(!tree_at(&f, 2).contains("toggle"), "unmounted\n{stdout}");
    assert!(
        !tree_at(&f, 3).contains("inner"),
        "remount starts closed\n{stdout}"
    );
    assert!(tree_at(&f, 3).contains("toggle"), "{stdout}");
}

/// A non-Copy `take` value that holds no node handle (`take String`) is owned
/// by the env and cloned per render. The child-only render and the parent
/// re-delivery both see the retained, non-empty value, and the body drops its
/// clone each time (ASan and LSan clean). The body only borrows the string:
/// moving a `String` into a builtin `str` prop or into `==` leaks at root level
/// too (pre-existing ownership gap, see the report).
#[test]
fn composed_take_string_child_only_and_redelivery_keep_value() {
    let child = r#"
use ui::{State, ClickEvent};

pub component Titled(take title: String) {
    state count: I32 = 0
    let ignored = std::console::write("R:Titled\n")
    view {
        Column(gap: 2.0) {
            Button(label: "titled", on_click: move |_| count.set(count.get() + 1))
            if title.is_empty() {
                Text(text: "empty")
            } else {
                Text(text: "filled")
            }
            Text(text: count.get())
        }
    }
}
"#;
    let host = r#"
pub component Host() {
    state flag: I32 = 0
    view {
        Column(gap: 2.0) {
            Button(label: "host", on_click: move |_| flag.set(flag.get() + 1))
            Titled(title: String::from("hello"))
        }
    }
}
"#;
    let nx = format!("{child}\n{host}");
    let c = compile_composed("titled_string", &nx);
    let steps: [Step; 4] = [
        ("titled", false, -1),
        ("host", false, -1),
        ("titled", false, -1),
        ("", true, -1),
    ];
    let src = driver(&c, "", &steps, HOST_ROOT_RENDER, RUN_NX_UI_RUN);
    let stdout = run_ok("titled_string", &src);

    let f = frames(&stdout);
    assert_eq!(f.len(), 5, "{stdout}");
    assert_eq!(markers(&f[0]), vec!["R:Titled"], "{stdout}");
    assert!(tree_at(&f, 1).contains("filled"), "{stdout}");
    assert!(!tree_at(&f, 1).contains("empty"), "{stdout}");
    assert_eq!(markers(&f[1]), vec!["R:host", "R:Titled"], "{stdout}");
    assert!(tree_at(&f, 2).contains("filled"), "{stdout}");
    assert_eq!(markers(&f[2]), vec!["R:Titled"], "{stdout}");
    assert!(tree_at(&f, 3).contains("filled"), "{stdout}");
    assert!(tree_at(&f, 3).contains("Text(text: 2"), "{stdout}");
}

// ---------------------------------------------------------------------------
// 13D-impl-3 — Compact/Pro twin pin for the committed V-11 Counter pair
// (ADR-0058 amendment §6; STATE_MODEL §12 trace equality; mirrors the
// canonical-HIR byte-identity pin `compact_and_pro_v11_counter_lower_to_identical_canonical_hir`
// at the C driver layer).
// ---------------------------------------------------------------------------

/// The committed V-11 `Counter` fixture pair (Compact + Pro surfaces) must
/// produce the same runtime trace for the same scripted pump
/// (`+`, `reset`, `+`). Handler ids are masked by `frames()`; everything
/// else is byte-compared.
#[test]
fn v11_counter_compact_and_pro_traces_are_equivalent() {
    fn root_for(tag: &str, surface: Surface, call: &str) -> String {
        let source = fixture(&format!("v11_counter_{tag}.nx"));
        let c = emit_with_surface(&format!("v11_{tag}"), &source, surface)
            .unwrap_or_else(|diags| panic!("emit failed for {tag}:\n{}", diags.join("\n")));
        let root = format!(
            r#"
static int32_t g_v11_start = 0;
static uint64_t render_root(nx_ui_component_id ctx, void *env) {{
    (void)env;
    printf("R:counter\n");
    nx_str label = {{ (const uint8_t *)"Counter", 7u }};
    return nx_u_Counter(ctx, label, {call});
}}
"#
        );
        driver(&c, "", &steps(), &root, RUN_NX_UI_RUN)
    }

    fn steps() -> [Step; 3] {
        [("+", false, -1), ("reset", false, -1), ("+", false, -1)]
    }

    // Both surfaces lower `start` to `borrow I32` (UI_LANGUAGE §9.3.8): the
    // scalar travels by address in both; the difference is surface syntax
    // only (Compact elides the `borrow` keyword).
    let compact_src = root_for("compact", Surface::Compact, "&g_v11_start");
    let pro_src = root_for("pro", Surface::Pro, "&g_v11_start");

    let compact_out = run_ok("v11_compact_e2e", &compact_src);
    let pro_out = run_ok("v11_pro_e2e", &pro_src);

    let compact_frames = frames(&compact_out);
    let pro_frames = frames(&pro_out);
    assert_eq!(compact_frames.len(), 4, "{compact_out}");
    assert_eq!(
        compact_frames, pro_frames,
        "Compact and Pro V-11 Counter diverge under the same pump\ncompact:\n{compact_out}\npro:\n{pro_out}"
    );
    assert_eq!(
        markers(&compact_frames[0]),
        vec!["R:counter"],
        "{compact_out}"
    );
    // Conditional reset button appears once and disappears again with state.
    assert!(
        !tree_at(&compact_frames, 0).contains("reset"),
        "{compact_out}"
    );
    assert!(
        tree_at(&compact_frames, 1).contains("reset"),
        "{compact_out}"
    );
    assert!(
        !tree_at(&compact_frames, 2).contains("reset"),
        "{compact_out}"
    );
}
