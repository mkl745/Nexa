/*
 * C ABI test suite for 9B.3c-2 re-render schedule execution
 * (STATE_MODEL §5, §8, §11; UI_LANGUAGE §8.1).
 *
 * Compiled and executed by `tests/schedule_abi_smoke.rs` with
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

static void drain_dirty(void) {
    while (nx_ui_dirty_count() > 0) {
        (void)nx_ui_dirty_take(nx_ui_dirty_at(0));
    }
}

/* -- hook event log ------------------------------------------------------- */

#define MAX_LOG 32
typedef struct {
    uint64_t ctx;
    int kind;
} hook_log_entry;

static hook_log_entry hook_log[MAX_LOG];
static size_t hook_log_len;

static void hook_log_reset(void) {
    hook_log_len = 0;
}

typedef struct {
    uint64_t ctx;
    int kind;
    int *drops;
    char *heap_tag; /* exercises LSan if hook env fails to drop */
} log_hook_env;

static void log_hook_adapter(void *opaque) {
    const log_hook_env *e = (const log_hook_env *)opaque;
    assert(hook_log_len < MAX_LOG);
    hook_log[hook_log_len].ctx = e->ctx;
    hook_log[hook_log_len].kind = e->kind;
    hook_log_len++;
}

static void log_hook_drop(void *opaque) {
    log_hook_env *e = (log_hook_env *)opaque;
    if (e->heap_tag != NULL) {
        nx_free(e->heap_tag);
        e->heap_tag = NULL;
    }
    if (e->drops != NULL) {
        (*e->drops)++;
    }
}

static void register_log_hook(uint64_t ctx, int kind, int *drops) {
    log_hook_env e;
    e.ctx = ctx;
    e.kind = kind;
    e.drops = drops;
    e.heap_tag = nx_alloc(8);
    memcpy(e.heap_tag, "hookenv", 8);
    nx_ui_hook_set_erased(ctx, kind, log_hook_adapter, log_hook_drop,
                          &e, sizeof e);
}

/* -- owned heap payload for state slots and handlers ---------------------- */

typedef struct {
    int id;
    int *order;
    size_t *order_len;
    char *heap;
} owned_slot_val;

static void owned_slot_drop(void *ptr) {
    owned_slot_val *v = (owned_slot_val *)ptr;
    assert(v->heap != NULL);
    nx_free(v->heap);
    v->heap = NULL;
    if (v->order != NULL && v->order_len != NULL) {
        v->order[(*v->order_len)++] = v->id;
    }
}

static owned_slot_val make_owned_slot_val(int id, int *order, size_t *order_len) {
    owned_slot_val v;
    v.id = id;
    v.order = order;
    v.order_len = order_len;
    v.heap = nx_alloc(12);
    memcpy(v.heap, "slotpayload", 12);
    return v;
}

typedef struct {
    int *drops;
    char *heap;
} owned_handler_env;

static void owned_handler_call(void *env, void *event_ptr, size_t event_size) {
    (void)env;
    (void)event_ptr;
    (void)event_size;
}

static void owned_handler_drop(void *env) {
    owned_handler_env *e = (owned_handler_env *)env;
    assert(e->heap != NULL);
    nx_free(e->heap);
    e->heap = NULL;
    if (e->drops != NULL) {
        (*e->drops)++;
    }
}

static uint64_t make_button_with_handler(uint64_t ctx, int *handler_drops,
                                         uint64_t *out_handle) {
    owned_handler_env env;
    env.drops = handler_drops;
    env.heap = nx_alloc(8);
    memcpy(env.heap, "handler", 8);
    uint64_t h = nx_ui_handler_new_erased(owned_handler_call,
                                          owned_handler_drop,
                                          &env, sizeof env);
    nx_ui_prop props[2];
    props[0].name = "label";
    props[0].kind = NX_UIV_STR;
    props[0].v.s = lit("btn");
    props[1].name = "on_click";
    props[1].kind = NX_UIV_HANDLER;
    props[1].v.handle = h;
    uint64_t btn = nx_ui_element(ctx, "Button", 2, props);
    /* Mirror generated C: caller drops its local borrowed handler ref; the
     * Button node retains ownership until detached and freed. */
    nx_ui_handler_drop(h);
    if (out_handle != NULL) {
        *out_handle = h;
    }
    return btn;
}

/* -- Scenario 1: empty schedule is a no-op -------------------------------- */

static void test_empty_schedule_noop(void) {
    drain_dirty();
    hook_log_reset();
    assert(nx_ui_schedule_execute() == 0);
    assert(nx_ui_dirty_count() == 0);
    assert(hook_log_len == 0);
}

/* -- Scenario 2: single dirty owner re-renders + clears dirty ------------- */

typedef struct {
    uint64_t state;
    int *renders;
    char *env_heap;
    int *env_drops;
} single_env;

static uint64_t render_single(nx_ui_component_id ctx, void *opaque) {
    single_env *e = (single_env *)opaque;
    (*e->renders)++;
    nx_ui_render_begin(ctx);
    int32_t v = 0;
    nx_ui_state_read(e->state, &v, sizeof v);
    uint64_t el_ctx = nx_ui_context_child(ctx, 0, nx_ui_key_none());
    uint64_t node = make_text(el_ctx, v == 0 ? "zero" : "nonzero");
    nx_ui_render_commit(ctx);
    return node;
}

