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

static int32_t dependency_read_i32(uint64_t state) {
    int32_t out = 0;
    /* C has no separate get_clone entry point: get_clone uses this same
     * size-checked read before its type-specific clone/assignment step. */
    nx_ui_state_read(state, &out, sizeof out);
    return out;
}

static void dependency_read_env(void *opaque) {
    uint64_t state = *(const uint64_t *)opaque;
    (void)dependency_read_i32(state);
}

static void dependency_hook_read(void *opaque) {
    dependency_read_env(opaque);
}

static void dependency_handler_read(void *opaque, void *event, size_t event_size) {
    (void)event;
    (void)event_size;
    dependency_read_env(opaque);
}

static void test_dirty_marking_smoke(void) {
    uint64_t base = nx_ui_context_root();
    uint64_t owner = nx_ui_context_child(base, 70, nx_ui_key_none());
    uint64_t reader_a = nx_ui_context_child(base, 71, nx_ui_key_none());
    uint64_t reader_b = nx_ui_context_child(base, 72, nx_ui_key_none());
    uint64_t state = nx_ui_state_slot(owner, 700, sizeof(int32_t));
    int32_t initial = 10;
    size_t before = nx_ui_dirty_count();

    /* Internal slot initialization can run within a component render and is
     * not a user write or a dirty trigger. */
    nx_ui_render_begin(owner);
    assert(nx_ui_state_is_fresh(state));
    nx_ui_state_initialize(state, &initial, sizeof initial);
    nx_ui_render_commit(owner);
    assert(!nx_ui_dirty_is_dirty(owner));
    assert(nx_ui_dirty_count() == before);

    nx_ui_render_begin(reader_a);
    assert(dependency_read_i32(state) == initial);
    nx_ui_render_commit(reader_a);
    nx_ui_render_begin(reader_b);
    assert(dependency_read_i32(state) == initial);
    nx_ui_render_commit(reader_b);
    assert(nx_ui_dependency_reader_count(state) == 2);

    /* Owner-only invalidation: committed readers are not directly dirtied. */
    nx_ui_state_write(state, &initial, sizeof initial); /* equal-value set */
    assert(nx_ui_dirty_is_dirty(owner));
    assert(!nx_ui_dirty_is_dirty(reader_a));
    assert(!nx_ui_dirty_is_dirty(reader_b));
    assert(nx_ui_dirty_count() == before + 1);

    nx_ui_state_write(state, &initial, sizeof initial);
    assert(nx_ui_dirty_count() == before + 1); /* owner deduplicates */
    assert(nx_ui_dirty_at(before) == owner);
    assert(nx_ui_dirty_at(before + 1) == 0);
    assert(nx_ui_dirty_take(owner));
    assert(nx_ui_dirty_count() == before);

    /* `replace` is an untracked old-value read followed by the same write
     * path, so it dirties only the slot owner even for an equal replacement. */
    int32_t previous = 0;
    int32_t replacement = initial;
    nx_ui_state_read_untracked(state, &previous, sizeof previous);
    assert(previous == initial);
    nx_ui_state_write(state, &replacement, sizeof replacement);
    assert(nx_ui_dirty_is_dirty(owner));
    assert(!nx_ui_dirty_is_dirty(reader_a));
    assert(!nx_ui_dirty_is_dirty(reader_b));
    assert(nx_ui_dirty_take(owner));

    /* Every successfully completed update dirties the slot owner. */
    assert(nx_ui_state_update(state, sizeof initial, increment, NULL) == 0);
    int32_t after_update = 0;
    nx_ui_state_read_untracked(state, &after_update, sizeof after_update);
    assert(after_update == initial + 1);
    assert(nx_ui_dirty_is_dirty(owner));
    assert(!nx_ui_dirty_is_dirty(reader_a));
    assert(!nx_ui_dirty_is_dirty(reader_b));
    assert(nx_ui_dirty_take(owner));

    /* Drop-aware set follows the same owner-only invalidation contract. */
    uint64_t drop_state = nx_ui_state_slot_with_drop(
        owner, 701, sizeof initial, count_drop);
    nx_ui_render_begin(owner);
    assert(nx_ui_state_is_fresh(drop_state));
    nx_ui_state_initialize(drop_state, &initial, sizeof initial);
    nx_ui_render_commit(owner);
    int drops_before = drop_counter;
    nx_ui_state_write_drop(drop_state, &replacement, sizeof replacement);
    assert(drop_counter == drops_before + 1);
    assert(nx_ui_dirty_is_dirty(owner));
    assert(!nx_ui_dirty_is_dirty(reader_a));
    assert(!nx_ui_dirty_is_dirty(reader_b));

    uint64_t second_owner = nx_ui_context_child(base, 73, nx_ui_key_none());
    uint64_t second_state = nx_ui_state_slot(second_owner, 702, sizeof initial);
    nx_ui_state_write(second_state, &replacement, sizeof replacement);
    assert(nx_ui_dirty_count() == before + 2);
    assert(nx_ui_dirty_at(before) == owner);
    assert(nx_ui_dirty_at(before + 1) == second_owner);
    assert(nx_ui_dirty_take(owner));
    assert(!nx_ui_dirty_is_dirty(owner));
    assert(nx_ui_dirty_is_dirty(second_owner));
    assert(nx_ui_dirty_count() == before + 1);
    assert(nx_ui_dirty_at(before) == second_owner);

    assert(dependency_read_i32(state) == after_update);
    assert(!nx_ui_dirty_is_dirty(owner)); /* reads do not dirty the owner */
    assert(nx_ui_dirty_count() == before + 1);
    assert(nx_ui_dirty_take(second_owner));
    assert(nx_ui_dirty_count() == before);
}

