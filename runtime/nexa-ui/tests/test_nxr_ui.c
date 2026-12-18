/*
 * C ABI smoke test for the nxr-ui runtime builtins (Phase 09 sub-task 2).
 *
 * Compiled and executed by `tests/c_abi_smoke.rs` with the same warning
 * profile as generated code (-Wall -Wextra -Werror). Exercises every
 * builtin family from C: context frames, keys, element construction with
 * typed props and children, state slots (freshness + typed read/write),
 * handler storage, legacy/erased hook registration and invocation, and tree
 * inspection/dump.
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

static void with_add_one(void *env, void *slot, void *out) {
    (void)env;
    *(int32_t *)out = *(const int32_t *)slot + 1;
}

static void with_nested_read(void *env, void *slot, void *out) {
    uint64_t state = *(const uint64_t *)env;
    int32_t nested = 0;
    nx_ui_state_read(state, &nested, sizeof nested);
    *(int32_t *)out = *(const int32_t *)slot + nested;
}

static void with_forbidden_write(void *env, void *slot, void *out) {
    uint64_t state = *(const uint64_t *)env;
    int32_t value = *(const int32_t *)slot;
    (void)out;
    nx_ui_state_write(state, &value, sizeof value);
}

static void with_write_other_slot(void *env, void *slot, void *out) {
    uint64_t other = *(const uint64_t *)env;
    int32_t value = *(const int32_t *)slot + 1;
    (void)out;
    nx_ui_state_write(other, &value, sizeof value);
}

static int drop_counter;
static uint64_t reentrant_drop_state;

static void reenter_during_drop(void *value) {
    int32_t out = 0;
    (void)value;
    nx_ui_state_read(reentrant_drop_state, &out, sizeof out);
}

static void count_drop(void *value) {
    (void)value;
    ++drop_counter;
}

typedef struct {
    int value;
    int *drops;
    uint64_t ctx;
} hook_test_env;

static int hook_seen_value;

static void hook_record(void *opaque) {
    const hook_test_env *env = (const hook_test_env *)opaque;
    hook_seen_value = env->value;
}

static void hook_count_drop(void *opaque) {
    hook_test_env *env = (hook_test_env *)opaque;
    if (env->drops != NULL) {
        ++*env->drops;
    }
}

static void hook_replace_during_invoke(void *opaque) {
    hook_test_env *env = (hook_test_env *)opaque;
    hook_test_env replacement = { 52, env->drops, env->ctx };
    hook_seen_value = env->value;
    nx_ui_hook_set_erased(env->ctx, NX_UI_HOOK_UPDATE, hook_record,
                          hook_count_drop, &replacement, sizeof replacement);
    /* The active adapter's temporary retain postpones its environment drop. */
    assert(*env->drops == 0);
}

static void hook_register_from_stack(uint64_t ctx, int *drops) {
    hook_test_env source = { 41, drops, ctx };
    nx_ui_hook_set_erased(ctx, NX_UI_HOOK_MOUNT, hook_record,
                          hook_count_drop, &source, sizeof source);
    source.value = -1; /* runtime must have copied the source bytes */
}

