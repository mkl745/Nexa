/*
 * C ABI test suite for 9B.4 (re-run) — provisional `ui::run` host runner,
 * event dispatch, and lifecycle invocation (STATE_MODEL §5, §7.1, §8, §13.2
 * provisional contract per the 9B.4 re-run authorization; OQ-UI-21 stays
 * OPEN).
 *
 * Compiled and executed by `tests/run_abi_smoke.rs` with
 * `-Wall -Wextra -Werror` and under ASan + LSan (`detect_leaks=1`).
 */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "nxr_ui.h"

static nx_str lit(const char *s) {
    nx_str r;
    r.ptr = (const uint8_t *)s;
    r.len = strlen(s);
    return r;
}

static uint64_t make_text(uint64_t ctx, const char *s) {
    nx_ui_prop p[1];
    p[0].name = "text";
    p[0].kind = NX_UIV_STR;
    p[0].v.s = lit(s);
    return nx_ui_element(ctx, "Text", 1, p);
}

static uint64_t make_col(uint64_t ctx, uint64_t *kids, size_t nkids) {
    nx_vec_raw raw;
    raw.ptr = kids;
    raw.len = nkids;
    raw.cap = nkids;
    nx_ui_prop p[1];
    p[0].name = "children";
    p[0].kind = NX_UIV_NODES;
    p[0].v.nodes = raw;
    return nx_ui_element(ctx, "Column", 1, p);
}

/* `handler` of 0 renders an absent optional handler (NX_UIV_NONE), matching
 * generated `Option<ui::Handler<E>>` emission. */
static uint64_t make_button(uint64_t ctx, const char *label, uint64_t handler) {
    nx_ui_prop p[4];
    p[0].name = "label";
    p[0].kind = NX_UIV_STR;
    p[0].v.s = lit(label);
    p[1].name = "on_click";
    p[1].kind = handler != 0 ? NX_UIV_HANDLER : NX_UIV_NONE;
    p[1].v.handle = handler;
    p[2].name = "enabled";
    p[2].kind = NX_UIV_BOOL;
    p[2].v.b = true;
    p[3].name = "a11y_label";
    p[3].kind = NX_UIV_NONE;
    p[3].v.handle = 0;
    return nx_ui_element(ctx, "Button", 4, p);
}

static uint64_t find_node_kind(uint64_t node, const char *kind) {
    const nx_ui_node_rec *rec = nxui_node(node);
    if (rec == NULL) {
        return 0;
    }
    if (strcmp(rec->kind, kind) == 0) {
        return node;
    }
    for (size_t i = 0; i < rec->nchildren; i++) {
        uint64_t found = find_node_kind(rec->children[i], kind);
        if (found != 0) {
            return found;
        }
    }
    return 0;
}

/* -- hook event log ------------------------------------------------------- */

#define MAX_LOG 32
typedef struct {
    uint64_t ctx;
    int kind;
} hook_log_entry;

static hook_log_entry hook_log[MAX_LOG];
static size_t hook_log_len;

static void hook_log_reset(void) { hook_log_len = 0; }

typedef struct {
    uint64_t ctx;
    int kind;
    int *drops;
    uint64_t write_state; /* nonzero: the hook writes this state slot */
    int32_t write_value;
} run_hook_env;

static void run_hook_adapter(void *opaque) {
    const run_hook_env *e = (const run_hook_env *)opaque;
    assert(hook_log_len < MAX_LOG);
    hook_log[hook_log_len].ctx = e->ctx;
    hook_log[hook_log_len].kind = e->kind;
    hook_log_len++;
    if (e->write_state != 0) {
        nx_ui_state_write(e->write_state, &e->write_value, sizeof e->write_value);
    }
}

static void run_hook_drop(void *opaque) {
    run_hook_env *e = (run_hook_env *)opaque;
    if (e->drops != NULL) {
        (*e->drops)++;
    }
}

