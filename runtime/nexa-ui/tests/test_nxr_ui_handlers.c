/*
 * C ABI test for the erased handler table (ADR-0020 Option C, STATE_MODEL
 * §14.1).
 *
 * Compiled and executed by `tests/handler_abi_smoke.rs` with the same warning
 * profile as generated code (-Wall -Wextra -Werror) and under
 * AddressSanitizer + LeakSanitizer, because the two behaviours the design-b
 * report requires proven are memory behaviours:
 *
 *   1. the runtime owns the closure environment (heap copy), so a
 *      `&stack_local` environment still works after the render frame returns
 *      — the design-b §4.1 dangling-env bug, fixed at the runtime level;
 *   2. a stale handle (after replace/drop) is *detected*: panic + abort, with
 *      the adapter never invoked — not undefined behaviour (design-b §5.3).
 *
 * The happy-path scenarios run in `main` and print `HANDLER_ABI_OK`.  The
 * contract-violation scenarios abort by design, so each runs in its own
 * process via a `--mode` flag and is asserted by the Rust harness.
 */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "nxr_ui.h"

/* -- shared fixtures ------------------------------------------------------ */

#define MAX_ENVS 16

/* Copy-only environment: the generated shape for a capture-less or Copy
 * capture list. */
typedef struct {
    int32_t id;
    int32_t a;
    int32_t b;
} pair_env;

/* Non-Copy environment mimicked in C: an owned heap string, exactly the shape
 * generated code produces for a `String` capture (`nx_str { ptr, len }`)
 * plus the owning pointer.  As in generated code, ownership of the pointee
 * moves into the runtime with the environment bytes, so the source block may
 * be freed after `nx_ui_handler_new_erased` and the runtime copy stays valid.
 * It must be released exactly once by the environment drop glue. */
typedef struct {
    size_t len;
    char *heap;
} owned_env;

static int adapter_calls;
static int last_id;
static int32_t last_a;
static int32_t last_b;
static int32_t last_event;
static size_t last_event_size;

static int env_drops[MAX_ENVS];
static int total_env_drops;

static void note_drop(int32_t id) {
    if (id >= 0 && id < MAX_ENVS) {
        env_drops[id] += 1;
    }
    total_env_drops += 1;
}

static void pair_adapter(void *env, void *event_ptr, size_t event_size) {
    const pair_env *e = env;
    assert(env != NULL);
    assert(event_ptr != NULL);
    adapter_calls += 1;
    last_id = e->id;
    last_a = e->a;
    last_b = e->b;
    last_event = *(const int32_t *)event_ptr;
    last_event_size = event_size;
}

static void pair_drop(void *env) {
    const pair_env *e = env;
    assert(e != NULL);
    note_drop(e->id);
}

static void owned_adapter(void *env, void *event_ptr, size_t event_size) {
    const owned_env *e = env;
    assert(env != NULL);
    assert(e->heap != NULL);
    assert(e->len == strlen("captured"));
    assert(memcmp(e->heap, "captured", e->len) == 0);
    adapter_calls += 1;
    last_event = *(const int32_t *)event_ptr;
    last_event_size = event_size;
}

static void owned_drop(void *env) {
    owned_env *e = env;
    assert(e != NULL);
    assert(e->heap != NULL);
    nx_free(e->heap);
    e->heap = NULL;
    e->len = 0;
    total_env_drops += 1;
}

static uint64_t new_pair(int32_t id, int32_t a, int32_t b) {
    pair_env env;
    env.id = id;
    env.a = a;
    env.b = b;
    return nx_ui_handler_new_erased(pair_adapter, pair_drop, &env, sizeof env);
}

static uint64_t new_owned(const char *text) {
    owned_env src;
    src.len = strlen(text);
    src.heap = nx_alloc(src.len);
    memcpy(src.heap, text, src.len);
    uint64_t h = nx_ui_handler_new_erased(owned_adapter, owned_drop, &src,
                                          sizeof src);
    /* Ownership of the pointee moved into the runtime with the environment
     * bytes; a moved-from source must not free it.  The source block itself
     * (a stack local here, a heap block below) is irrelevant to the copy. */
    return h;
}

/* -- reentrant replacement (design-b §5.2/§5.3) --------------------------- */

static uint64_t reentrant_old;
static uint64_t reentrant_new;
static int reentrant_replaced;

static void reentrant_adapter(void *env, void *event_ptr, size_t event_size) {
    const pair_env *e = env;
    assert(e != NULL);
    assert(event_size == sizeof(int32_t));
    adapter_calls += 1;
    last_id = e->id;
    last_event = *(const int32_t *)event_ptr;
    /* Replace the committed handler from inside its own call.  The runtime's
     * temporary retain keeps this environment alive until we return.  Only
     * the first invocation replaces (the replacement's adapter is the same
     * function, and `reentrant_old` is stale after the first replacement). */
    if (!reentrant_replaced) {
        nx_ui_handler_replace(reentrant_old, reentrant_new);
        reentrant_replaced = 1;
    }
}