static void single_env_drop(void *opaque) {
    single_env *e = (single_env *)opaque;
    nx_free(e->env_heap);
    (*e->env_drops)++;
}

static void test_single_dirty_owner(void) {
    drain_dirty();
    hook_log_reset();

    uint64_t root = nx_ui_context_root();
    uint64_t s = nx_ui_state_slot(root, 0, sizeof(int32_t));
    int32_t init = 0;
    int renders = 0;
    int hook_drops = 0;
    int env_drops = 0;

    nx_ui_render_begin(root);
    assert(nx_ui_state_is_fresh(s));
    nx_ui_state_initialize(s, &init, sizeof init);
    uint64_t old_node = make_text(nx_ui_context_child(root, 0, 0), "zero");
    nx_ui_render_commit(root);

    register_log_hook(root, NX_UI_HOOK_UPDATE, &hook_drops);
    single_env env = { s, &renders, nx_alloc(4), &env_drops };
    memcpy(env.env_heap, "env", 4);
    nx_ui_component_register(root, render_single, single_env_drop,
                             &env, sizeof env);
    nx_ui_tree_set_root(root, old_node);

    assert(nx_ui_tree_root() == old_node);
    assert(nx_ui_node_for_component(root) == old_node);
    assert(nx_ui_node_is_alive(old_node));

    int32_t next = 1;
    nx_ui_state_write(s, &next, sizeof next);
    assert(nx_ui_dirty_count() == 1);

    size_t ran = nx_ui_schedule_execute();
    assert(ran == 1);
    assert(renders == 1);
    assert(nx_ui_dirty_count() == 0);
    assert(!nx_ui_dirty_is_dirty(root));
    assert(nx_ui_tree_root() != old_node);
    assert(!nx_ui_node_is_alive(old_node));
    assert(nx_ui_node_kind(old_node) == NULL);
    assert(nx_ui_node_is_alive(nx_ui_tree_root()));
    assert(nx_ui_node_count(nx_ui_tree_root()) == 1);
    assert(hook_log_len == 1);
    assert(hook_log[0].ctx == root && hook_log[0].kind == NX_UI_HOOK_UPDATE);

    /* Explicit cleanup so LSan sees zero leaked heap tags in this test. */
    nx_ui_component_unregister(root);
    assert(env_drops == 1);
    nx_ui_hook_clear(root, NX_UI_HOOK_UPDATE);
    assert(hook_drops == 1);
}

/* -- Scenario 3: parent reconciliation + Test G (both dirty) -------------- */

typedef struct {
    uint64_t parent_ctx;
    uint64_t child_ctx;
    uint64_t parent_state;
    uint64_t child_state;
    int *parent_renders;
    int *child_renders;
    int32_t *seen_child_state;
} pc_env;

static uint64_t render_child_sub(uint64_t child_ctx, uint64_t child_state,
                                 int *child_renders, int32_t *seen) {
    (*child_renders)++;
    nx_ui_render_begin(child_ctx);
    int32_t cv = 0;
    nx_ui_state_read(child_state, &cv, sizeof cv);
    *seen = cv;
    uint64_t leaf = make_text(nx_ui_context_child(child_ctx, 0, 0),
                              cv == 10 ? "c10" : "c20");
    nx_ui_render_commit(child_ctx);
    return leaf;
}

static uint64_t render_parent_pc(nx_ui_component_id ctx, void *opaque) {
    pc_env *e = (pc_env *)opaque;
    (*e->parent_renders)++;
    nx_ui_render_begin(ctx);
    int32_t pv = 0;
    nx_ui_state_read(e->parent_state, &pv, sizeof pv);
    uint64_t kid = render_child_sub(e->child_ctx, e->child_state,
                                    e->child_renders, e->seen_child_state);
    uint64_t kids[1] = { kid };
    uint64_t col = make_col(nx_ui_context_child(ctx, 0, 0), kids, 1);
    nx_ui_render_commit(ctx);
    return col;
}

static uint64_t render_child_standalone(nx_ui_component_id ctx, void *opaque) {
    pc_env *e = (pc_env *)opaque;
    return render_child_sub(ctx, e->child_state, e->child_renders,
                            e->seen_child_state);
}