static void register_log_hook(uint64_t ctx, int kind, int *drops,
                              uint64_t write_state, int32_t write_value) {
    run_hook_env e;
    e.ctx = ctx;
    e.kind = kind;
    e.drops = drops;
    e.write_state = write_state;
    e.write_value = write_value;
    nx_ui_hook_set_erased(ctx, kind, run_hook_adapter, run_hook_drop, &e,
                          sizeof e);
}

static size_t hook_log_count(int kind) {
    size_t n = 0;
    for (size_t i = 0; i < hook_log_len; i++) {
        if (hook_log[i].kind == kind) {
            n++;
        }
    }
    return n;
}

static long hook_log_first(int kind, uint64_t ctx) {
    for (size_t i = 0; i < hook_log_len; i++) {
        if (hook_log[i].kind == kind && hook_log[i].ctx == ctx) {
            return (long)i;
        }
    }
    return -1;
}

/* -- owned event payload (non-Copy value drop accounting) ----------------- */

typedef struct {
    char *heap;
    int *value_drops;
} owned_event_val;

static void owned_event_drop(void *ptr) {
    owned_event_val *v = (owned_event_val *)ptr;
    if (v->heap != NULL) {
        nx_free(v->heap);
        v->heap = NULL;
    }
    if (v->value_drops != NULL) {
        (*v->value_drops)++;
    }
}

static owned_event_val make_owned_event(int *value_drops) {
    owned_event_val v;
    v.heap = nx_alloc(4);
    memcpy(v.heap, "evt!", 4);
    v.value_drops = value_drops;
    return v;
}

/* Adapter-side consumption: models a closure that drops its by-value event
 * copy (source `Handler<E>` move semantics; see the report — current
 * generated closures do not, which is the frozen 5th Core debt).  The
 * size guard models the adapter's erased-but-typed payload (an adapter for
 * `owned_event_val` events never sees other payload shapes). */
static void consume_owned_event_copy(void *event_ptr) {
    owned_event_val *v = (owned_event_val *)event_ptr;
    if (v->heap != NULL) {
        nx_free(v->heap);
        v->heap = NULL;
    }
    if (v->value_drops != NULL) {
        (*v->value_drops)++;
    }
}

/* -- click handler shared by scenarios ------------------------------------ */

typedef struct {
    uint64_t state;
    int *calls;
} click_env;

static void click_adapter(void *opaque, void *event_ptr, size_t event_size) {
    const click_env *e = (const click_env *)opaque;
    (void)event_ptr;
    (void)event_size;
    (*e->calls)++;
    if (e->state != 0) {
        int32_t v = 0;
        nx_ui_state_read(e->state, &v, sizeof v);
        v += 1;
        nx_ui_state_write(e->state, &v, sizeof v);
    }
}

static uint64_t new_click_handler(uint64_t state, int *calls) {
    click_env env;
    env.state = state;
    env.calls = calls;
    return nx_ui_handler_new_erased(click_adapter, NULL, &env, sizeof env);
}

/* ========================================================================
 * Scenario 1 — initial render + mount hooks (§8.1 post-order) + shutdown
 * unmount hooks (§8.1 parent-before-children) + teardown.
 * ======================================================================== */

static uint64_t s1_child_ctx;

static uint64_t render_s1_child(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    register_log_hook(ctx, NX_UI_HOOK_MOUNT, NULL, 0, 0);
    register_log_hook(ctx, NX_UI_HOOK_UNMOUNT, NULL, 0, 0);
    uint64_t text = make_text(nx_ui_context_child(ctx, 0, 0), "kid");
    nx_ui_render_commit(ctx);
    return text;
}

static uint64_t render_s1_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    register_log_hook(ctx, NX_UI_HOOK_MOUNT, NULL, 0, 0);
    register_log_hook(ctx, NX_UI_HOOK_UNMOUNT, NULL, 0, 0);
    uint64_t kid = render_s1_child(s1_child_ctx, NULL);
    uint64_t kids[1] = {kid};
    uint64_t col = make_col(nx_ui_context_child(ctx, 0, 0), kids, 1);
    nx_ui_render_commit(ctx);
    return col;
}