static void reentrant_drop(void *env) {
    const pair_env *e = env;
    assert(e != NULL);
    note_drop(e->id);
}

static uint64_t new_reentrant(int32_t id) {
    pair_env env;
    env.id = id;
    env.a = id;
    env.b = id;
    return nx_ui_handler_new_erased(reentrant_adapter, reentrant_drop, &env,
                                    sizeof env);
}

/* -- stale-event drop glue (§14.1 stale rejection) ------------------------ */

static int event_drop_calls;

static void event_drop(void *env) {
    owned_env *e = env;
    assert(e != NULL);
    event_drop_calls += 1;
    if (e->heap != NULL) {
        nx_free(e->heap);
        e->heap = NULL;
    }
    /* stderr is unbuffered, so this survives the abort. */
    fprintf(stderr, "EVENT_DROPPED\n");
    fflush(stderr);
}

static void never_adapter(void *env, void *event_ptr, size_t event_size) {
    (void)env;
    (void)event_ptr;
    (void)event_size;
    fprintf(stderr, "ADAPTER_INVOKED\n");
    fflush(stderr);
}

/* -- happy path ----------------------------------------------------------- */

/* Creates a handler whose environment is a *stack local* of this frame, so
 * the environment pointer dangles as soon as it returns.  The runtime must
 * have copied it (design-b §4.1). */
static uint64_t create_with_stack_env(int32_t id) {
    pair_env local;
    local.id = id;
    local.a = 11;
    local.b = 22;
    uint64_t h = nx_ui_handler_new_erased(pair_adapter, pair_drop, &local,
                                          sizeof local);
    /* Scribble over the frame: a runtime that stored `&local` would now read
     * the wrong bytes (and ASan would flag it). */
    memset(&local, 0x5A, sizeof local);
    return h;
}