static void test_erased_hooks(uint64_t ctx) {
    int drops = 0;
    hook_seen_value = -1;
    nx_ui_hook_invoke(ctx, NX_UI_HOOK_MOUNT);
    assert(hook_seen_value == -1); /* empty invoke is a no-op */

    hook_register_from_stack(ctx, &drops);
    nx_ui_hook_invoke(ctx, NX_UI_HOOK_MOUNT);
    assert(hook_seen_value == 41);
    assert(drops == 0);

    hook_test_env replacement = { 42, &drops, ctx };
    nx_ui_hook_set_erased(ctx, NX_UI_HOOK_MOUNT, hook_record,
                          hook_count_drop, &replacement, sizeof replacement);
    assert(drops == 1); /* replacing releases the old environment */
    nx_ui_hook_invoke(ctx, NX_UI_HOOK_MOUNT);
    assert(hook_seen_value == 42);
    nx_ui_hook_clear(ctx, NX_UI_HOOK_MOUNT);
    assert(drops == 2);
    nx_ui_hook_clear(ctx, NX_UI_HOOK_MOUNT);
    assert(drops == 2); /* clearing empty is idempotent */
    hook_seen_value = -1;
    nx_ui_hook_invoke(ctx, NX_UI_HOOK_MOUNT);
    assert(hook_seen_value == -1); /* invoke after clear is a no-op */

    int reentrant_drops = 0;
    hook_test_env first = { 51, &reentrant_drops, ctx };
    nx_ui_hook_set_erased(ctx, NX_UI_HOOK_UPDATE,
                          hook_replace_during_invoke, hook_count_drop,
                          &first, sizeof first);
    nx_ui_hook_invoke(ctx, NX_UI_HOOK_UPDATE);
    assert(hook_seen_value == 51);
    assert(reentrant_drops == 1); /* old drop is deferred to return */
    nx_ui_hook_invoke(ctx, NX_UI_HOOK_UPDATE);
    assert(hook_seen_value == 52);
    nx_ui_hook_clear(ctx, NX_UI_HOOK_UPDATE);
    assert(reentrant_drops == 2);
}

static void increment(void *env, void *slot) {
    (void)env;
    ++*(int32_t *)slot;
}

static void nested_update(void *env, void *slot) {
    (void)slot;
    (void)nx_ui_state_update(*(uint64_t *)env, sizeof(int32_t), increment, NULL);
}

static int reentrant_write_probe(void) {
    uint64_t root = nx_ui_context_root();
    uint64_t state = nx_ui_state_slot(root, 90, sizeof(int32_t));
    int32_t initial = 7;
    int32_t out = 0;
    nx_ui_state_write(state, &initial, sizeof initial);
    (void)nx_ui_state_with(state, sizeof out, with_forbidden_write, &state, &out);
    return 0;
}