static void test_parent_reconciliation_and_both_dirty(void) {
    drain_dirty();
    hook_log_reset();

    uint64_t parent = nx_ui_context_root();
    uint64_t child = nx_ui_context_child(parent, 1, nx_ui_key_none());
    uint64_t ps = nx_ui_state_slot(parent, 0, sizeof(int32_t));
    uint64_t cs = nx_ui_state_slot(child, 0, sizeof(int32_t));
    int32_t pv = 1, cv = 10;
    int pr = 0, cr = 0;
    int32_t seen = -1;
    int hdrops = 0;

    pc_env env = { parent, child, ps, cs, &pr, &cr, &seen };

    /* Initial mount. */
    nx_ui_render_begin(parent);
    assert(nx_ui_state_is_fresh(ps));
    nx_ui_state_initialize(ps, &pv, sizeof pv);
    nx_ui_render_begin(child);
    assert(nx_ui_state_is_fresh(cs));
    nx_ui_state_initialize(cs, &cv, sizeof cv);
    uint64_t init_child_node = make_text(nx_ui_context_child(child, 0, 0), "c10");
    nx_ui_render_commit(child);
    uint64_t init_kids[1] = { init_child_node };
    uint64_t init_root = make_col(nx_ui_context_child(parent, 0, 0), init_kids, 1);
    nx_ui_render_commit(parent);

    register_log_hook(parent, NX_UI_HOOK_UPDATE, &hdrops);
    register_log_hook(child, NX_UI_HOOK_UPDATE, &hdrops);
    nx_ui_component_register(parent, render_parent_pc, NULL, &env, sizeof env);
    nx_ui_component_register(child, render_child_standalone, NULL, &env, sizeof env);
    nx_ui_tree_set_root(parent, init_root);

    /* Case C: only parent dirty -> child rebuilt inside parent, child state
     * preserved, update hooks fire child-before-parent (§8.1). */
    pv = 2;
    nx_ui_state_write(ps, &pv, sizeof pv);
    uint64_t sched[4];
    assert(nx_ui_schedule_compute(sched, 4) == 1);
    assert(sched[0] == parent);

    assert(nx_ui_schedule_execute() == 1);
    assert(pr == 1 && cr == 1);
    assert(seen == 10); /* child state preserved across parent re-render */
    assert(nx_ui_dirty_count() == 0);
    assert(!nx_ui_node_is_alive(init_root));
    assert(!nx_ui_node_is_alive(init_child_node));
    assert(nx_ui_node_count(nx_ui_tree_root()) == 2);
    assert(hook_log_len == 2);
    assert(hook_log[0].ctx == child && hook_log[0].kind == NX_UI_HOOK_UPDATE);
    assert(hook_log[1].ctx == parent && hook_log[1].kind == NX_UI_HOOK_UPDATE);

    /* Case G: both child and parent dirty (child dirtied first) -> parent
     * renders once, child renders ONCE (not twice, §11 rule 6), both dirty
     * flags cleared, hooks fire child-before-parent. */
    hook_log_reset();
    pr = 0;
    cr = 0;
    cv = 20;
    pv = 3;
    nx_ui_state_write(cs, &cv, sizeof cv);
    nx_ui_state_write(ps, &pv, sizeof pv);
    assert(nx_ui_schedule_compute(sched, 4) == 2);
    assert(sched[0] == parent && sched[1] == child);

    assert(nx_ui_schedule_execute() == 1);
    assert(pr == 1 && cr == 1);
    assert(seen == 20);
    assert(nx_ui_dirty_count() == 0);
    assert(hook_log_len == 2);
    assert(hook_log[0].ctx == child && hook_log[0].kind == NX_UI_HOOK_UPDATE);
    assert(hook_log[1].ctx == parent && hook_log[1].kind == NX_UI_HOOK_UPDATE);

    nx_ui_component_unregister(parent);
    nx_ui_component_unregister(child);
    nx_ui_hook_clear(parent, NX_UI_HOOK_UPDATE);
    nx_ui_hook_clear(child, NX_UI_HOOK_UPDATE);
    assert(hdrops == 2);
}

/* -- Scenario 4: reader-not-covered (Test D) + §8.1 source-order hooks ---- */

typedef struct {
    uint64_t state;
    int *seq;
    int tag;
    int32_t *observed;
} reader_env;

static uint64_t render_reader_comp(nx_ui_component_id ctx, void *opaque) {
    reader_env *e = (reader_env *)opaque;
    e->seq[e->tag]++;
    nx_ui_render_begin(ctx);
    int32_t v = 0;
    nx_ui_state_read(e->state, &v, sizeof v);
    *e->observed = v;
    uint64_t n = make_text(nx_ui_context_child(ctx, 0, 0), v == 9 ? "nine" : "other");
    nx_ui_render_commit(ctx);
    return n;
}