static void happy_path(void) {
    /* A. create + call + drop with a Copy-shaped env. */
    uint64_t h = new_pair(0, 7, 9);
    assert(h != 0);
    nx_ui_href href = nx_ui_href_unpack(h);
    assert(href.idx != 0);
    assert(href.gen != 0);
    /* The handle is the packed pair (§14.1) and round-trips. */
    assert(nx_ui_href_pack(href) == h);

    int32_t event = 5;
    adapter_calls = 0;
    nx_ui_handler_call(h, &event, sizeof event);
    assert(adapter_calls == 1);
    assert(last_id == 0);
    assert(last_a == 7 && last_b == 9);
    assert(last_event == 5);
    assert(last_event_size == sizeof event);
    /* Calls are repeatable (requirement 2). */
    event = 6;
    nx_ui_handler_call(h, &event, sizeof event);
    assert(adapter_calls == 2);
    assert(last_event == 6);

    assert(total_env_drops == 0);
    nx_ui_handler_drop(h);
    assert(total_env_drops == 1);
    assert(env_drops[0] == 1);

    /* Dangling-env fix: the environment was a dead stack frame by the time
     * `call` ran, and the runtime-owned copy still holds the exact bytes. */
    total_env_drops = 0;
    uint64_t stacked = create_with_stack_env(1);
    adapter_calls = 0;
    event = 1;
    nx_ui_handler_call(stacked, &event, sizeof event);
    assert(adapter_calls == 1);
    assert(last_id == 1);
    assert(last_a == 11 && last_b == 22);
    nx_ui_handler_drop(stacked);
    assert(env_drops[1] == 1);

    /* Non-Copy env: the source block is freed after `new`; the runtime copy
     * (including the moved pointee) stays valid until final drop. */
    total_env_drops = 0;
    owned_env *src = nx_alloc(sizeof *src);
    src->len = strlen("captured");
    src->heap = nx_alloc(src->len);
    memcpy(src->heap, "captured", src->len);
    uint64_t owned = nx_ui_handler_new_erased(owned_adapter, owned_drop, src,
                                              sizeof *src);
    nx_free(src); /* source block gone; the runtime owns its own copy */
    adapter_calls = 0;
    event = 3;
    nx_ui_handler_call(owned, &event, sizeof event);
    assert(adapter_calls == 1);
    assert(last_event == 3);
    assert(last_event_size == sizeof event);
    nx_ui_handler_drop(owned);
    assert(total_env_drops == 1); /* drop glue ran exactly once */

    /* Capture-less environment (NULL + size 0) is allowed; NULL drop glue too. */
    uint64_t bare = nx_ui_handler_new_erased(pair_adapter, NULL, NULL, 0);
    adapter_calls = 0;
    /* `pair_adapter` asserts env != NULL, so use it only through a call that
     * does not run the adapter: drop instead. */
    assert(bare != 0);
    nx_ui_handler_drop(bare);
    assert(adapter_calls == 0);

    /* B. handle lifecycle: retain/drop reference counting. */
    total_env_drops = 0;
    uint64_t life = new_pair(2, 0, 0);
    uint64_t clone = nx_ui_handler_retain(life);
    assert(clone == life); /* retain returns the same handle, 0 allocations */
    nx_ui_handler_call(life, &event, sizeof event);
    nx_ui_handler_drop(life);
    assert(total_env_drops == 0); /* one reference still outstanding */
    nx_ui_handler_call(clone, &event, sizeof event); /* clone still valid */
    nx_ui_handler_drop(clone);
    assert(total_env_drops == 1);
    assert(env_drops[2] == 1);

    /* C. replace: the old committed reference is released, the new one is
     * transferred, outstanding clones of the old survive. */
    total_env_drops = 0;
    uint64_t a = new_pair(3, 1, 1);
    uint64_t b = new_pair(4, 2, 2);
    uint64_t a_clone = nx_ui_handler_retain(a);
    nx_ui_handler_replace(a, b);
    assert(env_drops[3] == 0); /* the surviving clone keeps A's env alive */
    adapter_calls = 0;
    nx_ui_handler_call(a_clone, &event, sizeof event);
    assert(adapter_calls == 1 && last_id == 3);
    adapter_calls = 0;
    nx_ui_handler_call(b, &event, sizeof event);
    assert(adapter_calls == 1 && last_id == 4);
    nx_ui_handler_drop(a_clone);
    assert(env_drops[3] == 1); /* released exactly once, at final release */
    nx_ui_handler_drop(b);
    assert(env_drops[4] == 1);
    assert(total_env_drops == 2);

    /* replace(h, h) is a no-op: it must not release the committed reference. */
    total_env_drops = 0;
    uint64_t same = new_pair(5, 0, 0);
    nx_ui_handler_replace(same, same);
    adapter_calls = 0;
    nx_ui_handler_call(same, &event, sizeof event);
    assert(adapter_calls == 1);
    nx_ui_handler_drop(same);
    assert(env_drops[5] == 1);
    assert(total_env_drops == 1);

    /* D. generation counter: a reclaimed slot is reused with a fresh
     * generation, so handles never collide and a new handle for the same slot
     * is valid while the old one stays stale. */
    uint64_t previous = 0;
    uint32_t previous_gen = 0;
    uint32_t previous_idx = 0;
    for (int i = 0; i < 1000; i++) {
        uint64_t h_i = new_pair(6, i, i);
        nx_ui_href r = nx_ui_href_unpack(h_i);
        assert(h_i != 0);
        assert(r.gen != 0);
        if (i > 0) {
            assert(h_i != previous);
            /* Create + drop returns the slot to the free list (LIFO), so each
             * round reuses the same slot at the next generation. */
            assert(r.idx == previous_idx);
            assert(r.gen == previous_gen + 1);
        }
        previous = h_i;
        previous_gen = r.gen;
        previous_idx = r.idx;
        int32_t ev = i;
        nx_ui_handler_call(h_i, &ev, sizeof ev);
        assert(last_event == i);
        nx_ui_handler_drop(h_i);
    }
    /* The stale handle from the first round never becomes valid again. */
    (void)previous;

    /* E. reentrant replacement from inside the adapter: safe. */
    total_env_drops = 0;
    reentrant_old = new_reentrant(7);
    reentrant_new = new_reentrant(8);
    reentrant_replaced = 0;
    adapter_calls = 0;
    event = 21;
    nx_ui_handler_call(reentrant_old, &event, sizeof event);
    assert(adapter_calls == 1);
    assert(reentrant_replaced == 1);
    assert(last_event == 21);
    /* The old entry's committed reference was released during the call, but
     * the temporary retain kept the env alive; at call return it is freed
     * exactly once. */
    assert(env_drops[7] == 1);
    assert(env_drops[8] == 0);
    /* The replacement is live and callable. */
    adapter_calls = 0;
    nx_ui_handler_call(reentrant_new, &event, sizeof event);
    assert(adapter_calls == 1 && last_id == 8);
    nx_ui_handler_drop(reentrant_new);
    assert(env_drops[8] == 1);
    assert(total_env_drops == 2);

    /* F. the legacy thunk API is untouched and still parallel. */
    nx_ui_thunk thunk;
    thunk.fn = (uint64_t)(uintptr_t)pair_adapter;
    thunk.env = NULL;
    thunk.env_size = 0;
    uint64_t legacy = nx_ui_handler_new(thunk);
    assert(legacy != 0);
    assert(nx_ui_href_unpack(legacy).gen == 0); /* a bare 1-based index */

    printf("HANDLER_ABI_OK\n");
    fflush(stdout);
}