static void test_run_initial_render_mount_and_shutdown(void) {
    hook_log_reset();
    uint64_t root = nx_ui_context_root();
    s1_child_ctx = nx_ui_context_child(root, 1, 0);
    nx_ui_component_register(s1_child_ctx, render_s1_child, NULL, NULL, 0);

    int rc = nx_ui_run(root, render_s1_root, NULL, NULL, 0, NULL, NULL);
    assert(rc == 0);

    /* Mount after initial commit, children first (§8.1 post-order); unmount
     * at shutdown parent before children. */
    assert(hook_log_len == 4);
    assert(hook_log[0].kind == NX_UI_HOOK_MOUNT &&
           hook_log[0].ctx == s1_child_ctx);
    assert(hook_log[1].kind == NX_UI_HOOK_MOUNT && hook_log[1].ctx == root);
    assert(hook_log[2].kind == NX_UI_HOOK_UNMOUNT && hook_log[2].ctx == root);
    assert(hook_log[3].kind == NX_UI_HOOK_UNMOUNT &&
           hook_log[3].ctx == s1_child_ctx);

    /* Shutdown tore the tree down and cleared hooks. */
    assert(nx_ui_tree_root() == 0);
    hook_log_reset();
    nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);
    assert(hook_log_len == 0);
}

/* ========================================================================
 * Scenario 2 — handler call from a dispatched event updates state -> dirty
 * -> schedule execution -> re-render -> update hook (§5.3, §7.1).
 * ======================================================================== */

static uint64_t s2_state;
static int s2_handler_calls;
static size_t s2_counts[4];
static size_t s2_count_len;
static long s2_mount_len_at_first_pump = -1;

static uint64_t render_s2_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    s2_state = nx_ui_state_slot(ctx, 0, sizeof(int32_t));
    int32_t count = 0;
    if (nx_ui_state_is_fresh(s2_state)) {
        nx_ui_state_initialize(s2_state, &count, sizeof count);
    } else {
        nx_ui_state_read(s2_state, &count, sizeof count);
    }
    register_log_hook(ctx, NX_UI_HOOK_MOUNT, NULL, 0, 0);
    register_log_hook(ctx, NX_UI_HOOK_UPDATE, NULL, 0, 0);
    register_log_hook(ctx, NX_UI_HOOK_UNMOUNT, NULL, 0, 0);
    uint64_t handler = new_click_handler(s2_state, &s2_handler_calls);
    uint64_t btn =
        make_button(nx_ui_context_child(ctx, 0, 0), "click", handler);
    nx_ui_handler_drop(handler); /* the node retains its own reference */
    uint64_t kids[2] = {btn, 0};
    size_t nkids = 1;
    if (count > 0) {
        kids[1] = make_text(nx_ui_context_child(ctx, 1, 0), "clicked");
        nkids = 2;
    }
    uint64_t col = make_col(nx_ui_context_child(ctx, 2, 0), kids, nkids);
    nx_ui_render_commit(ctx);
    return col;
}

typedef struct {
    int step;
} s2_pump_host;

static int s2_pump(void *host, nx_ui_event *out) {
    s2_pump_host *h = (s2_pump_host *)host;
    if (s2_count_len < 4) {
        s2_counts[s2_count_len++] = nx_ui_node_count(nx_ui_tree_root());
    }
    if (h->step == 0) {
        s2_mount_len_at_first_pump = (long)hook_log_len;
        h->step++;
        uint64_t btn = find_node_kind(nx_ui_tree_root(), "Button");
        assert(btn != 0);
        uint64_t zero = 0;
        *out = nx_ui_event_make(btn, "on_click", &zero, sizeof zero, NULL);
        return 1;
    }
    return 0;
}