static void test_reader_not_covered_and_source_order_hooks(void) {
    drain_dirty();
    hook_log_reset();

    uint64_t root = nx_ui_context_root();
    /* Create owner BEFORE reader so schedule_compute puts [owner, reader],
     * then place [reader, owner] in the tree's children list to verify §8.1
     * fires sibling hooks in TREE SOURCE ORDER (reader, then owner). */
    uint64_t owner = nx_ui_context_child(root, 1, 0);
    uint64_t reader = nx_ui_context_child(root, 2, 0);
    uint64_t slot = nx_ui_state_slot(owner, 0, sizeof(int32_t));
    int32_t init = 5, obs_owner = -1, obs_reader = -1;
    int seq[2] = { 0, 0 };
    int hdrops = 0;

    nx_ui_render_begin(owner);
    assert(nx_ui_state_is_fresh(slot));
    nx_ui_state_initialize(slot, &init, sizeof init);
    uint64_t o_node = make_text(nx_ui_context_child(owner, 0, 0), "other");
    nx_ui_render_commit(owner);

    nx_ui_render_begin(reader);
    int32_t tmp = 0;
    nx_ui_state_read(slot, &tmp, sizeof tmp);
    uint64_t r_node = make_text(nx_ui_context_child(reader, 0, 0), "other");
    nx_ui_render_commit(reader);

    /* Tree source order: [reader, owner]. */
    uint64_t kids[2] = { r_node, o_node };
    uint64_t root_col = make_col(nx_ui_context_child(root, 0, 0), kids, 2);

    reader_env o_env = { slot, seq, 0, &obs_owner };
    reader_env r_env = { slot, seq, 1, &obs_reader };
    nx_ui_component_register(owner, render_reader_comp, NULL, &o_env, sizeof o_env);
    nx_ui_component_register(reader, render_reader_comp, NULL, &r_env, sizeof r_env);
    register_log_hook(owner, NX_UI_HOOK_UPDATE, &hdrops);
    register_log_hook(reader, NX_UI_HOOK_UPDATE, &hdrops);
    nx_ui_tree_set_root(root, root_col);

    int32_t next = 9;
    nx_ui_state_write(slot, &next, sizeof next);
    uint64_t sched[4];
    assert(nx_ui_schedule_compute(sched, 4) == 2);
    assert(sched[0] == owner && sched[1] == reader);

    assert(nx_ui_schedule_execute() == 2);
    assert(seq[0] == 1 && seq[1] == 1);
    assert(obs_owner == 9 && obs_reader == 9);
    assert(nx_ui_dirty_count() == 0);
    assert(!nx_ui_node_is_alive(o_node));
    assert(!nx_ui_node_is_alive(r_node));
    assert(nx_ui_node_is_alive(root_col)); /* clean root kept intact */
    assert(nx_ui_node_for_component(owner) != o_node);
    assert(nx_ui_node_for_component(reader) != r_node);
    assert(hook_log_len == 2);
    /* Tree source order: reader precedes owner even though owner rendered first. */
    assert(hook_log[0].ctx == reader && hook_log[0].kind == NX_UI_HOOK_UPDATE);
    assert(hook_log[1].ctx == owner && hook_log[1].kind == NX_UI_HOOK_UPDATE);

    nx_ui_component_unregister(owner);
    nx_ui_component_unregister(reader);
    nx_ui_hook_clear(owner, NX_UI_HOOK_UPDATE);
    nx_ui_hook_clear(reader, NX_UI_HOOK_UPDATE);
    assert(hdrops == 2);
}

/* -- Scenario 5: detached subtree dropped + mount/unmount lifecycle ------- */

typedef struct {
    uint64_t flag_state;
    uint64_t child_ctx;
    uint64_t grandchild_ctx;
    int *slot_order;
    size_t *slot_order_len;
    int *hook_drops;
    int *handler_drops;
    uint64_t *captured_handler;
    uint64_t *captured_slot_a;
    uint64_t *captured_slot_b;
} detach_env;

static uint64_t render_detach_parent(nx_ui_component_id ctx, void *opaque) {
    detach_env *e = (detach_env *)opaque;
    nx_ui_render_begin(ctx);
    bool show = false;
    nx_ui_state_read(e->flag_state, &show, sizeof show);
    if (show) {
        nx_ui_render_begin(e->child_ctx);
        uint64_t sa = nx_ui_state_slot_with_drop(
            e->child_ctx, 0, sizeof(owned_slot_val), owned_slot_drop);
        if (nx_ui_state_is_fresh(sa)) {
            owned_slot_val va =
                make_owned_slot_val(1, e->slot_order, e->slot_order_len);
            nx_ui_state_initialize(sa, &va, sizeof va);
        }
        uint64_t sb = nx_ui_state_slot_with_drop(
            e->child_ctx, 1, sizeof(owned_slot_val), owned_slot_drop);
        if (nx_ui_state_is_fresh(sb)) {
            owned_slot_val vb =
                make_owned_slot_val(2, e->slot_order, e->slot_order_len);
            nx_ui_state_initialize(sb, &vb, sizeof vb);
        }
        *e->captured_slot_a = sa;
        *e->captured_slot_b = sb;
        register_log_hook(e->child_ctx, NX_UI_HOOK_MOUNT, e->hook_drops);
        register_log_hook(e->child_ctx, NX_UI_HOOK_UPDATE, e->hook_drops);
        register_log_hook(e->child_ctx, NX_UI_HOOK_UNMOUNT, e->hook_drops);

        nx_ui_render_begin(e->grandchild_ctx);
        register_log_hook(e->grandchild_ctx, NX_UI_HOOK_MOUNT, e->hook_drops);
        register_log_hook(e->grandchild_ctx, NX_UI_HOOK_UNMOUNT, e->hook_drops);
        uint64_t btn = make_button_with_handler(
            nx_ui_context_child(e->grandchild_ctx, 0, 0),
            e->handler_drops, e->captured_handler);
        nx_ui_render_commit(e->grandchild_ctx);

        uint64_t ckids[1] = { btn };
        uint64_t cnode = make_col(nx_ui_context_child(e->child_ctx, 0, 0), ckids, 1);
        nx_ui_render_commit(e->child_ctx);

        uint64_t pkids[1] = { cnode };
        uint64_t pnode = make_col(nx_ui_context_child(ctx, 0, 0), pkids, 1);
        nx_ui_render_commit(ctx);
        return pnode;
    }
    uint64_t empty = make_text(nx_ui_context_child(ctx, 0, 0), "closed");
    nx_ui_render_commit(ctx);
    return empty;
}