/* Consume every pending owner so a schedule scenario starts from the
 * empty pending set (STATE_MODEL §5.1 draining, driven by tests). */
static void schedule_drain_dirty(void) {
    while (nx_ui_dirty_count() > 0) {
        (void)nx_ui_dirty_take(nx_ui_dirty_at(0));
    }
}

/* 9B.3c-1: re-render schedule computation (STATE_MODEL §5, §11) — pure
 * logic over the dirty set, the reader index, and the context tree. */
static void test_schedule_computation(void) {
    uint64_t base = nx_ui_context_root();
    int32_t value = 1;
    uint64_t sched[8];
    size_t n;

    /* Minimal tree navigation added by 9B.3c-1. */
    assert(nx_ui_context_is_valid(base));
    assert(!nx_ui_context_is_valid(0));
    assert(!nx_ui_context_is_valid(UINT64_MAX));
    assert(nx_ui_context_parent(base) == 0);
    assert(nx_ui_context_depth(base) == 0);

    /* A — empty dirty set: no writes, no schedule.  Earlier tests may
     * leave pending owners behind, so start from a drained set. */
    schedule_drain_dirty();
    assert(nx_ui_schedule_compute(NULL, 0) == 0);

    /* B + H — single dirty owner; repeated writes coalesce into one
     * schedule entry and recomputation is deterministic. */
    uint64_t owner_a = nx_ui_context_child(base, 801, nx_ui_key_none());
    uint64_t state_a = nx_ui_state_slot(owner_a, 800, sizeof(int32_t));
    assert(nx_ui_context_parent(owner_a) == base);
    assert(nx_ui_context_depth(owner_a) == 1);
    nx_ui_state_write(state_a, &value, sizeof value);
    assert(nx_ui_dirty_is_dirty(owner_a));
    n = nx_ui_schedule_compute(sched, 8);
    assert(n == 1);
    assert(sched[0] == owner_a);
    assert(nx_ui_schedule_compute(NULL, 0) == 1); /* size-query form */
    nx_ui_state_write(state_a, &value, sizeof value); /* same frame */
    assert(nx_ui_dirty_count() == 1);
    n = nx_ui_schedule_compute(sched, 8);
    assert(n == 1);
    assert(sched[0] == owner_a);
    (void)nx_ui_dirty_take(owner_a);

    /* C — parent reconciliation: parent owns X, child reads a *different*
     * slot Y of a clean owner; writing X schedules only the parent (the
     * child re-renders through the parent's reconciliation). */
    uint64_t parent_c = nx_ui_context_child(base, 802, nx_ui_key_none());
    uint64_t child_c = nx_ui_context_child(parent_c, 1, nx_ui_key_none());
    uint64_t x_c = nx_ui_state_slot(parent_c, 801, sizeof(int32_t));
    uint64_t y_c = nx_ui_state_slot(base, 802, sizeof(int32_t));
    nx_ui_render_begin(child_c);
    (void)dependency_read_i32(y_c); /* committed read edge child -> Y */
    nx_ui_render_commit(child_c);
    assert(nx_ui_dependency_reader_count(y_c) == 1);
    nx_ui_state_write(x_c, &value, sizeof value); /* dirties parent_c */
    n = nx_ui_schedule_compute(sched, 8);
    assert(n == 1);
    assert(sched[0] == parent_c);
    (void)nx_ui_dirty_take(parent_c);

    /* D — reader not covered by parent reconciliation: siblings A (owner)
     * and B (reader of X) — B is not in A's subtree, so the reader index
     * targets it directly. */
    uint64_t owner_d = nx_ui_context_child(base, 803, nx_ui_key_none());
    uint64_t reader_d = nx_ui_context_child(base, 804, nx_ui_key_none());
    uint64_t x_d = nx_ui_state_slot(owner_d, 803, sizeof(int32_t));
    nx_ui_render_begin(reader_d);
    (void)dependency_read_i32(x_d);
    nx_ui_render_commit(reader_d);
    assert(nx_ui_dependency_has_reader(x_d, reader_d));
    nx_ui_state_write(x_d, &value, sizeof value);
    n = nx_ui_schedule_compute(sched, 8);
    assert(n == 2);
    assert(sched[0] == owner_d); /* same depth: creation order */
    assert(sched[1] == reader_d);
    (void)nx_ui_dirty_take(owner_d);

    /* E — reader covered by parent reconciliation: B reads X and is a
     * descendant of owner A — A's entry covers B, no separate entry. */
    uint64_t owner_e = nx_ui_context_child(base, 805, nx_ui_key_none());
    uint64_t reader_e = nx_ui_context_child(owner_e, 1, nx_ui_key_none());
    uint64_t x_e = nx_ui_state_slot(owner_e, 804, sizeof(int32_t));
    assert(nx_ui_context_depth(reader_e) == 2);
    nx_ui_render_begin(reader_e);
    (void)dependency_read_i32(x_e);
    nx_ui_render_commit(reader_e);
    nx_ui_state_write(x_e, &value, sizeof value);
    n = nx_ui_schedule_compute(sched, 8);
    assert(n == 1);
    assert(sched[0] == owner_e);
    (void)nx_ui_dirty_take(owner_e);

    /* F — child dirty, parent clean: the dirty child schedules itself;
     * the clean parent does not re-render (§5.2 reconciles dirty
     * components and their descendants; UI_LANGUAGE §6.6 re-renders the
     * owner only). */
    uint64_t parent_f = nx_ui_context_child(base, 806, nx_ui_key_none());
    uint64_t child_f = nx_ui_context_child(parent_f, 1, nx_ui_key_none());
    uint64_t x_f = nx_ui_state_slot(child_f, 805, sizeof(int32_t));
    nx_ui_state_write(x_f, &value, sizeof value);
    assert(nx_ui_dirty_is_dirty(child_f));
    assert(!nx_ui_dirty_is_dirty(parent_f));
    n = nx_ui_schedule_compute(sched, 8);
    assert(n == 1);
    assert(sched[0] == child_f);
    (void)nx_ui_dirty_take(child_f);

    /* G — both dirty: parent before child in the schedule even though the
     * child was written first (tree order, not insertion order). */
    uint64_t parent_g = nx_ui_context_child(base, 807, nx_ui_key_none());
    uint64_t child_g = nx_ui_context_child(parent_g, 1, nx_ui_key_none());
    uint64_t x_g = nx_ui_state_slot(parent_g, 806, sizeof(int32_t));
    uint64_t y_g = nx_ui_state_slot(child_g, 807, sizeof(int32_t));
    nx_ui_state_write(y_g, &value, sizeof value); /* child first */
    nx_ui_state_write(x_g, &value, sizeof value);
    assert(nx_ui_dirty_count() == 2);
    assert(nx_ui_dirty_at(0) == child_g); /* insertion order: child first */
    assert(nx_ui_dirty_is_dirty(parent_g));
    n = nx_ui_schedule_compute(sched, 8);
    assert(n == 2);
    assert(sched[0] == parent_g); /* depth 1 before depth 2 */
    assert(sched[1] == child_g);
    (void)nx_ui_dirty_take(parent_g);
    (void)nx_ui_dirty_take(child_g);

    /* I — multiple readers of one slot, all outside the owner's subtree. */
    uint64_t owner_i = nx_ui_context_child(base, 808, nx_ui_key_none());
    uint64_t reader_i1 = nx_ui_context_child(base, 809, nx_ui_key_none());
    uint64_t reader_i2 = nx_ui_context_child(base, 810, nx_ui_key_none());
    uint64_t x_i = nx_ui_state_slot(owner_i, 808, sizeof(int32_t));
    nx_ui_render_begin(reader_i1);
    (void)dependency_read_i32(x_i);
    nx_ui_render_commit(reader_i1);
    nx_ui_render_begin(reader_i2);
    (void)dependency_read_i32(x_i);
    nx_ui_render_commit(reader_i2);
    assert(nx_ui_dependency_reader_count(x_i) == 2);
    nx_ui_state_write(x_i, &value, sizeof value);
    n = nx_ui_schedule_compute(sched, 8);
    assert(n == 3);
    assert(sched[0] == owner_i);
    assert(sched[1] == reader_i1);
    assert(sched[2] == reader_i2);
    (void)nx_ui_dirty_take(owner_i);

    /* J — reader edge removed by a branch change: the second render
     * commits without reading X, so the reverse edge is gone and the
     * reader is no longer scheduled. */
    uint64_t owner_j = nx_ui_context_child(base, 811, nx_ui_key_none());
    uint64_t reader_j = nx_ui_context_child(base, 812, nx_ui_key_none());
    uint64_t x_j = nx_ui_state_slot(owner_j, 809, sizeof(int32_t));
    nx_ui_render_begin(reader_j);
    (void)dependency_read_i32(x_j);
    nx_ui_render_commit(reader_j);
    assert(nx_ui_dependency_reader_count(x_j) == 1);
    nx_ui_render_begin(reader_j); /* branch not taken: no read */
    nx_ui_render_commit(reader_j);
    assert(nx_ui_dependency_reader_count(x_j) == 0);
    nx_ui_state_write(x_j, &value, sizeof value);
    n = nx_ui_schedule_compute(sched, 8);
    assert(n == 1);
    assert(sched[0] == owner_j);
    (void)nx_ui_dirty_take(owner_j);

    /* Compute is pure: it never drained or grew the pending set. */
    assert(nx_ui_dirty_count() == 0);
    assert(nx_ui_schedule_compute(NULL, 0) == 0);
}