static void test_run_dispatch_state_write_rerender_update(void) {
    hook_log_reset();
    s2_handler_calls = 0;
    s2_state = 0;
    s2_count_len = 0;
    s2_mount_len_at_first_pump = -1;
    uint64_t root = nx_ui_context_root();
    s2_pump_host host = {0};

    int rc = nx_ui_run(root, render_s2_root, NULL, NULL, 0, s2_pump, &host);
    assert(rc == 0);
    assert(s2_handler_calls == 1);
    /* Mount fired before the first event; update fired after the re-render. */
    assert(s2_mount_len_at_first_pump == 1);
    assert(hook_log_count(NX_UI_HOOK_MOUNT) == 1);
    assert(hook_log_count(NX_UI_HOOK_UPDATE) == 1);
    assert(hook_log_count(NX_UI_HOOK_UNMOUNT) == 1);
    /* The handler's state write re-rendered the tree: Column + Button grew
     * the conditional Text (2 -> 3 nodes). */
    assert(s2_count_len == 2);
    assert(s2_counts[0] == 2 && s2_counts[1] == 3);
    /* The update hook ran after the re-render, before the next pump call. */
    assert(hook_log_first(NX_UI_HOOK_UPDATE, root) >
           hook_log_first(NX_UI_HOOK_MOUNT, root));
}

/* ========================================================================
 * Scenario 3 — multi-event sequence: two handlers, independent state.
 * ======================================================================== */

static uint64_t s3_state_a;
static uint64_t s3_state_b;
static int s3_calls_a;
static int s3_calls_b;

static uint64_t render_s3_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    register_log_hook(ctx, NX_UI_HOOK_MOUNT, NULL, 0, 0);
    register_log_hook(ctx, NX_UI_HOOK_UPDATE, NULL, 0, 0);
    register_log_hook(ctx, NX_UI_HOOK_UNMOUNT, NULL, 0, 0);
    s3_state_a = nx_ui_state_slot(ctx, 0, sizeof(int32_t));
    s3_state_b = nx_ui_state_slot(ctx, 1, sizeof(int32_t));
    int32_t a = 0, b = 0;
    if (nx_ui_state_is_fresh(s3_state_a)) {
        nx_ui_state_initialize(s3_state_a, &a, sizeof a);
    } else {
        nx_ui_state_read(s3_state_a, &a, sizeof a);
    }
    if (nx_ui_state_is_fresh(s3_state_b)) {
        nx_ui_state_initialize(s3_state_b, &b, sizeof b);
    } else {
        nx_ui_state_read(s3_state_b, &b, sizeof b);
    }
    uint64_t ha = new_click_handler(s3_state_a, &s3_calls_a);
    uint64_t hb = new_click_handler(s3_state_b, &s3_calls_b);
    uint64_t btn_a = make_button(nx_ui_context_child(ctx, 0, 0), "a", ha);
    nx_ui_handler_drop(ha);
    uint64_t btn_b = make_button(nx_ui_context_child(ctx, 1, 0), "b", hb);
    nx_ui_handler_drop(hb);
    uint64_t kids[4] = {btn_a, btn_b, 0, 0};
    size_t nkids = 2;
    if (a > 0) {
        kids[nkids++] = make_text(nx_ui_context_child(ctx, 2, 0), "a-hit");
    }
    if (b > 0) {
        kids[nkids++] = make_text(nx_ui_context_child(ctx, 3, 0), "b-hit");
    }
    uint64_t col = make_col(nx_ui_context_child(ctx, 4, 0), kids, nkids);
    nx_ui_render_commit(ctx);
    return col;
}

typedef struct {
    int step;
    size_t final_count;
} s3_pump_host;

static int s3_pump(void *host, nx_ui_event *out) {
    s3_pump_host *h = (s3_pump_host *)host;
    uint64_t zero = 0;
    if (h->step == 0) {
        h->step++;
        /* Target button "a" (first Button in source order). */
        const nx_ui_node_rec *rec = nxui_node(nx_ui_tree_root());
        *out = nx_ui_event_make(rec->children[0], "on_click", &zero,
                                sizeof zero, NULL);
        return 1;
    }
    if (h->step == 1) {
        h->step++;
        const nx_ui_node_rec *rec = nxui_node(nx_ui_tree_root());
        *out = nx_ui_event_make(rec->children[1], "on_click", &zero,
                                sizeof zero, NULL);
        return 1;
    }
    h->final_count = nx_ui_node_count(nx_ui_tree_root());
    return 0;
}