static void test_detached_subtree_dropped_and_lifecycle(void) {
    drain_dirty();
    hook_log_reset();

    uint64_t root = nx_ui_context_root();
    uint64_t child = nx_ui_context_child(root, 1, 0);
    uint64_t grandchild = nx_ui_context_child(child, 1, 0);
    uint64_t flag = nx_ui_state_slot(root, 0, sizeof(bool));
    bool init = false;
    int slot_order[4] = { 0 };
    size_t slot_order_len = 0;
    int hook_drops = 0;
    int handler_drops = 0;
    uint64_t btn_handler = 0;
    uint64_t slot_a = 0, slot_b = 0;

    detach_env env = {
        flag, child, grandchild, slot_order, &slot_order_len,
        &hook_drops, &handler_drops, &btn_handler, &slot_a, &slot_b
    };

    nx_ui_render_begin(root);
    assert(nx_ui_state_is_fresh(flag));
    nx_ui_state_initialize(flag, &init, sizeof init);
    uint64_t init_node = make_text(nx_ui_context_child(root, 0, 0), "closed");
    nx_ui_render_commit(root);

    register_log_hook(root, NX_UI_HOOK_UPDATE, &hook_drops);
    nx_ui_component_register(root, render_detach_parent, NULL, &env, sizeof env);
    nx_ui_tree_set_root(root, init_node);

    /* Open: mounts grandchild and child -> on mount fires children-first,
     * then root's on update. */
    bool open = true;
    nx_ui_state_write(flag, &open, sizeof open);
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_node_count(nx_ui_tree_root()) == 3);
    assert(hook_log_len == 3);
    assert(hook_log[0].ctx == grandchild && hook_log[0].kind == NX_UI_HOOK_MOUNT);
    assert(hook_log[1].ctx == child && hook_log[1].kind == NX_UI_HOOK_MOUNT);
    assert(hook_log[2].ctx == root && hook_log[2].kind == NX_UI_HOOK_UPDATE);
    assert(slot_order_len == 0);
    assert(handler_drops == 0);
    uint64_t open_root = nx_ui_tree_root();
    uint64_t open_child = nx_ui_node_for_component(child);
    uint64_t open_gc = nx_ui_node_for_component(grandchild);

    /* Close: detaches child + grandchild -> on unmount fires parent-before-
     * children (child then grandchild), state slots drop in reverse order
     * (ordinal 1 then 0), hooks cleared (5 hook envs dropped), handler env
     * dropped, detached nodes dead. */
    hook_log_reset();
    bool closed = false;
    nx_ui_state_write(flag, &closed, sizeof closed);
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_dirty_count() == 0);
    assert(nx_ui_node_count(nx_ui_tree_root()) == 1);
    assert(!nx_ui_node_is_alive(open_root));
    assert(!nx_ui_node_is_alive(open_child));
    assert(!nx_ui_node_is_alive(open_gc));
    assert(nx_ui_node_for_component(child) == 0);
    assert(nx_ui_node_for_component(grandchild) == 0);
    assert(hook_log_len == 3);
    assert(hook_log[0].ctx == child && hook_log[0].kind == NX_UI_HOOK_UNMOUNT);
    assert(hook_log[1].ctx == grandchild && hook_log[1].kind == NX_UI_HOOK_UNMOUNT);
    assert(hook_log[2].ctx == root && hook_log[2].kind == NX_UI_HOOK_UPDATE);
    assert(slot_order_len == 2);
    assert(slot_order[0] == 2 && slot_order[1] == 1); /* reverse declaration order */
    assert(handler_drops == 1);
    assert(hook_drops == 5); /* child: M/U/UNM + gc: M/UNM */
    assert(btn_handler != 0);

    /* Re-opening same identity initializes fresh state slots (§2.1). */
    hook_log_reset();
    open = true;
    nx_ui_state_write(flag, &open, sizeof open);
    assert(nx_ui_schedule_execute() == 1);
    assert(slot_order_len == 2);
    assert(handler_drops == 1);
    assert(hook_log_len == 3);
    assert(hook_log[0].ctx == grandchild && hook_log[0].kind == NX_UI_HOOK_MOUNT);
    assert(hook_log[1].ctx == child && hook_log[1].kind == NX_UI_HOOK_MOUNT);
    assert(hook_log[2].ctx == root && hook_log[2].kind == NX_UI_HOOK_UPDATE);

    /* Close again to release second mount's resources cleanly for LSan. */
    closed = false;
    nx_ui_state_write(flag, &closed, sizeof closed);
    assert(nx_ui_schedule_execute() == 1);
    assert(slot_order_len == 4);
    assert(handler_drops == 2);
    assert(hook_drops == 10);

    nx_ui_component_unregister(root);
    nx_ui_hook_clear(root, NX_UI_HOOK_UPDATE);
    assert(hook_drops == 11);
}

/* -- Scenario 6: failed render preserves old subtree + read set (§4) ------ */

