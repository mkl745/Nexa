/*
 * C ABI smoke test for the nxr-ui runtime builtins (Phase 09 sub-task 2).
 *
 * Compiled and executed by `tests/c_abi_smoke.rs` with the same warning
 * profile as generated code (-Wall -Wextra -Werror). Exercises every
 * builtin family from C: context frames, keys, element construction with
 * typed props and children, state slots (freshness + typed read/write),
 * handler storage, hook registration, and tree inspection/dump.
 */
#include <assert.h>
#include <string.h>

#include "nxr_ui.h"

static nx_str lit(const char *v) {
    nx_str r;
    r.ptr = (const uint8_t *)v;
    r.len = strlen(v);
    return r;
}

int main(void) {
    /* -- context frames ------------------------------------------------- */
    uint64_t root = nx_ui_context_root();
    assert(root != 0);
    uint64_t child = nx_ui_context_child(root, 1, nx_ui_key_index(0));
    assert(child != root);
    uint64_t keyed = nx_ui_context_keyed(root, nx_ui_key_from_str(lit("k")));
    assert(keyed != root && keyed != child);

    /* -- keys ------------------------------------------------------------ */
    assert(nx_ui_key_none() == 0);
    assert(nx_ui_key_index(0) != 0);
    assert(nx_ui_key_index(0) != nx_ui_key_index(1));
    assert(nx_ui_key_from_str(lit("abc")) == nx_ui_key_from_str(lit("abc")));
    assert(nx_ui_key_from_str(lit("abc")) != nx_ui_key_from_str(lit("abd")));
    assert(nx_ui_key_from_i64(42) == nx_ui_key_from_i64(42));
    assert(nx_ui_key_from_i64(0) != nx_ui_key_none());

    /* -- state slots ----------------------------------------------------- */
    uint64_t st = nx_ui_state_slot(root, 0, sizeof(int32_t));
    assert(st != 0);
    assert(nx_ui_state_is_fresh(st));
    assert(!nx_ui_state_is_fresh(st));
    int32_t v = 42;
    nx_ui_state_write(st, &v, sizeof v);
    int32_t out = 0;
    nx_ui_state_read(st, &out, sizeof out);
    assert(out == 42);
    /* Same (ctx, ordinal): existing slot, initializer must not re-run. */
    uint64_t st_again = nx_ui_state_slot(root, 0, sizeof(int32_t));
    assert(st_again == st);
    assert(!nx_ui_state_is_fresh(st_again));
    /* Different ordinal: different slot. */
    assert(nx_ui_state_slot(root, 1, sizeof(int32_t)) != st);

    /* -- replace composition (9B.1a) -------------------------------------
     * Generated code for `State::replace` (Copy-only) is exactly this
     * sequence: read the old value into a separate temporary, then write
     * the new value. The old value must survive the write and must not
     * alias slot storage.
     */
    uint64_t rslot = nx_ui_state_slot(root, 2, sizeof(int32_t));
    int32_t init = 10;
    nx_ui_state_write(rslot, &init, sizeof init);
    int32_t old0 = 0;
    int32_t new0 = 20;
    nx_ui_state_read(rslot, &old0, sizeof old0);
    nx_ui_state_write(rslot, &new0, sizeof new0);
    assert(old0 == 10);
    int32_t old1 = 0;
    int32_t new1 = 30;
    nx_ui_state_read(rslot, &old1, sizeof old1);
    nx_ui_state_write(rslot, &new1, sizeof new1);
    assert(old1 == 20); /* chained: previous replace's value */
    int32_t now = 0;
    nx_ui_state_read(rslot, &now, sizeof now);
    assert(now == 30);
    /* The returned value is an independent copy, not a slot alias. */
    old1 = -1;
    nx_ui_state_read(rslot, &now, sizeof now);
    assert(now == 30);
    /* Width independence: the same read-then-write works for any Copy size. */
    uint64_t fslot = nx_ui_state_slot(root, 3, sizeof(float));
    float fold = 0.0f;
    float fnew = 2.5f;
    nx_ui_state_read(fslot, &fold, sizeof fold);
    assert(fold == 0.0f);
    nx_ui_state_write(fslot, &fnew, sizeof fnew);
    nx_ui_state_read(fslot, &fold, sizeof fold);
    assert(fold == 2.5f);

    /* -- handler + hooks (stored, never invoked in this build) ----------- */
    nx_ui_thunk thunk;
    thunk.fn = 0x1234u;
    thunk.env = NULL;
    thunk.env_size = 0;
    uint64_t handler = nx_ui_handler_new(thunk);
    assert(handler != 0);
    nx_ui_hook(root, NX_UI_HOOK_MOUNT, thunk);
    nx_ui_hook(root, NX_UI_HOOK_UPDATE, thunk);
    nx_ui_hook(root, NX_UI_HOOK_UNMOUNT, thunk);

    /* -- element tree: Column(gap: 4) { Text, Button } ------------------- */
    uint64_t text_ctx = nx_ui_context_child(child, 1, nx_ui_key_none());
    nx_ui_prop text_props[1];
    text_props[0].name = "text";
    text_props[0].kind = NX_UIV_STR;
    text_props[0].v.s = lit("hi");
    uint64_t text = nx_ui_element(text_ctx, "Text", 1, text_props);

    uint64_t btn_ctx = nx_ui_context_child(child, 2, nx_ui_key_none());
    nx_ui_prop btn_props[2];
    btn_props[0].name = "label";
    btn_props[0].kind = NX_UIV_STR;
    btn_props[0].v.s = lit("go");
    btn_props[1].name = "on_click";
    btn_props[1].kind = NX_UIV_HANDLER;
    btn_props[1].v.handle = handler;
    uint64_t button = nx_ui_element(btn_ctx, "Button", 2, btn_props);

    uint64_t kids[2];
    kids[0] = text;
    kids[1] = button;
    nx_vec_raw kids_raw;
    kids_raw.ptr = kids;
    kids_raw.len = 2;
    kids_raw.cap = 2;

    nx_ui_prop col_props[2];
    col_props[0].name = "gap";
    col_props[0].kind = NX_UIV_F32;
    col_props[0].v.f32 = 4.0f;
    col_props[1].name = "children";
    col_props[1].kind = NX_UIV_NODES;
    col_props[1].v.nodes = kids_raw;
    uint64_t column = nx_ui_element(child, "Column", 2, col_props);

    /* -- inspection ------------------------------------------------------ */
    assert(nx_ui_node_count(column) == 3);
    assert(strcmp(nx_ui_node_kind(column), "Column") == 0);
    assert(strcmp(nx_ui_node_kind(text), "Text") == 0);
    assert(strcmp(nx_ui_node_kind(button), "Button") == 0);

    nx_ui_dump(column);
    printf("C_ABI_OK\n");
    return 0;
}