static void test_run_multi_event_two_handlers(void) {
    hook_log_reset();
    s3_calls_a = 0;
    s3_calls_b = 0;
    uint64_t root = nx_ui_context_root();
    s3_pump_host host = {0};

    int rc = nx_ui_run(root, render_s3_root, NULL, NULL, 0, s3_pump, &host);
    assert(rc == 0);
    assert(s3_calls_a == 1 && s3_calls_b == 1);
    /* One update render per event; both independent Texts appeared
     * (Column + 2 Buttons + 2 Texts). */
    assert(hook_log_count(NX_UI_HOOK_UPDATE) == 2);
    assert(host.final_count == 5);
}

/* ========================================================================
 * Scenario 4 — unmount clears hooks, drops handler handles and state slots.
 * ======================================================================== */

typedef struct {
    char *heap;
    int *drops;
} owned_slot_val;

static void owned_slot_drop(void *ptr) {
    owned_slot_val *v = (owned_slot_val *)ptr;
    assert(v->heap != NULL);
    nx_free(v->heap);
    v->heap = NULL;
    if (v->drops != NULL) {
        (*v->drops)++;
    }
}

typedef struct {
    char *heap;
    int *drops;
} owned_handler_env;

static void owned_handler_drop(void *opaque) {
    owned_handler_env *e = (owned_handler_env *)opaque;
    assert(e->heap != NULL);
    nx_free(e->heap);
    e->heap = NULL;
    if (e->drops != NULL) {
        (*e->drops)++;
    }
}

static void owned_handler_call(void *opaque, void *event_ptr,
                               size_t event_size) {
    (void)opaque;
    (void)event_ptr;
    (void)event_size;
}

static int s4_state_drops;
static int s4_handler_drops;
static int s4_hook_drops;
static uint64_t s4_handler_handle;

static uint64_t render_s4_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    uint64_t st = nx_ui_state_slot_with_drop(ctx, 0, sizeof(owned_slot_val),
                                             owned_slot_drop);
    if (nx_ui_state_is_fresh(st)) {
        owned_slot_val init;
        init.heap = nx_alloc(8);
        memcpy(init.heap, "st4init", 8);
        init.drops = &s4_state_drops;
        nx_ui_state_initialize(st, &init, sizeof init);
    }
    register_log_hook(ctx, NX_UI_HOOK_MOUNT, &s4_hook_drops, 0, 0);
    register_log_hook(ctx, NX_UI_HOOK_UNMOUNT, &s4_hook_drops, 0, 0);

    owned_handler_env henv;
    henv.heap = nx_alloc(8);
    memcpy(henv.heap, "henv0004", 8);
    henv.drops = &s4_handler_drops;
    uint64_t handler = nx_ui_handler_new_erased(owned_handler_call,
                                                owned_handler_drop, &henv,
                                                sizeof henv);
    s4_handler_handle = handler;
    uint64_t btn = make_button(nx_ui_context_child(ctx, 0, 0), "x", handler);
    /* Probe the live handler refcount from the embedded single TU. */
    nx_ui_href href = nx_ui_href_unpack(handler);
    assert(nxui_hslots.items[href.idx - 1].refs == 2); /* node + local */
    nx_ui_handler_drop(handler);
    uint64_t kids[1] = {btn};
    uint64_t col = make_col(nx_ui_context_child(ctx, 1, 0), kids, 1);
    nx_ui_render_commit(ctx);
    return col;
}

static void test_run_unmount_clears_hooks_handles_state(void) {
    hook_log_reset();
    s4_state_drops = 0;
    s4_handler_drops = 0;
    s4_hook_drops = 0;
    s4_handler_handle = 0;
    uint64_t root = nx_ui_context_root();

    int rc = nx_ui_run(root, render_s4_root, NULL, NULL, 0, NULL, NULL);
    assert(rc == 0);
    /* Unmount ran before teardown; then hooks cleared (drop glue once per
     * registration: mount + unmount), state dropped exactly once, and the
     * node-freed handler env dropped exactly once. */
    assert(hook_log_count(NX_UI_HOOK_UNMOUNT) == 1);
    assert(hook_log_first(NX_UI_HOOK_UNMOUNT, root) == 1); /* after mount */
    assert(s4_hook_drops == 2);
    assert(s4_state_drops == 1);
    assert(s4_handler_drops == 1);
    /* The node's handler reference is released at teardown: the handle is
     * stale (§14.1 generation check) and the slot is dead. */
    assert(s4_handler_handle != 0);
    assert(nxui_hslot_try(s4_handler_handle) == NULL);
}