typedef struct {
    uint64_t s1;
    uint64_t s2;
    bool fail;
} fail_env;

static uint64_t render_maybe_fail(nx_ui_component_id ctx, void *opaque) {
    fail_env *e = (fail_env *)opaque;
    nx_ui_render_begin(ctx);
    int32_t v = 0;
    if (e->fail) {
        nx_ui_state_read(e->s2, &v, sizeof v);
        nx_ui_render_abort(ctx);
        return 0;
    }
    nx_ui_state_read(e->s1, &v, sizeof v);
    uint64_t n = make_text(nx_ui_context_child(ctx, 0, 0), "ok");
    nx_ui_render_commit(ctx);
    return n;
}

static void test_failed_render_keeps_old_subtree_and_deps(void) {
    drain_dirty();
    hook_log_reset();

    uint64_t root = nx_ui_context_root();
    uint64_t s1 = nx_ui_state_slot(root, 0, sizeof(int32_t));
    uint64_t s2 = nx_ui_state_slot(root, 1, sizeof(int32_t));
    int32_t init = 1;
    int hook_drops = 0;

    nx_ui_render_begin(root);
    assert(nx_ui_state_is_fresh(s1));
    nx_ui_state_initialize(s1, &init, sizeof init);
    assert(nx_ui_state_is_fresh(s2));
    nx_ui_state_initialize(s2, &init, sizeof init);
    int32_t tmp = 0;
    nx_ui_state_read(s1, &tmp, sizeof tmp);
    uint64_t old_node = make_text(nx_ui_context_child(root, 0, 0), "ok");
    nx_ui_render_commit(root);

    fail_env env = { s1, s2, true };
    register_log_hook(root, NX_UI_HOOK_UPDATE, &hook_drops);
    nx_ui_component_register(root, render_maybe_fail, NULL, &env, sizeof env);
    nx_ui_tree_set_root(root, old_node);

    int32_t next = 2;
    nx_ui_state_write(s1, &next, sizeof next);
    assert(nx_ui_schedule_execute() == 0);
    assert(nx_ui_dirty_count() == 0);
    assert(nx_ui_tree_root() == old_node);
    assert(nx_ui_node_is_alive(old_node));
    assert(nx_ui_dependency_has_read(root, s1));
    assert(!nx_ui_dependency_has_read(root, s2));
    assert(hook_log_len == 0); /* no update hook on failed render */

    nx_ui_component_unregister(root);
    nx_ui_hook_clear(root, NX_UI_HOOK_UPDATE);
    assert(hook_drops == 1);
}

/* -- Scenario 7: hook write schedules next frame tick (§5.1 / §8) --------- */

typedef struct {
    uint64_t state;
    bool wrote;
} hook_write_env;

static void hook_write_once(void *opaque) {
    hook_write_env *e = (hook_write_env *)opaque;
    if (!e->wrote) {
        e->wrote = true;
        int32_t v = 2;
        nx_ui_state_write(e->state, &v, sizeof v);
    }
}

static uint64_t render_hook_write(nx_ui_component_id ctx, void *opaque) {
    uint64_t state = *(const uint64_t *)opaque;
    nx_ui_render_begin(ctx);
    int32_t v = 0;
    nx_ui_state_read(state, &v, sizeof v);
    uint64_t n = make_text(nx_ui_context_child(ctx, 0, 0), v == 2 ? "two" : "one");
    nx_ui_render_commit(ctx);
    return n;
}

static void test_hook_write_enqueues_next_frame(void) {
    drain_dirty();
    uint64_t root = nx_ui_context_root();
    uint64_t s = nx_ui_state_slot(root, 0, sizeof(int32_t));
    int32_t init = 0;

    nx_ui_render_begin(root);
    assert(nx_ui_state_is_fresh(s));
    nx_ui_state_initialize(s, &init, sizeof init);
    uint64_t old = make_text(nx_ui_context_child(root, 0, 0), "init");
    nx_ui_render_commit(root);

    hook_write_env henv = { s, false };
    nx_ui_hook_set_erased(root, NX_UI_HOOK_UPDATE, hook_write_once, NULL,
                          &henv, sizeof henv);
    nx_ui_component_register(root, render_hook_write, NULL, &s, sizeof s);
    nx_ui_tree_set_root(root, old);

    int32_t one = 1;
    nx_ui_state_write(s, &one, sizeof one);
    /* Frame 1 clears dirty at render-begin; hook writes 2 -> re-enqueued. */
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_dirty_count() == 1);
    assert(nx_ui_dirty_is_dirty(root));
    int32_t observed = 0;
    nx_ui_state_read(s, &observed, sizeof observed);
    assert(observed == 2);

    /* Frame 2 consumes the hook's write and converges cleanly. */
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_dirty_count() == 0);

    nx_ui_component_unregister(root);
    nx_ui_hook_clear(root, NX_UI_HOOK_UPDATE);
}

/* -- Scenario 8: dirty child only (Test F) + wrapper `view { D() }` ------- */

typedef struct {
    uint64_t child_ctx;
    uint64_t state;
    bool show_wrap;
    int *child_renders;
} wrap_env;