static void test_dependency_tracking(void) {
    uint64_t base = nx_ui_context_root();
    uint64_t basic = nx_ui_context_child(base, 20, nx_ui_key_none());
    uint64_t shared_a = nx_ui_context_child(base, 21, nx_ui_key_none());
    uint64_t shared_b = nx_ui_context_child(base, 22, nx_ui_key_none());
    uint64_t x = nx_ui_state_slot(basic, 100, sizeof(int32_t));
    uint64_t y = nx_ui_state_slot(basic, 101, sizeof(int32_t));
    int32_t initial_x = 4;
    int32_t initial_y = 9;
    int32_t out = 0;
    nx_ui_state_write(x, &initial_x, sizeof initial_x);
    nx_ui_state_write(y, &initial_y, sizeof initial_y);

    /* Non-render reads do not create edges. */
    assert(dependency_read_i32(x) == 4);
    assert(nx_ui_dependency_reader_count(x) == 0);

    /* Actual handler and hook adapters are also non-render contexts. */
    nx_ui_hook_set_erased(shared_a, NX_UI_HOOK_MOUNT, dependency_hook_read,
                          NULL, &x, sizeof x);
    nx_ui_hook_invoke(shared_a, NX_UI_HOOK_MOUNT);
    nx_ui_hook_clear(shared_a, NX_UI_HOOK_MOUNT);
    uint64_t dependency_handler = nx_ui_handler_new_erased(
        dependency_handler_read, NULL, &x, sizeof x);
    nx_ui_handler_call(dependency_handler, NULL, 0);
    nx_ui_handler_drop(dependency_handler);
    assert(nx_ui_dependency_reader_count(x) == 0);

    /* get, get_clone's read path, and with all record whole-slot reads. */
    nx_ui_render_begin(basic);
    assert(dependency_read_i32(x) == 4);
    assert(dependency_read_i32(x) == 4); /* duplicate get_clone edge */
    assert(nx_ui_state_with(x, sizeof out, with_add_one, NULL, &out) == 0);
    assert(out == 5);
    assert(dependency_read_i32(y) == 9);
    assert(nx_ui_dependency_read_count(basic) == 0); /* temporary only */
    nx_ui_render_commit(basic);
    assert(nx_ui_dependency_read_count(basic) == 2);
    assert(nx_ui_dependency_has_read(basic, x));
    assert(nx_ui_dependency_has_read(basic, y));
    assert(nx_ui_dependency_has_reader(x, basic));
    assert(nx_ui_dependency_has_reader(y, basic));

    /* Multiple components observing one slot extend its reverse set. */
    nx_ui_render_begin(shared_a);
    assert(dependency_read_i32(x) == 4);
    nx_ui_render_commit(shared_a);
    nx_ui_render_begin(shared_b);
    assert(nx_ui_state_with(x, sizeof out, with_add_one, NULL, &out) == 0);
    nx_ui_render_commit(shared_b);
    assert(nx_ui_dependency_reader_count(x) == 3);
    assert(nx_ui_dependency_has_reader(x, basic));
    assert(nx_ui_dependency_has_reader(x, shared_a));
    assert(nx_ui_dependency_has_reader(x, shared_b));

    /* A successful render with only y recorded replaces the old {x,y} set. */
    nx_ui_render_begin(basic);
    assert(dependency_read_i32(y) == 9);
    nx_ui_render_commit(basic);
    assert(!nx_ui_dependency_has_read(basic, x));
    assert(!nx_ui_dependency_has_reader(x, basic));
    assert(nx_ui_dependency_has_read(basic, y));
    assert(nx_ui_dependency_reader_count(x) == 2); /* other readers remain */

    /* Abort preserves the last successful {y} set despite reading x. */
    nx_ui_render_begin(basic);
    assert(dependency_read_i32(x) == 4);
    nx_ui_render_abort(basic);
    assert(!nx_ui_dependency_has_read(basic, x));
    assert(nx_ui_dependency_has_read(basic, y));
    assert(!nx_ui_dependency_has_reader(x, basic));
    assert(nx_ui_dependency_has_reader(y, basic));

    /* Nested renders attribute reads to the innermost component context. */
    uint64_t parent = nx_ui_context_child(base, 23, nx_ui_key_none());
    uint64_t nested = nx_ui_context_child(parent, 24, nx_ui_key_none());
    uint64_t parent_state = nx_ui_state_slot(parent, 102, sizeof(int32_t));
    uint64_t nested_state = nx_ui_state_slot(nested, 103, sizeof(int32_t));
    int32_t parent_initial = 12;
    int32_t nested_initial = 13;
    nx_ui_state_write(parent_state, &parent_initial, sizeof parent_initial);
    nx_ui_state_write(nested_state, &nested_initial, sizeof nested_initial);
    nx_ui_render_begin(parent);
    assert(dependency_read_i32(parent_state) == 12);
    nx_ui_render_begin(nested);
    assert(dependency_read_i32(nested_state) == 13);
    nx_ui_render_commit(nested);
    assert(nx_ui_dependency_has_read(nested, nested_state));
    assert(!nx_ui_dependency_has_read(parent, nested_state));
    assert(nx_ui_dependency_has_reader(nested_state, nested));
    assert(!nx_ui_dependency_has_reader(nested_state, parent));
    nx_ui_render_commit(parent);
    assert(nx_ui_dependency_has_read(parent, parent_state));
    assert(!nx_ui_dependency_has_read(parent, nested_state));

    /* Replace's old-value ownership copy is not a §4 dependency read. */
    uint64_t replace_ctx = nx_ui_context_child(base, 25, nx_ui_key_none());
    uint64_t replace_state = nx_ui_state_slot(replace_ctx, 104, sizeof(int32_t));
    int32_t replace_initial = 20;
    int32_t replacement = 21;
    nx_ui_state_write(replace_state, &replace_initial, sizeof replace_initial);
    nx_ui_render_begin(replace_ctx);
    nx_ui_state_read_untracked(replace_state, &out, sizeof out);
    nx_ui_render_commit(replace_ctx);
    nx_ui_state_write(replace_state, &replacement, sizeof replacement);
    assert(nx_ui_dependency_read_count(replace_ctx) == 0);
    assert(nx_ui_dependency_reader_count(replace_state) == 0);

    /* Graph-only cleanup hooks remove dead forward and reverse references. */
    nx_ui_dependency_remove_component(shared_a);
    assert(nx_ui_dependency_read_count(shared_a) == 0);
    assert(!nx_ui_dependency_has_reader(x, shared_a));
    assert(nx_ui_dependency_has_reader(x, shared_b));
    nx_ui_dependency_remove_state(y);
    assert(!nx_ui_dependency_has_read(basic, y));
    assert(nx_ui_dependency_reader_count(y) == 0);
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
    if (argc == 2 && strcmp(argv[1], "--write-during-render") == 0) {
        uint64_t ctx = nx_ui_context_root();
        uint64_t state = nx_ui_state_slot(ctx, 92, sizeof(int32_t));
        int32_t initial = 1;
        nx_ui_render_begin(ctx);
        assert(nx_ui_state_is_fresh(state));
        nx_ui_state_initialize(state, &initial, sizeof initial);
        nx_ui_state_write(state, &initial, sizeof initial);
        return 0;
    }
    if (argc == 2 && strcmp(argv[1], "--drop-write-during-render") == 0) {
        uint64_t ctx = nx_ui_context_root();
        uint64_t state = nx_ui_state_slot_with_drop(
            ctx, 93, sizeof(int32_t), count_drop);
        int32_t initial = 1;
        nx_ui_render_begin(ctx);
        assert(nx_ui_state_is_fresh(state));
        nx_ui_state_initialize(state, &initial, sizeof initial);
        nx_ui_state_write_drop(state, &initial, sizeof initial);
        return 0;
    }
    if (argc == 2 && strcmp(argv[1], "--update-during-render") == 0) {
        uint64_t ctx = nx_ui_context_root();
        uint64_t state = nx_ui_state_slot(ctx, 94, sizeof(int32_t));
        int32_t initial = 1;
        nx_ui_render_begin(ctx);
        assert(nx_ui_state_is_fresh(state));
        nx_ui_state_initialize(state, &initial, sizeof initial);
        (void)nx_ui_state_update(state, sizeof initial, increment, NULL);
        return 0;
    }
    /* -- initially empty dirty-set query API (9B.3b Step 1) ------------ */
    assert(nx_ui_dirty_count() == 0);
    assert(!nx_ui_dirty_is_dirty(1));
    assert(nx_ui_dirty_at(0) == 0);
    assert(!nx_ui_dirty_take(1));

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

    /* -- render dependency collection (STATE_MODEL §4) ------------------ */
    test_dependency_tracking();

    /* -- 9B.3b: successful state writes dirty only their owner ----------- */
    test_dirty_marking_smoke();

    /* -- 9B.3c-1: re-render schedule computation (STATE_MODEL §5) -------- */
    test_schedule_computation();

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