/* ========================================================================
 * Scenario 5 — empty dirty set no-op, no events, failed initial render,
 * and pump error status.
 * ======================================================================== */

static int s5_handler_calls;

static void s5_noop_adapter(void *opaque, void *event_ptr, size_t event_size) {
    (void)opaque;
    (void)event_ptr;
    (void)event_size;
    s5_handler_calls++;
}

static uint64_t render_s5_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    uint64_t handler = nx_ui_handler_new_erased(s5_noop_adapter, NULL, NULL, 0);
    uint64_t btn = make_button(nx_ui_context_child(ctx, 0, 0), "noop",
                               handler);
    nx_ui_handler_drop(handler);
    uint64_t kids[1] = {btn};
    uint64_t col = make_col(nx_ui_context_child(ctx, 1, 0), kids, 1);
    nx_ui_render_commit(ctx);
    return col;
}

typedef struct {
    int step;
    size_t dirty_after_tick;
    uint64_t root_before;
    uint64_t root_after_tick;
} s5_pump_host;

static int s5_pump(void *host, nx_ui_event *out) {
    s5_pump_host *h = (s5_pump_host *)host;
    if (h->step == 0) {
        h->step++;
        /* A handler that writes nothing: the following frame tick must be a
         * no-op (empty dirty set), leaving the tree unchanged. */
        h->root_before = nx_ui_tree_root();
        assert(h->root_before != 0);
        const nx_ui_node_rec *rec = nxui_node(h->root_before);
        uint64_t zero = 0;
        *out = nx_ui_event_make(rec->children[0], "on_click", &zero,
                                sizeof zero, NULL);
        return 1;
    }
    h->dirty_after_tick = nx_ui_dirty_count();
    h->root_after_tick = nx_ui_tree_root();
    return 0;
}

static uint64_t render_s5_fail(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    nx_ui_render_abort(ctx);
    return 0;
}

static int s5_pump_error(void *host, nx_ui_event *out) {
    (void)host;
    (void)out;
    return -1;
}

static void test_run_empty_dirty_noop_and_error_paths(void) {
    uint64_t root = nx_ui_context_root();
    s5_handler_calls = 0;

    /* (a) No events at all: initial render + mounts + shutdown, clean. */
    int rc = nx_ui_run(root, render_s5_root, NULL, NULL, 0, NULL, NULL);
    assert(rc == 0);
    assert(nx_ui_tree_root() == 0);

    /* (b) One event whose handler writes nothing: the frame tick after the
     * dispatch is an empty-schedule no-op and the tree is unchanged. */
    s5_pump_host host = {0, 0, 0, 0};
    rc = nx_ui_run(root, render_s5_root, NULL, NULL, 0, s5_pump, &host);
    assert(rc == 0);
    assert(s5_handler_calls == 1);
    assert(host.dirty_after_tick == 0);
    assert(host.root_before != 0 && host.root_before == host.root_after_tick);

    /* (c) Failed initial render: nonzero error, no committed tree. */
    rc = nx_ui_run(root, render_s5_fail, NULL, NULL, 0, NULL, NULL);
    assert(rc == 1);
    assert(nx_ui_tree_root() == 0);

    /* (d) Host pump error: nonzero status. */
    rc = nx_ui_run(root, render_s5_root, NULL, NULL, 0, s5_pump_error, NULL);
    assert(rc == 2);
    assert(nx_ui_tree_root() == 0);
}

/* ========================================================================
 * Scenario 6 — direct `nx_ui_event_dispatch`: routing, discard paths, and
 * non-Copy payload destruction (§7.1).
 * ======================================================================== */

