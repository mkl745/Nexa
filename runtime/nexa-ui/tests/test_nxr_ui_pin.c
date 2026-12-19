/*
 * C ABI test for node pins (9B.6a Q2; UI_LANGUAGE §4.3, STATE_MODEL §5.4).
 *
 * Compiled and executed by `pin_abi_smoke.rs` with `-Wall -Wextra -Werror`
 * and under ASan + LSan (`detect_leaks=1`). Each scenario checks one rule:
 *   S1  a pinned node detached by a schedule replace is not swept;
 *   S2  an unpin requested during a render is deferred until the schedule has
 *       committed and replaced the parent's subtree, then the node is freed;
 *   S3  a pinned child of a freed detached parent survives as a detached root,
 *       and is freed when its own pin is released;
 *   S4  unregistering a component releases the pin its env holds, and the
 *       node is collected;
 *   S5  whole-tree shutdown releases the pins held by live components, frees
 *       a pinned node outside the committed tree, and frees the tree.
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

/* -- S1-S2: a root component whose subtree may drop a pinned child -------- */

/* state: 0 keep `kid` under the column, 1 drop it, 2 drop it and unpin it
 * while rendering (the release is deferred). */
typedef struct {
    uint64_t state;
    uint64_t kid;
} root_env;

static uint64_t render_root(nx_ui_component_id ctx, void *opaque) {
    root_env *e = (root_env *)opaque;
    nx_ui_render_begin(ctx);
    int32_t mode = 0;
    nx_ui_state_read(e->state, &mode, sizeof mode);
    uint64_t col_ctx = nx_ui_context_child(ctx, 1, nx_ui_key_none());
    uint64_t node;
    if (mode == 0) {
        uint64_t kids[1] = { e->kid };
        node = make_col(col_ctx, kids, 1);
    } else {
        node = make_col(col_ctx, NULL, 0);
        if (mode == 2) {
            nx_ui_node_unpin(e->kid);
            /* Deferred: the node is still alive while the render is open. */
            assert(nx_ui_node_deferred_unpin_count() == 1);
            assert(nx_ui_node_is_alive(e->kid));
        }
    }
    nx_ui_render_commit(ctx);
    return node;
}

static void test_s1_s2_sweep_skips_pinned_and_unpin_is_deferred(void) {
    uint64_t root = nx_ui_context_root();
    uint64_t s = nx_ui_state_slot(root, 0, sizeof(int32_t));
    int32_t zero = 0;
    nx_ui_render_begin(root);
    assert(nx_ui_state_is_fresh(s));
    nx_ui_state_initialize(s, &zero, sizeof zero);
    uint64_t kid = make_text(nx_ui_context_child(root, 2, nx_ui_key_none()), "kid");
    nx_ui_render_commit(root);

    root_env env = { s, kid };
    nx_ui_component_register(root, render_root, NULL, &env, sizeof env);
    uint64_t first = render_root(root, nx_ui_component_env(root));
    nx_ui_tree_set_root(root, first);
    assert(nx_ui_node_is_alive(kid));

    /* A child env retains `kid`. */
    nx_ui_node_pin(kid);
    assert(nx_ui_node_pin_count(kid) == 1);

    /* S1: the frame drops `kid`; its old parent is replaced and swept, but
     * the pinned `kid` is kept. */
    int32_t one = 1;
    nx_ui_state_write(s, &one, sizeof one);
    assert(nx_ui_schedule_execute() == 1);
    assert(nx_ui_node_is_alive(kid));
    assert(!nx_ui_node_is_alive(first));
    assert(nx_ui_node_pin_count(kid) == 1);
    assert(nx_ui_node_deferred_unpin_count() == 0);

    /* S2: the next frame releases the pin during its render. The release is
     * deferred, and the node is freed only after the replace. */
    int32_t two = 2;
    nx_ui_state_write(s, &two, sizeof two);
    assert(nx_ui_schedule_execute() == 1);
    assert(!nx_ui_node_is_alive(kid));
    assert(nx_ui_node_pin_count(kid) == 0);
    assert(nx_ui_node_deferred_unpin_count() == 0);

    nx_ui_component_unregister(root);
}

/* -- S3: pinned child of a freed detached parent ------------------------- */

static void test_s3_pinned_child_survives_parent_free(void) {
    uint64_t root = nx_ui_context_root();
    uint64_t child = make_text(root, "child");
    uint64_t kids[1] = { child };
    uint64_t parent = make_col(root, kids, 1);

    nx_ui_node_pin(child);
    nx_ui_node_pin(parent);
    /* Releasing the parent frees it; the pinned child survives. */
    nx_ui_node_unpin(parent);
    assert(!nx_ui_node_is_alive(parent));
    assert(nx_ui_node_is_alive(child));
    assert(nx_ui_node_pin_count(child) == 1);

    nx_ui_node_unpin(child);
    assert(!nx_ui_node_is_alive(child));
}

/* -- S4: unregistering a component releases its env pin ------------------ */

typedef struct {
    uint64_t node;
} leaf_env;

static uint64_t render_leaf(nx_ui_component_id ctx, void *opaque) {
    (void)ctx;
    (void)opaque;
    return 0;
}

static void leaf_env_drop(void *opaque) {
    leaf_env *e = (leaf_env *)opaque;
    nx_ui_node_unpin(e->node);
}

static void test_s4_unregister_releases_pins(void) {
    uint64_t root = nx_ui_context_root();
    uint64_t comp = nx_ui_context_child(root, 3, nx_ui_key_none());
    uint64_t node = make_text(root, "held");

    leaf_env env = { node };
    nx_ui_node_pin(node);
    nx_ui_component_register(comp, render_leaf, leaf_env_drop, &env, sizeof env);
    assert(nx_ui_node_pin_count(node) == 1);
    assert(nx_ui_node_is_alive(node));

    nx_ui_component_unregister(comp);
    assert(!nx_ui_node_is_alive(node));
}

/* -- S5: shutdown releases pins held by live components ------------------- */

static void test_s5_shutdown_releases_pins(void) {
    uint64_t root = nx_ui_context_root();
    nx_ui_render_begin(root);
    uint64_t live = make_text(nx_ui_context_child(root, 4, nx_ui_key_none()), "live");
    uint64_t orphan = make_text(nx_ui_context_child(root, 5, nx_ui_key_none()), "orphan");
    nx_ui_render_commit(root);

    nx_ui_tree_set_root(root, live);
    leaf_env env = { orphan };
    nx_ui_node_pin(orphan);
    nx_ui_component_register(root, render_leaf, leaf_env_drop, &env, sizeof env);
    assert(nx_ui_node_pin_count(orphan) == 1);
    assert(nx_ui_node_is_alive(orphan));

    nx_ui_tree_shutdown();
    assert(!nx_ui_node_is_alive(orphan));
    assert(!nx_ui_node_is_alive(live));
    assert(nx_ui_node_deferred_unpin_count() == 0);
}

int main(void) {
    test_s1_s2_sweep_skips_pinned_and_unpin_is_deferred();
    test_s3_pinned_child_survives_parent_free();
    test_s4_unregister_releases_pins();
    test_s5_shutdown_releases_pins();
    printf("PIN_OK\n");
    return 0;
}