static uint64_t render_wrap_root(nx_ui_component_id ctx, void *opaque) {
    wrap_env *e = (wrap_env *)opaque;
    nx_ui_render_begin(ctx);
    bool show = e->show_wrap;
    nx_ui_state_read(e->state, &show, sizeof show);
    if (show) {
        /* Wrapper component returns inner child's node directly (same handle). */
        nx_ui_render_begin(e->child_ctx);
        (*e->child_renders)++;
        uint64_t inner = make_text(nx_ui_context_child(e->child_ctx, 0, 0), "wrapped");
        nx_ui_render_commit(e->child_ctx);
        nx_ui_render_commit(ctx);
        return inner;
    }
    uint64_t plain = make_text(nx_ui_context_child(ctx, 0, 0), "plain");
    nx_ui_render_commit(ctx);
    return plain;
}

static uint64_t render_only_child_f(nx_ui_component_id ctx, void *opaque) {
    uint64_t state = *(const uint64_t *)opaque;
    nx_ui_render_begin(ctx);
    int32_t v = 0;
    nx_ui_state_read(state, &v, sizeof v);
    uint64_t n = make_text(nx_ui_context_child(ctx, 0, 0), v == 7 ? "seven" : "zero");
    nx_ui_render_commit(ctx);
    return n;
}

static void test_dirty_child_clean_parent_and_wrapper(void) {
    drain_dirty();
    hook_log_reset();

    /* Test F: clean parent, dirty child -> only child re-renders, parent
     * stays alive and its update hook does not fire. */
    uint64_t parent = nx_ui_context_root();
    uint64_t child = nx_ui_context_child(parent, 1, 0);
    uint64_t cs = nx_ui_state_slot(child, 0, sizeof(int32_t));
    int32_t init = 0;
    int hdrops = 0;

    nx_ui_render_begin(child);
    assert(nx_ui_state_is_fresh(cs));
    nx_ui_state_initialize(cs, &init, sizeof init);
    uint64_t old_c = make_text(nx_ui_context_child(child, 0, 0), "zero");
    nx_ui_render_commit(child);
    uint64_t kids[1] = { old_c };
    uint64_t p_node = make_col(nx_ui_context_child(parent, 0, 0), kids, 1);

    register_log_hook(parent, NX_UI_HOOK_UPDATE, &hdrops);
    register_log_hook(child, NX_UI_HOOK_UPDATE, &hdrops);
    nx_ui_component_register(child, render_only_child_f, NULL, &cs, sizeof cs);
    nx_ui_tree_set_root(parent, p_node);

    int32_t seven = 7;
    nx_ui_state_write(cs, &seven, sizeof seven);
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_dirty_count() == 0);
    assert(nx_ui_node_is_alive(p_node));
    assert(!nx_ui_node_is_alive(old_c));
    assert(hook_log_len == 1);
    assert(hook_log[0].ctx == child && hook_log[0].kind == NX_UI_HOOK_UPDATE);

    nx_ui_component_unregister(child);
    nx_ui_hook_clear(parent, NX_UI_HOOK_UPDATE);
    nx_ui_hook_clear(child, NX_UI_HOOK_UPDATE);

    /* Wrapper `view { D() }`: parent and child share the same root node. */
    hook_log_reset();
    uint64_t w_root = nx_ui_context_root();
    uint64_t w_inner = nx_ui_context_child(w_root, 1, 0);
    uint64_t ws = nx_ui_state_slot(w_root, 0, sizeof(bool));
    bool w_init = true;
    int inner_renders = 0;

    nx_ui_render_begin(w_root);
    assert(nx_ui_state_is_fresh(ws));
    nx_ui_state_initialize(ws, &w_init, sizeof w_init);
    nx_ui_render_begin(w_inner);
    uint64_t w_node = make_text(nx_ui_context_child(w_inner, 0, 0), "wrapped");
    nx_ui_render_commit(w_inner);
    nx_ui_render_commit(w_root);

    wrap_env wenv = { w_inner, ws, true, &inner_renders };
    register_log_hook(w_root, NX_UI_HOOK_UPDATE, &hdrops);
    register_log_hook(w_inner, NX_UI_HOOK_UPDATE, &hdrops);
    register_log_hook(w_inner, NX_UI_HOOK_UNMOUNT, &hdrops);
    nx_ui_component_register(w_root, render_wrap_root, NULL, &wenv, sizeof wenv);
    nx_ui_tree_set_root(w_root, w_node);

    /* Re-render while still wrapped: inner fires update BEFORE wrapper. */
    nx_ui_state_write(ws, &w_init, sizeof w_init);
    assert(nx_ui_schedule_execute() == 1);
    assert(inner_renders == 1);
    assert(hook_log_len == 2);
    assert(hook_log[0].ctx == w_inner && hook_log[0].kind == NX_UI_HOOK_UPDATE);
    assert(hook_log[1].ctx == w_root && hook_log[1].kind == NX_UI_HOOK_UPDATE);

    /* Replace with plain leaf: inner unmounts and clears hooks. */
    hook_log_reset();
    bool hide = false;
    nx_ui_state_write(ws, &hide, sizeof hide);
    assert(nx_ui_schedule_execute() == 1);
    assert(hook_log_len == 2);
    assert(hook_log[0].ctx == w_inner && hook_log[0].kind == NX_UI_HOOK_UNMOUNT);
    assert(hook_log[1].ctx == w_root && hook_log[1].kind == NX_UI_HOOK_UPDATE);

    /* Replace edge checks: invalid/unattached handles return false. */
    assert(!nx_ui_tree_replace_node(0, nx_ui_tree_root()));
    assert(!nx_ui_tree_replace_node(nx_ui_tree_root(), 0));
    uint64_t orphan = make_text(w_root, "orphan");
    assert(!nx_ui_tree_replace_node(orphan, nx_ui_tree_root()));

    nx_ui_component_unregister(w_root);
    nx_ui_hook_clear(w_root, NX_UI_HOOK_UPDATE);
    assert(hdrops == 5);
}