static int s6_calls;
static int s6_value_drops;

static void s6_consuming_adapter(void *opaque, void *event_ptr,
                                 size_t event_size) {
    (void)opaque;
    s6_calls++;
    if (event_size == sizeof(owned_event_val)) {
        consume_owned_event_copy(event_ptr);
    }
}

static void test_event_dispatch_routing_and_discards(void) {
    s6_calls = 0;
    s6_value_drops = 0;
    uint64_t root = nx_ui_context_root();

    uint64_t handler =
        nx_ui_handler_new_erased(s6_consuming_adapter, NULL, NULL, 0);
    uint64_t btn = make_button(nx_ui_context_child(root, 0, 0), "d", handler);
    nx_ui_handler_drop(handler);
    /* Absent optional handler (NX_UIV_NONE) as the second child. */
    uint64_t no_handler =
        make_button(nx_ui_context_child(root, 1, 0), "nh", 0);
    uint64_t kids[2] = {btn, no_handler};
    uint64_t col = make_col(nx_ui_context_child(root, 2, 0), kids, 2);
    nx_ui_tree_set_root(root, col);

    /* (a) Routed: the handler runs; the payload value is consumed by the
     * invocation (dropped exactly once by the adapter's copy) and only the
     * dispatcher's container is freed. */
    owned_event_val ev = make_owned_event(&s6_value_drops);
    assert(nx_ui_event_dispatch(nx_ui_event_make(
        btn, "on_click", &ev, sizeof ev, owned_event_drop)));
    assert(s6_calls == 1);
    assert(s6_value_drops == 1);

    /* (b) Unknown event kind: discarded without a call; the payload value is
     * destroyed exactly once by its drop glue. */
    ev = make_owned_event(&s6_value_drops);
    assert(!nx_ui_event_dispatch(nx_ui_event_make(
        btn, "on_focus", &ev, sizeof ev, owned_event_drop)));
    assert(s6_calls == 1);
    assert(s6_value_drops == 2);

    /* (c) Detached target (never attached to the committed tree): discarded. */
    uint64_t stray = make_button(nx_ui_context_child(root, 3, 0), "stray", 0);
    ev = make_owned_event(&s6_value_drops);
    assert(!nx_ui_event_dispatch(nx_ui_event_make(
        stray, "on_click", &ev, sizeof ev, owned_event_drop)));
    assert(s6_value_drops == 3);

    /* (d) Absent optional handler (NX_UIV_NONE): discarded. */
    ev = make_owned_event(&s6_value_drops);
    assert(!nx_ui_event_dispatch(nx_ui_event_make(
        no_handler, "on_click", &ev, sizeof ev, owned_event_drop)));
    assert(s6_calls == 1);
    assert(s6_value_drops == 4);

    /* (e) Copy payload routed through `nx_ui_handler_call` (no drop glue). */
    uint64_t zero = 0;
    assert(nx_ui_event_dispatch(
        nx_ui_event_make(btn, "on_click", &zero, sizeof zero, NULL)));
    assert(s6_calls == 2);
    assert(s6_value_drops == 4);

    /* (f) Unmounted target after shutdown: discarded. */
    nx_ui_tree_shutdown();
    assert(nx_ui_tree_root() == 0);
    ev = make_owned_event(&s6_value_drops);
    assert(!nx_ui_event_dispatch(nx_ui_event_make(
        btn, "on_click", &ev, sizeof ev, owned_event_drop)));
    assert(s6_value_drops == 5);
}

/* ========================================================================
 * Scenario 7 — a mount-hook write schedules the post-mount update render
 * (§8.1) delivered at shutdown drain (§5.1).
 * ======================================================================== */

static uint64_t s7_state;