/* -- contract-violation modes (each aborts; asserted by the Rust harness) - */

int main(int argc, char **argv) {
    const char *mode = argc == 2 ? argv[1] : NULL;
    int32_t event = 1;

    if (mode == NULL) {
        happy_path();
        return 0;
    }

    if (strcmp(mode, "--stale-call") == 0) {
        uint64_t h = new_pair(0, 1, 2);
        nx_ui_handler_drop(h);
        nx_ui_handler_call(h, &event, sizeof event); /* stale */
        return 0;
    }
    if (strcmp(mode, "--stale-call-after-replace") == 0) {
        uint64_t a = new_pair(0, 1, 2);
        uint64_t b = new_pair(1, 3, 4);
        nx_ui_handler_replace(a, b);
        nx_ui_handler_call(a, &event, sizeof event); /* stale */
        return 0;
    }
    if (strcmp(mode, "--stale-retain") == 0) {
        uint64_t h = new_pair(0, 1, 2);
        nx_ui_handler_drop(h);
        (void)nx_ui_handler_retain(h); /* stale */
        return 0;
    }
    if (strcmp(mode, "--stale-drop") == 0) {
        uint64_t h = new_pair(0, 1, 2);
        nx_ui_handler_drop(h);
        nx_ui_handler_drop(h); /* double release */
        return 0;
    }
    if (strcmp(mode, "--stale-replace-old") == 0) {
        uint64_t a = new_pair(0, 1, 2);
        uint64_t b = new_pair(1, 3, 4);
        uint64_t c = new_pair(2, 5, 6);
        nx_ui_handler_replace(a, b);
        nx_ui_handler_replace(a, c); /* `a` is stale */
        return 0;
    }
    if (strcmp(mode, "--stale-replace-new") == 0) {
        uint64_t a = new_pair(0, 1, 2);
        uint64_t b = new_pair(1, 3, 4);
        uint64_t c = new_pair(2, 5, 6);
        nx_ui_handler_drop(b);
        nx_ui_handler_replace(a, b); /* `b` is stale */
        (void)c;
        return 0;
    }
    if (strcmp(mode, "--null-handle") == 0) {
        nx_ui_handler_call(0, &event, sizeof event);
        return 0;
    }
    if (strcmp(mode, "--bad-handle") == 0) {
        /* Never-allocated index: also a stale/invalid handle. */
        nx_ui_handler_call(((uint64_t)1 << 32) | 9999u, &event, sizeof event);
        return 0;
    }
    if (strcmp(mode, "--stale-call-with-drop") == 0) {
        /* §14.1: on stale rejection the runtime owns the event payload and
         * must run its drop glue before panicking — and must not run the
         * adapter. */
        uint64_t h = nx_ui_handler_new_erased(never_adapter, NULL, NULL, 0);
        nx_ui_handler_drop(h);
        owned_env ev;
        ev.len = strlen("event");
        ev.heap = nx_alloc(ev.len);
        memcpy(ev.heap, "event", ev.len);
        nx_ui_handler_call_with_drop(h, &ev, sizeof ev, event_drop);
        return 0;
    }
    if (strcmp(mode, "--stale-after-reentrant") == 0) {
        /* Reentrant replace during a call is safe; the *old* handle is stale
         * afterwards, and calling it then aborts. */
        reentrant_old = new_reentrant(7);
        reentrant_new = new_reentrant(8);
        nx_ui_handler_call(reentrant_old, &event, sizeof event);
        fprintf(stderr, "REENTRANT_OK\n");
        fflush(stderr);
        nx_ui_handler_call(reentrant_old, &event, sizeof event);
        return 0;
    }
    if (strcmp(mode, "--reentrant-return") == 0) {
        /* The reentrant replacement itself must not abort or leak. */
        reentrant_old = new_reentrant(7);
        reentrant_new = new_reentrant(8);
        nx_ui_handler_call(reentrant_old, &event, sizeof event);
        fprintf(stderr, "REENTRANT_OK\n");
        fflush(stderr);
        nx_ui_handler_drop(reentrant_new);
        return 0;
    }
    if (strcmp(mode, "--null-adapter") == 0) {
        (void)nx_ui_handler_new_erased(NULL, NULL, NULL, 0);
        return 0;
    }
    if (strcmp(mode, "--null-env") == 0) {
        (void)nx_ui_handler_new_erased(pair_adapter, NULL, NULL,
                                       sizeof(pair_env));
        return 0;
    }

    fprintf(stderr, "unknown mode: %s\n", mode);
    return 2;
}