/* -- Scenario 9: subprocess stale/error probes ---------------------------- */

static int run_stale_detached_handler_probe(void) {
    uint64_t root = nx_ui_context_root();
    uint64_t child = nx_ui_context_child(root, 1, 0);
    uint64_t grandchild = nx_ui_context_child(child, 1, 0);
    uint64_t flag = nx_ui_state_slot(root, 0, sizeof(bool));
    bool init = true;
    int slot_order[4] = { 0 };
    size_t slot_order_len = 0;
    int hook_drops = 0, handler_drops = 0;
    uint64_t btn_handler = 0, sa = 0, sb = 0;
    detach_env env = {
        flag, child, grandchild, slot_order, &slot_order_len,
        &hook_drops, &handler_drops, &btn_handler, &sa, &sb
    };
    nx_ui_render_begin(root);
    assert(nx_ui_state_is_fresh(flag));
    nx_ui_state_initialize(flag, &init, sizeof init);
    uint64_t init_node = make_text(nx_ui_context_child(root, 0, 0), "tmp");
    nx_ui_render_commit(root);
    nx_ui_component_register(root, render_detach_parent, NULL, &env, sizeof env);
    nx_ui_tree_set_root(root, init_node);
    nx_ui_state_write(flag, &init, sizeof init);
    assert(nx_ui_schedule_execute() == 1);
    bool closed = false;
    nx_ui_state_write(flag, &closed, sizeof closed);
    assert(nx_ui_schedule_execute() == 1);
    /* Must panic + abort: detached handler was dropped. */
    int32_t ev = 0;
    nx_ui_handler_call(btn_handler, &ev, sizeof ev);
    return 0;
}

static int run_stale_detached_state_probe(void) {
    uint64_t root = nx_ui_context_root();
    uint64_t child = nx_ui_context_child(root, 1, 0);
    uint64_t grandchild = nx_ui_context_child(child, 1, 0);
    uint64_t flag = nx_ui_state_slot(root, 0, sizeof(bool));
    bool init = true;
    int slot_order[4] = { 0 };
    size_t slot_order_len = 0;
    int hook_drops = 0, handler_drops = 0;
    uint64_t btn_handler = 0, sa = 0, sb = 0;
    detach_env env = {
        flag, child, grandchild, slot_order, &slot_order_len,
        &hook_drops, &handler_drops, &btn_handler, &sa, &sb
    };
    nx_ui_render_begin(root);
    assert(nx_ui_state_is_fresh(flag));
    nx_ui_state_initialize(flag, &init, sizeof init);
    uint64_t init_node = make_text(nx_ui_context_child(root, 0, 0), "tmp");
    nx_ui_render_commit(root);
    nx_ui_component_register(root, render_detach_parent, NULL, &env, sizeof env);
    nx_ui_tree_set_root(root, init_node);
    nx_ui_state_write(flag, &init, sizeof init);
    assert(nx_ui_schedule_execute() == 1);
    bool closed = false;
    nx_ui_state_write(flag, &closed, sizeof closed);
    assert(nx_ui_schedule_execute() == 1);
    /* Must panic + abort: detached state slot was destroyed. */
    owned_slot_val dummy;
    nx_ui_state_read(sa, &dummy, sizeof dummy);
    return 0;
}

static int run_execute_during_render_probe(void) {
    uint64_t root = nx_ui_context_root();
    nx_ui_render_begin(root);
    (void)nx_ui_schedule_execute();
    return 0;
}

int main(int argc, char **argv) {
    if (argc == 2 && strcmp(argv[1], "--stale-detached-handler") == 0) {
        return run_stale_detached_handler_probe();
    }
    if (argc == 2 && strcmp(argv[1], "--stale-detached-state") == 0) {
        return run_stale_detached_state_probe();
    }
    if (argc == 2 && strcmp(argv[1], "--execute-during-render") == 0) {
        return run_execute_during_render_probe();
    }

    test_empty_schedule_noop();
    test_single_dirty_owner();
    test_parent_reconciliation_and_both_dirty();
    test_reader_not_covered_and_source_order_hooks();
    test_detached_subtree_dropped_and_lifecycle();
    test_failed_render_keeps_old_subtree_and_deps();
    test_hook_write_enqueues_next_frame();
    test_dirty_child_clean_parent_and_wrapper();

    printf("SCHEDULE_EXEC_OK\n");
    return 0;
}