static uint64_t render_s7_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    s7_state = nx_ui_state_slot(ctx, 0, sizeof(int32_t));
    int32_t v = 0;
    if (nx_ui_state_is_fresh(s7_state)) {
        nx_ui_state_initialize(s7_state, &v, sizeof v);
    } else {
        nx_ui_state_read(s7_state, &v, sizeof v);
    }
    /* Mount writes state unconditionally (runs once); the post-mount update
     * render's hook must not write (convergence guard). */
    register_log_hook(ctx, NX_UI_HOOK_MOUNT, NULL, s7_state, 7);
    register_log_hook(ctx, NX_UI_HOOK_UPDATE, NULL, 0, 0);
    register_log_hook(ctx, NX_UI_HOOK_UNMOUNT, NULL, 0, 0);
    uint64_t kids[1] = {make_text(nx_ui_context_child(ctx, 0, 0), "s7")};
    uint64_t col = make_col(nx_ui_context_child(ctx, 1, 0), kids, 1);
    nx_ui_render_commit(ctx);
    return col;
}

static void test_run_mount_write_schedules_update_render(void) {
    hook_log_reset();
    uint64_t root = nx_ui_context_root();

    /* No events: the mount write's post-mount update render is drained at
     * shutdown before unmount (§5.1 next-tick delivery, §8.1). */
    int rc = nx_ui_run(root, render_s7_root, NULL, NULL, 0, NULL, NULL);
    assert(rc == 0);
    assert(hook_log_len == 3);
    assert(hook_log[0].kind == NX_UI_HOOK_MOUNT);
    assert(hook_log[1].kind == NX_UI_HOOK_UPDATE);
    assert(hook_log[2].kind == NX_UI_HOOK_UNMOUNT);
}

/* ========================================================================
 * Runaway-update probe (§5.3): an update hook that writes on every render
 * must trip the provisional 50 input-free frame guard instead of looping
 * forever.
 * ======================================================================== */

typedef struct {
    uint64_t write_state;
    int32_t write_value;
} runaway_hook_env;

static void runaway_hook_adapter(void *opaque) {
    const runaway_hook_env *e = (const runaway_hook_env *)opaque;
    nx_ui_state_write(e->write_state, &e->write_value, sizeof e->write_value);
}

static void runaway_hook_drop(void *opaque) { (void)opaque; }

static void register_runaway_hook(uint64_t ctx, int kind, uint64_t state) {
    runaway_hook_env e;
    e.write_state = state;
    e.write_value = 1;
    nx_ui_hook_set_erased(ctx, kind, runaway_hook_adapter, runaway_hook_drop,
                          &e, sizeof e);
}

static uint64_t render_runaway_root(nx_ui_component_id ctx, void *opaque) {
    (void)opaque;
    nx_ui_render_begin(ctx);
    uint64_t st = nx_ui_state_slot(ctx, 0, sizeof(int32_t));
    int32_t v = 0;
    if (nx_ui_state_is_fresh(st)) {
        nx_ui_state_initialize(st, &v, sizeof v);
    } else {
        nx_ui_state_read(st, &v, sizeof v);
    }
    /* Mount kicks the loop; update writes unconditionally -> runaway. */
    register_runaway_hook(ctx, NX_UI_HOOK_MOUNT, st);
    register_runaway_hook(ctx, NX_UI_HOOK_UPDATE, st);
    uint64_t kids[1] = {make_text(nx_ui_context_child(ctx, 0, 0), "r")};
    uint64_t col = make_col(nx_ui_context_child(ctx, 1, 0), kids, 1);
    nx_ui_render_commit(ctx);
    return col;
}

static int run_runaway_probe(void) {
    uint64_t root = nx_ui_context_root();
    (void)nx_ui_run(root, render_runaway_root, NULL, NULL, 0, NULL, NULL);
    return 0;
}

/* -- main ----------------------------------------------------------------- */

int main(int argc, char **argv) {
    if (argc == 2 && strcmp(argv[1], "--runaway-update-loop") == 0) {
        return run_runaway_probe();
    }

    test_run_initial_render_mount_and_shutdown();
    test_run_dispatch_state_write_rerender_update();
    test_run_multi_event_two_handlers();
    test_run_unmount_clears_hooks_handles_state();
    test_run_empty_dirty_noop_and_error_paths();
    test_event_dispatch_routing_and_discards();
    test_run_mount_write_schedules_update_render();

    printf("UI_RUN_OK\n");
    return 0;
}