int main(int argc, char **argv) {
    if (argc == 2 && strcmp(argv[1], "--nested-update") == 0) {
        uint64_t state = nx_ui_state_slot(nx_ui_context_root(), 90, sizeof(int32_t));
        return (int)nx_ui_state_update(state, sizeof(int32_t), nested_update, &state);
    }
    if (argc == 2 && strcmp(argv[1], "--reentrant-write") == 0) {
        return reentrant_write_probe();
    }
    if (argc == 2 && strcmp(argv[1], "--reentrant-drop") == 0) {
        uint64_t root = nx_ui_context_root();
        reentrant_drop_state = nx_ui_state_slot_with_drop(
            root, 91, sizeof(int32_t), reenter_during_drop);
        int32_t initial = 1;
        int32_t replacement = 2;
        nx_ui_state_write(reentrant_drop_state, &initial, sizeof initial);
        nx_ui_state_write_drop(reentrant_drop_state, &replacement, sizeof replacement);
        return 0;
    }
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

    /* -- synchronous typed with adapter (9B.1b; non-Copy in 9B.1d) ------ */
    int32_t with_out = 0;
    assert(nx_ui_state_with(st, sizeof with_out, with_add_one, NULL, &with_out) == 0);
    assert(with_out == 43);
    nx_ui_state_read(st, &out, sizeof out);
    assert(out == 42); /* with does not mutate or replace the slot */
    uint64_t with_state = st;
    with_out = 0;
    assert(nx_ui_state_with(st, sizeof with_out, with_nested_read, &with_state, &with_out) == 0);
    assert(with_out == 84); /* nested get on the same slot is a shared read */
    assert(nx_ui_state_with(st, sizeof with_out + 1, with_add_one, NULL, &with_out) != 0);
    assert(nx_ui_state_with(0, sizeof with_out, with_add_one, NULL, &with_out) != 0);
    assert(nx_ui_state_with(st, sizeof with_out, NULL, NULL, &with_out) != 0);
    assert(nx_ui_state_with(st, sizeof with_out, with_add_one, NULL, NULL) != 0);

    uint64_t other = nx_ui_state_slot(root, 91, sizeof(int32_t));
    int32_t other_initial = 0;
    nx_ui_state_write(other, &other_initial, sizeof other_initial);
    assert(nx_ui_state_with(st, sizeof with_out, with_write_other_slot, &other, &with_out) == 0);
    nx_ui_state_read(other, &out, sizeof out);
    assert(out == 43); /* writes to a different slot remain permitted */
    assert(nx_ui_state_update(other, sizeof out + 1, increment, NULL) != 0);
    assert(nx_ui_state_update(other, sizeof out, NULL, NULL) != 0);
    assert(nx_ui_state_update(0, sizeof out, increment, NULL) != 0);
    assert(nx_ui_state_update(other, sizeof out, increment, NULL) == 0);
    nx_ui_state_read(other, &out, sizeof out);
    assert(out == 44);

    /* Same (ctx, ordinal): existing slot, initializer must not re-run. */
    uint64_t st_again = nx_ui_state_slot(root, 0, sizeof(int32_t));
    assert(st_again == st);
    assert(!nx_ui_state_is_fresh(st_again));
    /* Different ordinal: different slot. */
    assert(nx_ui_state_slot(root, 1, sizeof(int32_t)) != st);

    /* -- drop-aware slot/write ABI -------------------------------------- */
    uint64_t dslot = nx_ui_state_slot_with_drop(root, 4, sizeof(int32_t), count_drop);
    int32_t dfirst = 11;
    int32_t dsecond = 12;
    int32_t dthird = 13;
    drop_counter = 0;
    /* Raw initialization marks the slot initialized; the next drop-write
     * destroys exactly the previous value before installing the new bytes. */
    nx_ui_state_write(dslot, &dfirst, sizeof dfirst);
    nx_ui_state_write_drop(dslot, &dsecond, sizeof dsecond);
    assert(drop_counter == 1);
    nx_ui_state_write_drop(dslot, &dthird, sizeof dthird);
    assert(drop_counter == 2);
    int32_t dcurrent = 0;
    nx_ui_state_read(dslot, &dcurrent, sizeof dcurrent);
    assert(dcurrent == dthird);

    /* On a fresh slot the first drop-write must not call the dropper on
     * zero-filled, never-initialized storage. The next overwrite does. */
    uint64_t fresh_dslot = nx_ui_state_slot_with_drop(root, 5, sizeof(int32_t), count_drop);
    nx_ui_state_write_drop(fresh_dslot, &dthird, sizeof dthird);
    assert(drop_counter == 2);
    nx_ui_state_write_drop(fresh_dslot, &dsecond, sizeof dsecond);
    assert(drop_counter == 3);
    assert(nx_ui_state_slot_with_drop(root, 4, sizeof(int32_t), count_drop) == dslot);

    /* -- replace composition (9B.1a; non-Copy non-enum in 9B.1d) ---------
     * Generated code reads the old value into a separate temporary, then
     * writes the new value. The old value must survive the write. For a
     * supported non-Copy payload, ownership of the old allocation moves to
     * the temporary/result rather than being cloned.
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

    /* -- legacy handler + hook thunk (storage only) -------------------- */
    nx_ui_thunk thunk;
    thunk.fn = 0x1234u;
    thunk.env = NULL;
    thunk.env_size = 0;
    uint64_t handler = nx_ui_handler_new(thunk);
    assert(handler != 0);
    nx_ui_hook(root, NX_UI_HOOK_MOUNT, thunk);
    nx_ui_hook(root, NX_UI_HOOK_UPDATE, thunk);
    nx_ui_hook(root, NX_UI_HOOK_UNMOUNT, thunk);
    test_erased_hooks(root);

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
