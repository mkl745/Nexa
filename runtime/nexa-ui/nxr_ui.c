/*
 * Nexa UI runtime (nxr-ui) implementation — Phase 09, minimal tree-only
 * semantics. See nxr_ui.h for scope and conventions.
 *
 * Design notes:
 *  - Per-arena, 1-based index handles; no deallocation (the tree lives for
 *    the process, matching this session's "tree is the observable output"
 *    goal; reclamation belongs to 9B/9C).
 *  - Element `kind` strings and `nx_str` property values are BORROWED: they
 *    point at static literals or caller-owned buffers in generated code and
 *    must outlive the tree (true for this session's tests; owned prop
 *    copies are 9C/9D work).
 *  - Legacy handler/hook thunks are stored without invocation. Erased
 *    lifecycle hooks can be invoked through their explicit ABI; the actual
 *    component lifecycle loop remains future 9B.4 work.
 */
#ifndef NXR_UI_EMBEDDED
#include "nxr_ui.h"
#endif

/* -- timer futures (13C-pending-future, ADR-0055; impl-1) ---------------- */

/* Monotonic clock in milliseconds. Unix-likes use CLOCK_MONOTONIC (POSIX
 * clock_gettime, feature-test macro visible via nxr-core.h); Windows falls
 * back to ISO C11 timespec_get(TIME_UTC) (wall-clock; documented fallback,
 * never used on Linux). */
#if defined(_WIN32)
static uint64_t nx_ui_monotonic_ms(void) {
    struct timespec ts;
    timespec_get(&ts, TIME_UTC);
    return (uint64_t)ts.tv_sec * 1000ull + (uint64_t)ts.tv_nsec / 1000000ull;
}
#else
static uint64_t nx_ui_monotonic_ms(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) {
        timespec_get(&ts, TIME_UTC);
    }
    return (uint64_t)ts.tv_sec * 1000ull + (uint64_t)ts.tv_nsec / 1000000ull;
}
#endif

typedef struct {
    uint64_t deadline_ms; /* CLOCK_MONOTONIC domain */
    uint64_t out_dummy;   /* `out` target: the unit payload read by the await */
} nx_ui_timer_frame;

/* Create an ARMED timer frame for `delay_ms`. The caller (generated C) owns
 * the returned frame; its drop glue calls nx_ui_timer_drop and frees it. */
void nx_ui_timer_frame_create(uint64_t delay_ms, void **frame_out, void **out_out) {
    nx_ui_timer_frame *f = (nx_ui_timer_frame *)nx_alloc(sizeof *f);
    if (f == NULL) {
        nx_panic_cstr("timer frame allocation failed", "<nxr-ui>", 0);
    }
    f->deadline_ms = nx_ui_monotonic_ms() + delay_ms;
    f->out_dummy = 0;
    *frame_out = (void *)f;
    *out_out = (void *)&f->out_dummy;
}

/* Poll the timer: READY once the monotonic deadline passed, PENDING until
 * then; a cancelled awaiting parent sees READY immediately. */
int nx_ui_timer_poll(void *env, bool cancelled) {
    const nx_ui_timer_frame *t = (const nx_ui_timer_frame *)env;
    if (env == NULL || cancelled) {
        return NX_UI_TASK_READY;
    }
    return nx_ui_monotonic_ms() >= t->deadline_ms ? NX_UI_TASK_READY : NX_UI_TASK_PENDING;
}

/* Nothing is owned: no children, no payload, no registration. The caller's
 * drop glue performs the free. */
void nx_ui_timer_drop(void *env) {
    (void)env;
}

/* -- arenas --------------------------------------------------------------- */

typedef struct {
    const char *kind;
    uint64_t ctx;
    uint64_t owner_ctx;   /* component render ctx active at build, or ctx */
    bool is_render_owner; /* true iff built inside render_begin/commit */
    uint64_t parent;      /* parent node handle (0 if root or detached) */
    bool alive;           /* false once detached and freed */
    uint32_t pins;        /* composed-env pins (9B.6a Q2); see nx_ui_node_pin */
    nx_ui_prop *props;
    size_t nprops;
    uint64_t *children;
    size_t nchildren;
} nx_ui_node_rec;

typedef struct {
    uint64_t parent;
    uint64_t slot;
    uint64_t key;
} nx_ui_ctx_rec;

/* A small insertion-ordered set used for committed reads, reverse readers,
 * and temporary render reads.  IDs are arena handles, never pointers into a
 * reallocating arena. */
typedef struct {
    uint64_t *items;
    size_t len;
    size_t cap;
} nx_ui_id_set;

typedef struct {
    uint64_t ctx;
    uint64_t ordinal;
    uint8_t *bytes;
    size_t size;
    bool fresh;
    bool initialized;
    nx_ui_drop_fn drop_fn;
    /* Reverse index: component instance ids observing this slot.  The
     * committed per-component read sets are the source of truth; this array
     * is maintained as their derived index. */
    nx_ui_id_set readers;
    /* Number of active shared `with` borrows on this slot.  Reads and nested
     * `with` calls are allowed; writes while this is nonzero are rejected. */
    size_t with_depth;
    bool updating;
    bool dropping;
    bool destroyed;
    /* 9B.5: 0 for a live instance's slot; nonzero for a slot retired to the
     * draining task scope with that id (kept alive, writes not dirty). */
    uint64_t retired_scope;
} nx_ui_state_rec;

typedef struct {
    nx_ui_component_id ctx;
    nx_ui_id_set reads;
} nx_ui_read_rec;

typedef struct {
    nx_ui_component_id ctx;
    nx_ui_id_set reads;
} nx_ui_render_frame;

typedef struct {
    nx_ui_thunk thunk;
} nx_ui_handler_rec;

/* One entry of the erased-handler table (ADR-0020 Option C, STATE_MODEL
 * §14.1).  `env` is a runtime-owned heap copy of the generated closure
 * environment, which is what makes the representation escaping-safe. */
typedef struct {
    nx_ui_erased_call call; /* per-closure adapter; NULL when dead or async */
    nx_ui_erased_drop drop; /* env drop glue, or NULL (no owned fields) */
    nx_ui_async_spawn_adapter async_spawn; /* ADR-0056 async entry; NULL for sync slots */
    void *env;              /* heap-owned environment copy, or NULL */
    size_t env_size;
    uint32_t gen;  /* advances at final release; never wraps */
    size_t refs;   /* non-atomic: UI-executor-confined (§14.1) */
    bool live;
} nx_ui_hslot;

typedef struct {
    uint64_t ctx;
    int kind;
    nx_ui_thunk thunk;
} nx_ui_hook_rec;

/* One owned lifecycle-hook closure. `refs` includes the registry's current
 * slot reference plus any temporary invocation references; this lets a
 * reentrant set/clear detach the slot without freeing the env under the
 * adapter. */
typedef struct {
    nx_ui_hook_adapter adapter;
    nx_ui_erased_drop drop;
    void *env;
    size_t env_size;
    size_t refs;
} nx_ui_hook_closure;

typedef struct {
    uint64_t ctx;
    int kind;
    nx_ui_hook_closure *closure;
} nx_ui_erased_hook_rec;

/* Owned per-component render closure (same temporary-retain pattern as
 * `nx_ui_hook_closure` so reentrant replacement/unregister is safe). */
typedef struct {
    nx_ui_render_fn render_fn;
    nx_ui_erased_drop drop;
    void *env;
    size_t env_size;
    size_t refs;
} nx_ui_render_closure;

typedef struct {
    nx_ui_component_id ctx;
    nx_ui_render_closure *closure;
} nx_ui_comp_rec;

typedef struct {
    nx_ui_component_id ctx;
    uint64_t node;
} nx_ui_comp_node_rec;

static struct {
    nx_ui_node_rec *items;
    size_t len;
    size_t cap;
} nxui_nodes;

static struct {
    nx_ui_ctx_rec *items;
    size_t len;
    size_t cap;
} nxui_ctxs;

static struct {
    nx_ui_state_rec *items;
    size_t len;
    size_t cap;
} nxui_states;

/* Committed per-component read sets (the source of truth) and the active
 * nested-render stack.  Both live in the same process-global UI arena as the
 * existing context and state arenas. */
static struct {
    nx_ui_read_rec *items;
    size_t len;
    size_t cap;
} nxui_reads;

static struct {
    nx_ui_render_frame *items;
    size_t len;
    size_t cap;
} nxui_render_stack;

/* Pending owner contexts, deduplicated until a future scheduler takes them
 * at render-attempt start (STATE_MODEL §5.1). */
static nx_ui_id_set nxui_dirty;

static struct {
    nx_ui_handler_rec *items;
    size_t len;
    size_t cap;
} nxui_handlers;

/* Erased-handler table.  `items` holds `len` slots; dead slots are tracked in
 * `free_idx` (0-based) and reused, with `gen` already advanced, so a stale
 * handle can never match.  Growth is amortized capacity doubling. */
static struct {
    nx_ui_hslot *items;
    size_t len;
    size_t cap;
    size_t *free_idx;
    size_t nfree;
    size_t free_cap;
} nxui_hslots;

/* Legacy thunk table; kept separate so the old ABI remains unchanged. */
static struct {
    nx_ui_hook_rec *items;
    size_t len;
    size_t cap;
} nxui_hooks;

/* Current erased hook slots, keyed by (ctx, kind). Empty slots remain in the
 * arena after clear and may later receive another closure. */
static struct {
    nx_ui_erased_hook_rec *items;
    size_t len;
    size_t cap;
} nxui_erased_hooks;

/* Per-component render registry, subtree-root bindings, and committed tree
 * root used by `nx_ui_schedule_execute` (9B.3c-2). */
static struct {
    nx_ui_comp_rec *items;
    size_t len;
    size_t cap;
} nxui_comps;

static struct {
    nx_ui_comp_node_rec *items;
    size_t len;
    size_t cap;
} nxui_comp_nodes;

static nx_ui_component_id nxui_tree_root_ctx;
static uint64_t nxui_tree_root_node;
static bool nxui_executing;
static bool nxui_trace_active;
static nx_ui_id_set nxui_commit_trace;

static void *nxui_grow(void *items, size_t *cap, size_t len, size_t elem) {
    if (len < *cap) {
        return items;
    }
    size_t next = (*cap == 0) ? 8 : (*cap * 2);
    void *p = nx_realloc(items, next * elem);
    *cap = next;
    return p;
}

static bool nxui_id_set_contains(const nx_ui_id_set *set, uint64_t value) {
    for (size_t i = 0; i < set->len; i++) {
        if (set->items[i] == value) {
            return true;
        }
    }
    return false;
}

static void nxui_id_set_add(nx_ui_id_set *set, uint64_t value) {
    if (nxui_id_set_contains(set, value)) {
        return;
    }
    set->items = nxui_grow(set->items, &set->cap, set->len, sizeof(*set->items));
    set->items[set->len++] = value;
}

static void nxui_id_set_remove(nx_ui_id_set *set, uint64_t value) {
    for (size_t i = 0; i < set->len; i++) {
        if (set->items[i] != value) {
            continue;
        }
        if (i + 1 < set->len) {
            memmove(&set->items[i], &set->items[i + 1],
                    (set->len - i - 1) * sizeof(*set->items));
        }
        set->len--;
        return;
    }
}

static void nxui_dirty_mark(nx_ui_component_id ctx) {
    nxui_id_set_add(&nxui_dirty, ctx);
}

static void nxui_id_set_free(nx_ui_id_set *set) {
    nx_free(set->items);
    set->items = NULL;
    set->len = 0;
    set->cap = 0;
}

static uint64_t nxui_nonzero(uint64_t k) {
    return k == 0 ? 1u : k;
}

/* -- context -------------------------------------------------------------- */

uint64_t nx_ui_context_root(void) {
    nxui_ctxs.items = nxui_grow(nxui_ctxs.items, &nxui_ctxs.cap, nxui_ctxs.len,
                                sizeof(nx_ui_ctx_rec));
    nx_ui_ctx_rec *rec = &nxui_ctxs.items[nxui_ctxs.len++];
    rec->parent = 0;
    rec->slot = 0;
    rec->key = 0;
    return (uint64_t)nxui_ctxs.len; /* 1-based */
}

uint64_t nx_ui_context_child(uint64_t ctx, uint64_t slot, uint64_t key) {
    /* Intern `(parent, slot, key)` so repeated renders of the same component
     * resolve to the same instance identity (UI_LANGUAGE §4.6 / §9.3.2),
     * matching the Rust mirror's path-equality `Context`. */
    for (size_t i = 0; i < nxui_ctxs.len; i++) {
        const nx_ui_ctx_rec *existing = &nxui_ctxs.items[i];
        if (existing->parent == ctx && existing->slot == slot &&
            existing->key == key) {
            return (uint64_t)(i + 1);
        }
    }
    nxui_ctxs.items = nxui_grow(nxui_ctxs.items, &nxui_ctxs.cap, nxui_ctxs.len,
                                sizeof(nx_ui_ctx_rec));
    nx_ui_ctx_rec *rec = &nxui_ctxs.items[nxui_ctxs.len++];
    rec->parent = ctx;
    rec->slot = slot;
    rec->key = key;
    return (uint64_t)nxui_ctxs.len;
}

uint64_t nx_ui_context_keyed(uint64_t ctx, uint64_t key) {
    return nx_ui_context_child(ctx, 0, key);
}

/* -- context tree navigation (STATE_MODEL §5 / 9B.3c-1) ------------------ */

bool nx_ui_context_is_valid(uint64_t ctx) {
    return ctx != 0 && ctx <= nxui_ctxs.len;
}

uint64_t nx_ui_context_parent(uint64_t ctx) {
    if (!nx_ui_context_is_valid(ctx)) {
        return 0;
    }
    return nxui_ctxs.items[ctx - 1].parent;
}

size_t nx_ui_context_depth(uint64_t ctx) {
    if (!nx_ui_context_is_valid(ctx)) {
        return 0;
    }
    size_t depth = 0;
    uint64_t cur = nxui_ctxs.items[ctx - 1].parent;
    while (nx_ui_context_is_valid(cur)) {
        depth++;
        cur = nxui_ctxs.items[cur - 1].parent;
    }
    return depth;
}

/* -- keys ----------------------------------------------------------------- */

uint64_t nx_ui_key_none(void) {
    return 0;
}

uint64_t nx_ui_key_index(uint64_t index) {
    /* Distinct from 0 (`none`) and order-preserving for small indices. */
    return nxui_nonzero((index + 1) * 2654435761u);
}

uint64_t nx_ui_key_from_i64(int64_t value) {
    uint64_t h = 1469598103934665603ull;
    h ^= (uint64_t)value;
    h *= 1099511628211ull;
    return nxui_nonzero(h);
}

uint64_t nx_ui_key_from_str(nx_str value) {
    uint64_t h = 1469598103934665603ull;
    for (size_t i = 0; i < value.len; i++) {
        h ^= (uint64_t)value.ptr[i];
        h *= 1099511628211ull;
    }
    return nxui_nonzero(h);
}

/* -- elements ------------------------------------------------------------- */

uint64_t nx_ui_element(uint64_t ctx, const char *kind, size_t nprops,
                       const nx_ui_prop *props) {
    nxui_nodes.items = nxui_grow(nxui_nodes.items, &nxui_nodes.cap,
                                 nxui_nodes.len, sizeof(nx_ui_node_rec));
    nx_ui_node_rec *rec = &nxui_nodes.items[nxui_nodes.len++];
    uint64_t node_handle = (uint64_t)nxui_nodes.len;
    rec->kind = kind;
    rec->ctx = ctx;
    if (nxui_render_stack.len > 0) {
        rec->owner_ctx = nxui_render_stack.items[nxui_render_stack.len - 1].ctx;
        rec->is_render_owner = true;
    } else {
        rec->owner_ctx = ctx;
        rec->is_render_owner = false;
    }
    rec->parent = 0;
    rec->alive = true;
    rec->pins = 0;
    rec->nprops = nprops;
    rec->props = NULL;
    rec->children = NULL;
    rec->nchildren = 0;

    if (nprops > 0) {
        rec->props = nx_alloc(nprops * sizeof(nx_ui_prop));
        for (size_t i = 0; i < nprops; i++) {
            rec->props[i] = props[i];
            if (props[i].kind == NX_UIV_HANDLER &&
                nx_ui_href_unpack(props[i].v.handle).gen != 0) {
                /* Generated code passes a borrowed Handler<E> whose local is
                 * dropped at element-block exit.  Retain one reference for
                 * the node; legacy thunk handles (gen == 0) are untouched. */
                (void)nx_ui_handler_retain(props[i].v.handle);
            }
            if (props[i].kind == NX_UIV_NODES &&
                props[i].name != NULL &&
                strcmp(props[i].name, "children") == 0) {
                if (props[i].v.nodes.len > 0 && props[i].v.nodes.ptr != NULL) {
                    rec->nchildren = props[i].v.nodes.len;
                    rec->children =
                        nx_alloc(rec->nchildren * sizeof(uint64_t));
                    memcpy(rec->children, props[i].v.nodes.ptr,
                           rec->nchildren * sizeof(uint64_t));
                    for (size_t c = 0; c < rec->nchildren; c++) {
                        uint64_t child = rec->children[c];
                        if (child != 0 && child <= nxui_nodes.len &&
                            nxui_nodes.items[child - 1].alive) {
                            nxui_nodes.items[child - 1].parent = node_handle;
                        }
                    }
                }
            }
        }
    }
    return node_handle;
}

/* -- state ---------------------------------------------------------------- */

static uint64_t nxui_state_slot_register(uint64_t ctx, uint64_t ordinal,
                                         size_t size, nx_ui_drop_fn drop_fn) {
    for (size_t i = 0; i < nxui_states.len; i++) {
        nx_ui_state_rec *rec = &nxui_states.items[i];
        if (!rec->destroyed && rec->retired_scope == 0 && rec->ctx == ctx &&
            rec->ordinal == ordinal) {
            if (rec->size != size) {
                nx_panic_cstr("ui state slot re-created with a different size",
                              "<nxr-ui>", 0);
            }
            if (rec->drop_fn != drop_fn) {
                nx_panic_cstr("ui state slot re-created with a different drop callback",
                              "<nxr-ui>", 0);
            }
            return (uint64_t)(i + 1);
        }
    }
    nxui_states.items = nxui_grow(nxui_states.items, &nxui_states.cap,
                                  nxui_states.len, sizeof(nx_ui_state_rec));
    nx_ui_state_rec *rec = &nxui_states.items[nxui_states.len++];
    rec->ctx = ctx;
    rec->ordinal = ordinal;
    rec->size = size;
    rec->bytes = size == 0 ? NULL : nx_alloc(size);
    if (size > 0) {
        memset(rec->bytes, 0, size);
    }
    rec->fresh = true;
    rec->initialized = false;
    rec->drop_fn = drop_fn;
    rec->readers.items = NULL;
    rec->readers.len = 0;
    rec->readers.cap = 0;
    rec->with_depth = 0;
    rec->updating = false;
    rec->dropping = false;
    rec->destroyed = false;
    rec->retired_scope = 0;
    return (uint64_t)nxui_states.len;
}

uint64_t nx_ui_state_slot(uint64_t ctx, uint64_t ordinal, size_t size) {
    return nxui_state_slot_register(ctx, ordinal, size, NULL);
}

uint64_t nx_ui_state_slot_with_drop(uint64_t ctx, uint64_t ordinal,
                                    size_t size, nx_ui_drop_fn drop_fn) {
    if (drop_fn == NULL) {
        nx_panic_cstr("ui state drop callback must not be null",
                      "<nxr-ui>", 0);
    }
    return nxui_state_slot_register(ctx, ordinal, size, drop_fn);
}

static nx_ui_state_rec *nxui_state_try(uint64_t state) {
    if (state == 0 || state > nxui_states.len) {
        return NULL;
    }
    nx_ui_state_rec *rec = &nxui_states.items[state - 1];
    if (rec->destroyed) {
        return NULL;
    }
    return rec;
}

static nx_ui_state_rec *nxui_state(uint64_t state) {
    nx_ui_state_rec *rec = nxui_state_try(state);
    if (rec == NULL) {
        nx_panic_cstr("invalid ui state handle", "<nxr-ui>", 0);
    }
    return rec;
}

bool nx_ui_state_is_fresh(uint64_t state) {
    nx_ui_state_rec *rec = nxui_state(state);
    bool was = rec->fresh;
    rec->fresh = false;
    return was;
}

static void nxui_check_access(const nx_ui_state_rec *rec) {
    if (rec->dropping) {
        nx_panic_cstr("reentrant ui state access during drop", "<nxr-ui>", 0);
    }
    if (rec->updating) {
        nx_panic_cstr("reentrant ui state access during update", "<nxr-ui>", 0);
    }
}

static void nxui_check_write_allowed(void) {
    if (nxui_render_stack.len > 0) {
        nx_panic_cstr("state written during render", "<nxr-ui>", 0);
    }
}

/* Record into the innermost active render only.  Committed maps are not
 * touched here, so aborting a render cannot leak a partial dependency. */
static void nxui_record_read(uint64_t state) {
    if (nxui_render_stack.len == 0) {
        return;
    }
    nx_ui_render_frame *frame = &nxui_render_stack.items[nxui_render_stack.len - 1];
    nxui_id_set_add(&frame->reads, state);
}

static void nxui_state_read_impl(uint64_t state, void *out, size_t size, bool track) {
    nx_ui_state_rec *rec = nxui_state(state);
    nxui_check_access(rec);
    if (rec->size != size) {
        nx_panic_cstr("ui state read with mismatched size", "<nxr-ui>", 0);
    }
    if (size > 0) {
        memcpy(out, rec->bytes, size);
    }
    if (track) {
        nxui_record_read(state);
    }
}

void nx_ui_state_read(uint64_t state, void *out, size_t size) {
    nxui_state_read_impl(state, out, size, true);
}

void nx_ui_state_read_untracked(uint64_t state, void *out, size_t size) {
    nxui_state_read_impl(state, out, size, false);
}

void nx_ui_state_initialize(uint64_t state, const void *value, size_t size) {
    nx_ui_state_rec *rec = nxui_state(state);
    nxui_check_access(rec);
    if (rec->size != size) {
        nx_panic_cstr("ui state initialize with mismatched size", "<nxr-ui>", 0);
    }
    if (rec->fresh) {
        nx_panic_cstr("ui state initialize without a fresh-slot check",
                      "<nxr-ui>", 0);
    }
    if (rec->initialized) {
        nx_panic_cstr("ui state slot initialized more than once", "<nxr-ui>", 0);
    }
    if (size > 0) {
        memcpy(rec->bytes, value, size);
    }
    rec->initialized = true;
}

void nx_ui_state_write(uint64_t state, const void *value, size_t size) {
    nx_ui_state_rec *rec = nxui_state(state);
    nxui_check_access(rec);
    if (rec->size != size) {
        nx_panic_cstr("ui state write with mismatched size", "<nxr-ui>", 0);
    }
    if (rec->with_depth > 0) {
        /* STATE_MODEL §3.2 / UI_LANGUAGE §6.2: a with/update closure must
         * not mutate its receiver reentrantly.  Reads remain allowed. */
        nx_panic_cstr("reentrant ui state write during with", "<nxr-ui>", 0);
    }
    nxui_check_write_allowed();
    if (size > 0) {
        memcpy(rec->bytes, value, size);
    }
    rec->initialized = true;
    if (rec->retired_scope == 0) {
        nxui_dirty_mark(rec->ctx);
    }
}

void nx_ui_state_write_drop(uint64_t state, const void *value, size_t size) {
    nx_ui_state_rec *rec = nxui_state(state);
    nxui_check_access(rec);
    if (rec->size != size) {
        nx_panic_cstr("ui state drop-write with mismatched size", "<nxr-ui>", 0);
    }
    if (rec->with_depth > 0) {
        nx_panic_cstr("reentrant ui state write during with", "<nxr-ui>", 0);
    }
    nxui_check_write_allowed();
    if (rec->drop_fn == NULL) {
        nx_panic_cstr("ui state drop-write without registered drop callback",
                      "<nxr-ui>", 0);
    }
    if (rec->initialized) {
        nx_ui_drop_fn drop_fn = rec->drop_fn;
        rec->initialized = false;
        rec->dropping = true;
        drop_fn(rec->bytes);
        /* User drop code may allocate another slot, moving the state arena. */
        rec = nxui_state(state);
        rec->dropping = false;
    }
    if (size > 0) {
        memcpy(rec->bytes, value, size);
    }
    rec->initialized = true;
    if (rec->retired_scope == 0) {
        nxui_dirty_mark(rec->ctx);
    }
}

int64_t nx_ui_state_with(uint64_t state, size_t size,
                         nx_ui_with_adapter adapter,
                         void *env, void *out) {
    nx_ui_state_rec *rec = nxui_state_try(state);
    if (rec == NULL) {
        return 1;
    }
    nxui_check_access(rec);
    if (rec->size != size) {
        return 2;
    }
    if (adapter == NULL || out == NULL) {
        return 3;
    }

    /* `with` observes the whole slot, including for non-Copy payloads. */
    nxui_record_read(state);
    rec->with_depth++;
    /* The adapter runs inline and cannot retain either pointer.  Reacquire
     * the record afterwards: a closure may create another slot, growing the
     * state arena and invalidating the old record pointer (not the bytes). */
    adapter(env, rec->bytes, out);
    rec = nxui_state(state);
    rec->with_depth--;
    return 0;
}

/* -- render dependency graph ---------------------------------------------- */

static nx_ui_read_rec *nxui_read_find(nx_ui_component_id ctx) {
    for (size_t i = 0; i < nxui_reads.len; i++) {
        if (nxui_reads.items[i].ctx == ctx) {
            return &nxui_reads.items[i];
        }
    }
    return NULL;
}

static nx_ui_read_rec *nxui_read_ensure(nx_ui_component_id ctx) {
    nx_ui_read_rec *rec = nxui_read_find(ctx);
    if (rec != NULL) {
        return rec;
    }
    nxui_reads.items = nxui_grow(nxui_reads.items, &nxui_reads.cap,
                                 nxui_reads.len, sizeof(nx_ui_read_rec));
    nx_ui_read_rec *fresh = &nxui_reads.items[nxui_reads.len++];
    fresh->ctx = ctx;
    fresh->reads.items = NULL;
    fresh->reads.len = 0;
    fresh->reads.cap = 0;
    return fresh;
}

static void nxui_check_render_context(nx_ui_component_id ctx) {
    if (ctx == 0 || ctx > nxui_ctxs.len) {
        nx_panic_cstr("invalid ui render context", "<nxr-ui>", 0);
    }
}

void nx_ui_render_begin(nx_ui_component_id ctx) {
    nxui_check_render_context(ctx);
    for (size_t i = 0; i < nxui_render_stack.len; i++) {
        if (nxui_render_stack.items[i].ctx == ctx) {
            nx_panic_cstr("recursive ui render for the same component", "<nxr-ui>", 0);
        }
    }
    nxui_render_stack.items = nxui_grow(nxui_render_stack.items,
                                        &nxui_render_stack.cap,
                                        nxui_render_stack.len,
                                        sizeof(nx_ui_render_frame));
    nx_ui_render_frame *frame =
        &nxui_render_stack.items[nxui_render_stack.len++];
    frame->ctx = ctx;
    frame->reads.items = NULL;
    frame->reads.len = 0;
    frame->reads.cap = 0;
}

void nx_ui_render_commit(nx_ui_component_id ctx) {
    if (nxui_render_stack.len == 0 ||
        nxui_render_stack.items[nxui_render_stack.len - 1].ctx != ctx) {
        nx_panic_cstr("ui render commit without matching begin", "<nxr-ui>", 0);
    }
    const size_t frame_idx = nxui_render_stack.len - 1;
    nx_ui_read_rec *committed = nxui_read_ensure(ctx);
    nx_ui_id_set *next = &nxui_render_stack.items[frame_idx].reads;

    /* Remove only stale reverse edges.  Unchanged edges retain their existing
     * reader order; new edges are added below. */
    for (size_t i = 0; i < committed->reads.len; i++) {
        uint64_t old_state = committed->reads.items[i];
        if (nxui_id_set_contains(next, old_state)) {
            continue;
        }
        nx_ui_state_rec *state = nxui_state(old_state);
        nxui_id_set_remove(&state->readers, ctx);
    }

    /* Transfer ownership of the temporary set to the committed source of
     * truth.  The frame no longer owns these bytes. */
    nxui_id_set_free(&committed->reads);
    committed->reads = *next;
    next->items = NULL;
    next->len = 0;
    next->cap = 0;

    for (size_t i = 0; i < committed->reads.len; i++) {
        nx_ui_state_rec *state = nxui_state(committed->reads.items[i]);
        nxui_id_set_add(&state->readers, ctx);
    }
    if (nxui_trace_active) {
        /* Commit order is naturally post-order (children first, siblings in
         * source order); re-appending guarantees a parent follows children. */
        nxui_id_set_remove(&nxui_commit_trace, ctx);
        nxui_id_set_add(&nxui_commit_trace, ctx);
    }
    nxui_render_stack.len--;
}

void nx_ui_render_abort(nx_ui_component_id ctx) {
    if (nxui_render_stack.len == 0 ||
        nxui_render_stack.items[nxui_render_stack.len - 1].ctx != ctx) {
        nx_panic_cstr("ui render abort without matching begin", "<nxr-ui>", 0);
    }
    nx_ui_render_frame *frame =
        &nxui_render_stack.items[nxui_render_stack.len - 1];
    nxui_id_set_free(&frame->reads);
    nxui_render_stack.len--;
}

size_t nx_ui_dependency_read_count(nx_ui_component_id ctx) {
    nx_ui_read_rec *rec = nxui_read_find(ctx);
    return rec == NULL ? 0 : rec->reads.len;
}

bool nx_ui_dependency_has_read(nx_ui_component_id ctx, nx_ui_state_id state) {
    nx_ui_read_rec *rec = nxui_read_find(ctx);
    return rec != NULL && nxui_id_set_contains(&rec->reads, state);
}

size_t nx_ui_dependency_reader_count(nx_ui_state_id state) {
    return nxui_state(state)->readers.len;
}

bool nx_ui_dependency_has_reader(nx_ui_state_id state, nx_ui_component_id ctx) {
    return nxui_id_set_contains(&nxui_state(state)->readers, ctx);
}

size_t nx_ui_dirty_count(void) {
    return nxui_dirty.len;
}

bool nx_ui_dirty_is_dirty(nx_ui_component_id ctx) {
    return nxui_id_set_contains(&nxui_dirty, ctx);
}

nx_ui_component_id nx_ui_dirty_at(size_t index) {
    return index < nxui_dirty.len ? nxui_dirty.items[index] : 0;
}

bool nx_ui_dirty_take(nx_ui_component_id ctx) {
    if (!nxui_id_set_contains(&nxui_dirty, ctx)) {
        return false;
    }
    nxui_id_set_remove(&nxui_dirty, ctx);
    return true;
}

/* -- re-render schedule computation (STATE_MODEL §5 / 9B.3c-1) -----------
 *
 * Pure logic: snapshot the pending owner-dirty set, collect the committed
 * readers of slots owned by dirty owners (the §4.2 reader index), prune
 * readers already reached by parent reconciliation, and emit the remaining
 * entries in deterministic tree order.  No runtime state is mutated and no
 * render is attempted; execution belongs to 9B.3c-2. */

typedef struct {
    nx_ui_component_id ctx;
    size_t depth;
} nxui_sched_entry;

static int nxui_sched_cmp(const void *a, const void *b) {
    const nxui_sched_entry *lhs = (const nxui_sched_entry *)a;
    const nxui_sched_entry *rhs = (const nxui_sched_entry *)b;
    if (lhs->depth != rhs->depth) {
        return lhs->depth < rhs->depth ? -1 : 1;
    }
    if (lhs->ctx != rhs->ctx) {
        return lhs->ctx < rhs->ctx ? -1 : 1;
    }
    return 0;
}

size_t nx_ui_schedule_compute(nx_ui_component_id *out, size_t cap) {
    nx_ui_id_set relevant;
    nx_ui_id_set candidates;
    nxui_sched_entry *entries;
    size_t count = 0;

    memset(&relevant, 0, sizeof relevant);
    memset(&candidates, 0, sizeof candidates);

    /* Every pending dirty owner is scheduled (the set is already
     * deduplicated by 9B.3b; this reads a snapshot and does not drain). */
    for (size_t i = 0; i < nxui_dirty.len; i++) {
        nx_ui_component_id owner = nxui_dirty.items[i];
        if (nx_ui_context_is_valid(owner)) {
            nxui_id_set_add(&relevant, owner);
        }
    }

    /* Reader candidates: committed readers of slots whose owner is dirty.
     * Slots of clean owners did not change this frame. */
    for (size_t i = 0; i < nxui_states.len; i++) {
        const nx_ui_state_rec *state = &nxui_states.items[i];
        if (state->destroyed || !nxui_id_set_contains(&relevant, state->ctx)) {
            continue;
        }
        for (size_t r = 0; r < state->readers.len; r++) {
            nx_ui_component_id reader = state->readers.items[r];
            if (nx_ui_context_is_valid(reader)) {
                nxui_id_set_add(&candidates, reader);
            }
        }
    }
    for (size_t i = 0; i < candidates.len; i++) {
        nxui_id_set_add(&relevant, candidates.items[i]);
    }

    /* Entry selection: dirty owners always appear (§5.1 pending set);
     * a reader candidate appears only when parent reconciliation does not
     * already reach it, i.e. no proper ancestor is in the relevant set
     * (§4.2 targeting, §11 pruning). */
    entries = relevant.len > 0
                  ? (nxui_sched_entry *)nx_alloc(relevant.len *
                                                 sizeof(nxui_sched_entry))
                  : NULL;
    for (size_t i = 0; i < relevant.len; i++) {
        nx_ui_component_id ctx = relevant.items[i];
        if (!nxui_id_set_contains(&nxui_dirty, ctx)) {
            uint64_t ancestor = nx_ui_context_parent(ctx);
            bool covered = false;
            while (ancestor != 0) {
                if (nxui_id_set_contains(&relevant, ancestor)) {
                    covered = true;
                    break;
                }
                ancestor = nx_ui_context_parent(ancestor);
            }
            if (covered) {
                continue;
            }
        }
        entries[count].ctx = ctx;
        entries[count].depth = nx_ui_context_depth(ctx);
        count++;
    }

    /* Deterministic tree order: ascending depth puts every parent before
     * its descendants; ties break by context-arena creation index. */
    if (count > 1) {
        qsort(entries, count, sizeof(nxui_sched_entry), nxui_sched_cmp);
    }
    for (size_t i = 0; i < count && i < cap; i++) {
        if (out != NULL) {
            out[i] = entries[i].ctx;
        }
    }
    if (entries != NULL) {
        nx_free(entries);
    }
    nxui_id_set_free(&relevant);
    nxui_id_set_free(&candidates);
    return count;
}

/* -- re-render schedule execution (STATE_MODEL §5, §8, §11 / 9B.3c-2) ---- */

static nx_ui_comp_rec *nxui_comp_find(nx_ui_component_id ctx) {
    for (size_t i = 0; i < nxui_comps.len; i++) {
        if (nxui_comps.items[i].ctx == ctx) {
            return &nxui_comps.items[i];
        }
    }
    return NULL;
}

static nx_ui_comp_rec *nxui_comp_find_live(nx_ui_component_id ctx) {
    nx_ui_comp_rec *rec = nxui_comp_find(ctx);
    return (rec != NULL && rec->closure != NULL) ? rec : NULL;
}

static void nxui_render_closure_release(nx_ui_render_closure *closure) {
    if (closure == NULL) {
        return;
    }
    if (closure->refs == 0) {
        nx_panic_cstr("ui render closure reference count underflow",
                      "<nxr-ui>", 0);
    }
    closure->refs -= 1;
    if (closure->refs > 0) {
        return;
    }
    nx_ui_erased_drop drop = closure->drop;
    void *env = closure->env;
    closure->render_fn = NULL;
    closure->drop = NULL;
    closure->env = NULL;
    closure->env_size = 0;
    if (drop != NULL) {
        drop(env);
    }
    nx_free(env);
    nx_free(closure);
}

void nx_ui_component_register(nx_ui_component_id ctx,
                              nx_ui_render_fn render_fn,
                              nx_ui_erased_drop drop_fn,
                              const void *env, size_t env_size) {
    if (!nx_ui_context_is_valid(ctx)) {
        nx_panic_cstr("invalid ui component context", "<nxr-ui>", 0);
    }
    if (render_fn == NULL) {
        nx_panic_cstr("ui render function must not be null", "<nxr-ui>", 0);
    }
    if (env_size > 0 && env == NULL) {
        nx_panic_cstr("ui component register with null env and nonzero size",
                      "<nxr-ui>", 0);
    }
    nx_ui_render_closure *next = nx_alloc(sizeof(*next));
    next->render_fn = render_fn;
    next->drop = drop_fn;
    next->env = NULL;
    next->env_size = env_size;
    next->refs = 1;
    if (env_size > 0) {
        next->env = nx_alloc(env_size);
        memcpy(next->env, env, env_size);
    }
    nx_ui_comp_rec *rec = nxui_comp_find(ctx);
    if (rec == NULL) {
        nxui_comps.items = nxui_grow(nxui_comps.items, &nxui_comps.cap,
                                     nxui_comps.len, sizeof(nx_ui_comp_rec));
        rec = &nxui_comps.items[nxui_comps.len++];
        rec->ctx = ctx;
        rec->closure = next;
        return;
    }
    nx_ui_render_closure *old = rec->closure;
    rec->closure = next;
    nxui_render_closure_release(old);
}

void *nx_ui_component_env(nx_ui_component_id ctx) {
    nx_ui_comp_rec *rec = nxui_comp_find_live(ctx);
    return rec != NULL ? rec->closure->env : NULL;
}

void nx_ui_component_unregister(nx_ui_component_id ctx) {
    nx_ui_comp_rec *rec = nxui_comp_find(ctx);
    if (rec == NULL || rec->closure == NULL) {
        return;
    }
    nx_ui_render_closure *old = rec->closure;
    rec->closure = NULL;
    nxui_render_closure_release(old);
}

static bool nxui_node_alive(uint64_t node) {
    return node != 0 && node <= nxui_nodes.len &&
           nxui_nodes.items[node - 1].alive;
}

bool nx_ui_node_is_alive(uint64_t node) {
    return nxui_node_alive(node);
}

static bool nxui_has_state_or_hook(nx_ui_component_id ctx) {
    for (size_t i = 0; i < nxui_states.len; i++) {
        if (!nxui_states.items[i].destroyed &&
            nxui_states.items[i].ctx == ctx) {
            return true;
        }
    }
    for (size_t i = 0; i < nxui_erased_hooks.len; i++) {
        if (nxui_erased_hooks.items[i].ctx == ctx &&
            nxui_erased_hooks.items[i].closure != NULL) {
            return true;
        }
    }
    return false;
}

static bool nxui_is_component_ctx(nx_ui_component_id ctx) {
    if (ctx == 0) {
        return false;
    }
    if (ctx == nxui_tree_root_ctx) {
        return true;
    }
    if (nxui_comp_find_live(ctx) != NULL) {
        return true;
    }
    if (nxui_read_find(ctx) != NULL) {
        return true;
    }
    return nxui_has_state_or_hook(ctx);
}

static void nxui_comp_node_set(nx_ui_component_id ctx, uint64_t node) {
    if (ctx == 0 || node == 0) {
        return;
    }
    for (size_t i = 0; i < nxui_comp_nodes.len; i++) {
        if (nxui_comp_nodes.items[i].ctx == ctx) {
            nxui_comp_nodes.items[i].node = node;
            return;
        }
    }
    nxui_comp_nodes.items = nxui_grow(nxui_comp_nodes.items,
                                      &nxui_comp_nodes.cap,
                                      nxui_comp_nodes.len,
                                      sizeof(nx_ui_comp_node_rec));
    nx_ui_comp_node_rec *rec = &nxui_comp_nodes.items[nxui_comp_nodes.len++];
    rec->ctx = ctx;
    rec->node = node;
}

static void nxui_comp_node_remove(nx_ui_component_id ctx) {
    for (size_t i = 0; i < nxui_comp_nodes.len; i++) {
        if (nxui_comp_nodes.items[i].ctx != ctx) {
            continue;
        }
        if (i + 1 < nxui_comp_nodes.len) {
            memmove(&nxui_comp_nodes.items[i], &nxui_comp_nodes.items[i + 1],
                    (nxui_comp_nodes.len - i - 1) *
                        sizeof(nx_ui_comp_node_rec));
        }
        nxui_comp_nodes.len--;
        return;
    }
}

static uint64_t nxui_comp_node_get(nx_ui_component_id ctx) {
    for (size_t i = 0; i < nxui_comp_nodes.len; i++) {
        if (nxui_comp_nodes.items[i].ctx == ctx) {
            uint64_t n = nxui_comp_nodes.items[i].node;
            return nxui_node_alive(n) ? n : 0;
        }
    }
    return 0;
}

static bool nxui_is_proper_ancestor(nx_ui_component_id ancestor,
                                    nx_ui_component_id ctx) {
    if (ancestor == 0 || ctx == 0 || ancestor == ctx) {
        return false;
    }
    uint64_t cur = nx_ui_context_parent(ctx);
    while (cur != 0) {
        if (cur == ancestor) {
            return true;
        }
        cur = nx_ui_context_parent(cur);
    }
    return false;
}

/* A node is built by its owner's render, but a parent may pass it down as a
 * `take children` value (9B.6a Q2). Walking the child's subtree then meets a
 * node owned by the parent. That owner is a member of the walked subtree only
 * if it is the walk's entry, is unbound, or is bound to this very node. A
 * foreign owner is neither bound to the node nor listed as a member, so its
 * root binding and its mount state are left alone. */
static bool nxui_walk_owner_is_member(nx_ui_component_id owner, uint64_t node,
                                      nx_ui_component_id entry) {
    if (owner == entry) {
        return true;
    }
    uint64_t bound = nxui_comp_node_get(owner);
    return bound == 0 || bound == node || !nxui_node_alive(bound);
}

/* Walk a subtree pre-order, optionally refreshing parent links, collecting
 * all unique node handles, and collecting/binding component roots (without
 * letting a passed-down child element built by an ancestor overwrite that
 * ancestor's outermost root node). */
static void nxui_walk_subtree(uint64_t node, uint64_t expected_parent,
                              nx_ui_component_id root_ctx_override,
                              bool repair_parents, bool bind_comps,
                              nx_ui_id_set *active_stack,
                              nx_ui_id_set *out_nodes,
                              nx_ui_id_set *out_comps) {
    if (!nxui_node_alive(node)) {
        return;
    }
    if (out_nodes != NULL && nxui_id_set_contains(out_nodes, node)) {
        return;
    }
    if (out_nodes != NULL) {
        nxui_id_set_add(out_nodes, node);
    }
    nx_ui_node_rec *rec = &nxui_nodes.items[node - 1];
    if (repair_parents) {
        rec->parent = expected_parent;
    }
    bool pushed_override = false;
    bool pushed_owner = false;
    if (root_ctx_override != 0 &&
        !nxui_id_set_contains(active_stack, root_ctx_override)) {
        nxui_id_set_add(active_stack, root_ctx_override);
        pushed_override = true;
        if (out_comps != NULL) {
            nxui_id_set_add(out_comps, root_ctx_override);
        }
        if (bind_comps) {
            nxui_comp_node_set(root_ctx_override, node);
        }
    }
    uint64_t own = rec->owner_ctx;
    bool own_is_comp =
        own != 0 && (rec->is_render_owner || nxui_is_component_ctx(own));
    if (own_is_comp && !nxui_id_set_contains(active_stack, own) &&
        nxui_walk_owner_is_member(own, node, root_ctx_override)) {
        nxui_id_set_add(active_stack, own);
        pushed_owner = true;
        if (out_comps != NULL) {
            nxui_id_set_add(out_comps, own);
        }
        if (bind_comps) {
            nxui_comp_node_set(own, node);
        }
    }
    size_t nchildren = rec->nchildren;
    for (size_t i = 0; i < nchildren; i++) {
        uint64_t child = nxui_nodes.items[node - 1].children[i];
        nxui_walk_subtree(child, node, 0, repair_parents, bind_comps,
                          active_stack, out_nodes, out_comps);
    }
    if (pushed_owner) {
        nxui_id_set_remove(active_stack, own);
    }
    if (pushed_override) {
        nxui_id_set_remove(active_stack, root_ctx_override);
    }
}

void nx_ui_tree_set_root(nx_ui_component_id root_ctx, uint64_t root_node) {
    if (!nx_ui_context_is_valid(root_ctx)) {
        nx_panic_cstr("invalid ui root component context", "<nxr-ui>", 0);
    }
    if (!nxui_node_alive(root_node)) {
        nx_panic_cstr("invalid ui root node handle", "<nxr-ui>", 0);
    }
    nxui_tree_root_ctx = root_ctx;
    nxui_tree_root_node = root_node;
    nxui_comp_nodes.len = 0;

    nx_ui_id_set active;
    nx_ui_id_set visited;
    memset(&active, 0, sizeof active);
    memset(&visited, 0, sizeof visited);
    nxui_walk_subtree(root_node, 0, root_ctx, true, true, &active, &visited,
                      NULL);
    nxui_id_set_free(&active);
    nxui_id_set_free(&visited);
}

uint64_t nx_ui_tree_root(void) {
    return nxui_node_alive(nxui_tree_root_node) ? nxui_tree_root_node : 0;
}

static uint64_t nxui_find_node_by_ctx(uint64_t node, nx_ui_component_id target,
                                      nx_ui_id_set *visited) {
    if (!nxui_node_alive(node) || nxui_id_set_contains(visited, node)) {
        return 0;
    }
    nxui_id_set_add(visited, node);
    const nx_ui_node_rec *rec = &nxui_nodes.items[node - 1];
    if (rec->owner_ctx == target || rec->ctx == target) {
        return node;
    }
    for (size_t i = 0; i < rec->nchildren; i++) {
        uint64_t found =
            nxui_find_node_by_ctx(rec->children[i], target, visited);
        if (found != 0) {
            return found;
        }
    }
    return 0;
}

uint64_t nx_ui_node_for_component(nx_ui_component_id ctx) {
    if (ctx == 0) {
        return 0;
    }
    uint64_t bound = nxui_comp_node_get(ctx);
    if (bound != 0) {
        return bound;
    }
    if (ctx == nxui_tree_root_ctx && nxui_node_alive(nxui_tree_root_node)) {
        return nxui_tree_root_node;
    }
    if (nxui_node_alive(nxui_tree_root_node)) {
        nx_ui_id_set visited;
        memset(&visited, 0, sizeof visited);
        uint64_t found =
            nxui_find_node_by_ctx(nxui_tree_root_node, ctx, &visited);
        nxui_id_set_free(&visited);
        if (found != 0) {
            nxui_comp_node_set(ctx, found);
            return found;
        }
    }
    return 0;
}

bool nx_ui_tree_replace_node(uint64_t old_node, uint64_t new_node) {
    if (!nxui_node_alive(old_node) || !nxui_node_alive(new_node)) {
        return false;
    }
    if (old_node == new_node) {
        return true;
    }
    if (old_node == nxui_tree_root_node) {
        nxui_tree_root_node = new_node;
        nxui_nodes.items[new_node - 1].parent = 0;
        nxui_nodes.items[old_node - 1].parent = 0;
        return true;
    }
    uint64_t parent = nxui_nodes.items[old_node - 1].parent;
    if (!nxui_node_alive(parent)) {
        return false;
    }
    nx_ui_node_rec *prec = &nxui_nodes.items[parent - 1];
    for (size_t i = 0; i < prec->nchildren; i++) {
        if (prec->children[i] == old_node) {
            prec->children[i] = new_node;
            nxui_nodes.items[new_node - 1].parent = parent;
            nxui_nodes.items[old_node - 1].parent = 0;
            return true;
        }
    }
    return false;
}

typedef struct {
    uint64_t state_id;
    uint64_t ordinal;
} nxui_state_drop_entry;

static int nxui_state_drop_cmp(const void *a, const void *b) {
    const nxui_state_drop_entry *lhs = (const nxui_state_drop_entry *)a;
    const nxui_state_drop_entry *rhs = (const nxui_state_drop_entry *)b;
    /* Reverse declaration order: highest ordinal first. */
    if (lhs->ordinal != rhs->ordinal) {
        return lhs->ordinal > rhs->ordinal ? -1 : 1;
    }
    if (lhs->state_id != rhs->state_id) {
        return lhs->state_id > rhs->state_id ? -1 : 1;
    }
    return 0;
}

/* Destroys the slots of `ctx` whose retirement tag equals `tag` (0 = live
 * slots).  Retired slots of a draining earlier instance are untouched. */
static void nxui_state_destroy_tagged(nx_ui_component_id ctx, uint64_t tag) {
    size_t count = 0;
    for (size_t i = 0; i < nxui_states.len; i++) {
        if (!nxui_states.items[i].destroyed &&
            nxui_states.items[i].ctx == ctx &&
            nxui_states.items[i].retired_scope == tag) {
            count++;
        }
    }
    if (count == 0) {
        return;
    }
    nxui_state_drop_entry *entries =
        nx_alloc(count * sizeof(nxui_state_drop_entry));
    size_t pos = 0;
    for (size_t i = 0; i < nxui_states.len; i++) {
        if (!nxui_states.items[i].destroyed &&
            nxui_states.items[i].ctx == ctx &&
            nxui_states.items[i].retired_scope == tag) {
            entries[pos].state_id = (uint64_t)(i + 1);
            entries[pos].ordinal = nxui_states.items[i].ordinal;
            pos++;
        }
    }
    if (count > 1) {
        qsort(entries, count, sizeof(nxui_state_drop_entry),
              nxui_state_drop_cmp);
    }
    for (size_t i = 0; i < count; i++) {
        uint64_t state_id = entries[i].state_id;
        nx_ui_state_rec *rec = &nxui_states.items[state_id - 1];
        if (rec->destroyed) {
            continue;
        }
        if (rec->with_depth > 0 || rec->updating || rec->dropping) {
            nx_free(entries);
            nx_panic_cstr("cannot destroy ui state slot while active",
                          "<nxr-ui>", 0);
        }
        nx_ui_dependency_remove_state(state_id);
        rec = &nxui_states.items[state_id - 1];
        nx_ui_drop_fn drop_fn = rec->drop_fn;
        uint8_t *bytes = rec->bytes;
        bool was_init = rec->initialized;
        rec->initialized = false;
        rec->fresh = false;
        rec->dropping = true;
        rec->destroyed = true;
        rec->drop_fn = NULL;
        rec->bytes = NULL;
        rec->size = 0;
        if (was_init && drop_fn != NULL && bytes != NULL) {
            /* Destructor may allocate slots and move `nxui_states.items`. */
            drop_fn(bytes);
            rec = &nxui_states.items[state_id - 1];
        }
        rec->dropping = false;
        nx_free(bytes);
    }
    nx_free(entries);
}

/* -- spawned task scopes and the UI executor (ui::spawn; 9B.5) ----------- */

typedef struct {
    uint64_t id;              /* serial, never reused; 0 means no scope */
    nx_ui_component_id ctx;   /* owning component instance */
    bool cancelled;           /* cancellation requested: no further spawns */
    bool dead;                /* drained and finished; compacted later */
} nx_ui_scope_rec;

typedef struct {
    uint64_t scope;           /* owning scope id */
    nx_ui_task_poll_fn poll;  /* NULL once the task has completed */
    nx_ui_erased_drop drop;
    void *env;                /* runtime-owned copy of the future */
    size_t env_size;
} nx_ui_task_rec;

static struct {
    nx_ui_scope_rec *items;
    size_t len;
    size_t cap;
} nxui_scopes;

static struct {
    nx_ui_task_rec *items;
    size_t len;
    size_t cap;
} nxui_tasks;

static uint64_t nxui_scope_serial;
/* Scope of the task segment currently being polled; 0 outside a segment. */
static uint64_t nxui_current_scope;
static bool nxui_polling;
/* Instance whose on-unmount hook is running; spawns from it are no-ops. */
static nx_ui_component_id nxui_unmounting_ctx;

#define NXUI_NO_INDEX ((size_t)-1)

static size_t nxui_scope_index(uint64_t id) {
    for (size_t i = 0; i < nxui_scopes.len; i++) {
        if (nxui_scopes.items[i].id == id) {
            return i;
        }
    }
    return NXUI_NO_INDEX;
}

static bool nxui_scope_is_cancelled(uint64_t id) {
    size_t idx = nxui_scope_index(id);
    return idx != NXUI_NO_INDEX && nxui_scopes.items[idx].cancelled;
}

static size_t nxui_scope_live_tasks(uint64_t id) {
    size_t n = 0;
    for (size_t i = 0; i < nxui_tasks.len; i++) {
        if (nxui_tasks.items[i].poll != NULL && nxui_tasks.items[i].scope == id) {
            n++;
        }
    }
    return n;
}

static uint64_t nxui_scope_create(nx_ui_component_id ctx) {
    nxui_scopes.items = nxui_grow(nxui_scopes.items, &nxui_scopes.cap,
                                  nxui_scopes.len, sizeof(nx_ui_scope_rec));
    nx_ui_scope_rec *s = &nxui_scopes.items[nxui_scopes.len++];
    s->id = ++nxui_scope_serial;
    s->ctx = ctx;
    s->cancelled = false;
    s->dead = false;
    return s->id;
}

/* Cancellation request for an unmounting instance (§7.4.2 / §8.1): its live
 * scope stops accepting spawns.  Returns the scope id, or 0 when the instance
 * never spawned. */
static uint64_t nxui_scope_cancel_ctx(nx_ui_component_id ctx) {
    for (size_t i = 0; i < nxui_scopes.len; i++) {
        nx_ui_scope_rec *s = &nxui_scopes.items[i];
        if (!s->dead && !s->cancelled && s->ctx == ctx) {
            s->cancelled = true;
            return s->id;
        }
    }
    return 0;
}

static void nxui_scope_mark_dead(uint64_t id) {
    size_t idx = nxui_scope_index(id);
    if (idx != NXUI_NO_INDEX) {
        nxui_scopes.items[idx].dead = true;
    }
}

/* Retire a detaching instance's live slots into a draining scope (§7.4.2):
 * they remain readable and writable with no visible effect until the scope
 * drains, and a re-mounted identity never observes them. */
static void nxui_state_retire(nx_ui_component_id ctx, uint64_t scope) {
    for (size_t i = 0; i < nxui_states.len; i++) {
        nx_ui_state_rec *rec = &nxui_states.items[i];
        if (!rec->destroyed && rec->ctx == ctx && rec->retired_scope == 0) {
            rec->retired_scope = scope;
        }
    }
}

/* Storage of an unmounted instance (§8.1): dropped now when no task of its
 * scope is still live; otherwise retired and dropped when the scope drains. */
static void nxui_instance_release_storage(nx_ui_component_id ctx,
                                          uint64_t scope) {
    if (scope != 0 && nxui_scope_live_tasks(scope) > 0) {
        nxui_state_retire(ctx, scope);
        return;
    }
    nxui_state_destroy_tagged(ctx, 0);
    nxui_scope_mark_dead(scope);
}

/* A cancelled scope with no live tasks has drained: drop its retired slots
 * (reverse declaration order) and finish it. */
static void nxui_scopes_settle(void) {
    for (size_t i = 0; i < nxui_scopes.len; i++) {
        nx_ui_scope_rec *s = &nxui_scopes.items[i];
        if (s->dead || !s->cancelled || nxui_scope_live_tasks(s->id) > 0) {
            continue;
        }
        uint64_t id = s->id;
        nx_ui_component_id ctx = s->ctx;
        nxui_state_destroy_tagged(ctx, id);
        nxui_scope_mark_dead(id);
    }
}

static void nxui_scopes_compact(void) {
    size_t w = 0;
    for (size_t r = 0; r < nxui_scopes.len; r++) {
        if (!nxui_scopes.items[r].dead) {
            if (w != r) {
                nxui_scopes.items[w] = nxui_scopes.items[r];
            }
            w++;
        }
    }
    nxui_scopes.len = w;
}

static void nxui_tasks_compact(void) {
    size_t w = 0;
    for (size_t r = 0; r < nxui_tasks.len; r++) {
        if (nxui_tasks.items[r].poll != NULL) {
            if (w != r) {
                nxui_tasks.items[w] = nxui_tasks.items[r];
            }
            w++;
        }
    }
    nxui_tasks.len = w;
}

/* Resolves the scope a spawn for `ctx` attaches to, or 0 for a no-op. */
static uint64_t nxui_spawn_target(nx_ui_component_id ctx) {
    if (nxui_render_stack.len > 0) {
        nx_panic_cstr("ui::spawn during render (renders must not start work)",
                      "<nxr-ui>", 0);
    }
    if (ctx == 0) {
        nx_panic_cstr("ui::spawn without a component context", "<nxr-ui>", 0);
    }
    if (nxui_polling && nxui_current_scope != 0) {
        /* A task segment spawns into its own scope; a cross-instance target
         * is not a supported spawn. */
        size_t idx = nxui_scope_index(nxui_current_scope);
        if (idx == NXUI_NO_INDEX) {
            return 0;
        }
        if (nxui_scopes.items[idx].ctx != ctx) {
            nx_panic_cstr("ui::spawn from a task must target its own instance",
                          "<nxr-ui>", 0);
        }
        return nxui_scopes.items[idx].cancelled ? 0 : nxui_current_scope;
    }
    if (ctx == nxui_unmounting_ctx) {
        /* Cancellation was requested before on-unmount runs (§7.4.2). */
        return 0;
    }
    for (size_t i = 0; i < nxui_scopes.len; i++) {
        const nx_ui_scope_rec *s = &nxui_scopes.items[i];
        if (!s->dead && !s->cancelled && s->ctx == ctx) {
            return s->id;
        }
    }
    return nxui_scope_create(ctx);
}

static void nxui_spawn_future(nx_ui_component_id ctx, nx_ui_task_poll_fn poll,
                              nx_ui_erased_drop drop, const void *env,
                              size_t env_size) {
    if (poll == NULL) {
        nx_panic_cstr("ui::spawn of a future without a poll function",
                      "<nxr-ui>", 0);
    }
    if (env_size > 0 && env == NULL) {
        nx_panic_cstr("ui::spawn with a null future environment and a nonzero size",
                      "<nxr-ui>", 0);
    }
    /* The runtime takes its own copy first, so the caller's storage may be a
     * stack local (the same rule as erased closures, STATE_MODEL §14.1). */
    void *copy = NULL;
    if (env_size > 0) {
        copy = nx_alloc(env_size);
        memcpy(copy, env, env_size);
    }
    uint64_t sid = nxui_spawn_target(ctx);
    if (sid == 0) {
        /* Detached instance: the future is dropped unpolled (§7.4.2). */
        /* A zero-size environment owns no captures, so there is no glue to
         * run and the glue is never called with a NULL environment. */
        if (drop != NULL && copy != NULL) {
            drop(copy);
        }
        nx_free(copy);
        return;
    }
    nxui_tasks.items = nxui_grow(nxui_tasks.items, &nxui_tasks.cap,
                                 nxui_tasks.len, sizeof(nx_ui_task_rec));
    nx_ui_task_rec *t = &nxui_tasks.items[nxui_tasks.len++];
    t->scope = sid;
    t->poll = poll;
    t->drop = drop;
    t->env = copy;
    t->env_size = env_size;
}

void nx_ui_spawn(uint64_t ctx, nx_ui_task_poll_fn poll, nx_ui_erased_drop drop,
                 const void *env, size_t env_size) {
    nxui_spawn_future(ctx, poll, drop, env, env_size);
}

size_t nx_ui_task_live_count(void) {
    size_t n = 0;
    for (size_t i = 0; i < nxui_tasks.len; i++) {
        if (nxui_tasks.items[i].poll != NULL) {
            n++;
        }
    }
    return n;
}

size_t nx_ui_task_draining_count(void) {
    size_t n = 0;
    for (size_t i = 0; i < nxui_scopes.len; i++) {
        if (!nxui_scopes.items[i].dead && nxui_scopes.items[i].cancelled) {
            n++;
        }
    }
    return n;
}

size_t nx_ui_task_poll_turn(void) {
    if (nxui_render_stack.len > 0) {
        nx_panic_cstr("ui task segment polled during render", "<nxr-ui>", 0);
    }
    if (nxui_executing) {
        nx_panic_cstr("ui task segment polled during schedule execution",
                      "<nxr-ui>", 0);
    }
    if (nxui_polling) {
        nx_panic_cstr("reentrant ui task turn", "<nxr-ui>", 0);
    }
    nxui_polling = true;
    /* Spawns made by these segments append past the snapshot and first run in
     * the next turn; indices stay valid because compaction happens below. */
    size_t snapshot = nxui_tasks.len;
    size_t polls = 0;
    for (size_t i = 0; i < snapshot; i++) {
        if (nxui_tasks.items[i].poll == NULL) {
            continue;
        }
        nx_ui_task_poll_fn poll = nxui_tasks.items[i].poll;
        void *env = nxui_tasks.items[i].env;
        uint64_t sid = nxui_tasks.items[i].scope;
        uint64_t saved = nxui_current_scope;
        nxui_current_scope = sid;
        int status = poll(env, nxui_scope_is_cancelled(sid));
        nxui_current_scope = saved;
        polls++;
        if (status == NX_UI_TASK_READY) {
            /* Reacquire by index: the segment may have grown the table. */
            nx_ui_task_rec *t = &nxui_tasks.items[i];
            nx_ui_erased_drop drop = t->drop;
            t->poll = NULL;
            t->drop = NULL;
            t->env = NULL;
            t->env_size = 0;
            if (drop != NULL && env != NULL) {
                drop(env);
            }
            nx_free(env);
        }
    }
    nxui_polling = false;
    nxui_tasks_compact();
    nxui_scopes_settle();
    nxui_scopes_compact();
    return polls;
}

/* Unmount hooks run with their instance marked as detaching, so a spawn from
 * on-unmount is a no-op. */
static void nxui_invoke_unmount(nx_ui_component_id ctx) {
    nx_ui_component_id saved = nxui_unmounting_ctx;
    nxui_unmounting_ctx = ctx;
    nx_ui_hook_invoke(ctx, NX_UI_HOOK_UNMOUNT);
    nxui_unmounting_ctx = saved;
}

/* Root exit: drain every scope.  A task that stays pending past the bounded
 * turn count ignored cancellation; that is a contract violation (ADR-0005). */
static void nxui_drain_at_shutdown(void) {
    size_t turns = 0;
    while (nx_ui_task_live_count() > 0) {
        if (turns >= NX_UI_SHUTDOWN_DRAIN_TURNS) {
            uint64_t culprit = 0;
            for (size_t i = 0; i < nxui_tasks.len && culprit == 0; i++) {
                if (nxui_tasks.items[i].poll != NULL) {
                    size_t idx = nxui_scope_index(nxui_tasks.items[i].scope);
                    if (idx != NXUI_NO_INDEX) {
                        culprit = nxui_scopes.items[idx].ctx;
                    }
                }
            }
            char msg[192];
            (void)snprintf(msg, sizeof msg,
                           "ui task did not drain within %d shutdown turns after "
                           "cancellation; pending instance ctx %llu",
                           NX_UI_SHUTDOWN_DRAIN_TURNS,
                           (unsigned long long)culprit);
            nx_panic_cstr(msg, "<nxr-ui>", 0);
        }
        (void)nx_ui_task_poll_turn();
        turns++;
    }
    nxui_scopes_settle();
    nxui_scopes_compact();
}

static void nxui_node_free_single(uint64_t node) {
    if (!nxui_node_alive(node)) {
        return;
    }
    nx_ui_node_rec *rec = &nxui_nodes.items[node - 1];
    nx_ui_prop *props = rec->props;
    size_t nprops = rec->nprops;
    uint64_t *children = rec->children;
    size_t nchildren = rec->nchildren;
    rec->alive = false;
    rec->parent = 0;
    rec->kind = NULL;
    rec->ctx = 0;
    rec->owner_ctx = 0;
    rec->is_render_owner = false;
    rec->props = NULL;
    rec->nprops = 0;
    rec->children = NULL;
    rec->nchildren = 0;

    /* A child that outlives this node (pinned, 9B.6a Q2) becomes a detached
     * root so no parent link refers to a dead record. */
    for (size_t i = 0; i < nchildren; i++) {
        uint64_t child = children[i];
        if (nxui_node_alive(child) && nxui_nodes.items[child - 1].parent == node) {
            nxui_nodes.items[child - 1].parent = 0;
        }
    }

    for (size_t i = 0; i < nprops; i++) {
        if (props[i].kind == NX_UIV_HANDLER &&
            nx_ui_href_unpack(props[i].v.handle).gen != 0) {
            nx_ui_handler_drop(props[i].v.handle);
        }
    }
    nx_free(props);
    nx_free(children);
}

/* -- node pins (9B.6a Q2) -------------------------------------------------
 *
 * A composed child's env owns one pin per retained node handle (`take
 * Vec<ui::Node>` / `children`). The rules:
 *  - A pinned node is never swept while detached, and neither is any node
 *    beneath it (its detached descendants are retained with it).
 *  - An unpin that reaches zero frees the node and its unretained detached
 *    descendants, unless the node is in the committed tree or has a pinned
 *    ancestor.
 *  - An unpin issued while a render is open is queued. The queue drains at
 *    the end of the schedule's phase 1, after the parent has committed and
 *    its subtree has been replaced, so the old tree is never freed under a
 *    live render.
 * A pin on a dead or null handle is a no-op; the matching unpin is then a
 * no-op too, because a dead handle never revives. */

static uint64_t *nxui_pin_deferred;
static size_t nxui_pin_deferred_len;
static size_t nxui_pin_deferred_cap;

static bool nxui_node_in_tree(uint64_t node);

/* True if `node` or one of its ancestors holds a pin. */
static bool nxui_node_retained(uint64_t node) {
    uint64_t n = node;
    size_t guard = 0;
    while (nxui_node_alive(n) && guard <= nxui_nodes.len) {
        if (nxui_nodes.items[n - 1].pins > 0) {
            return true;
        }
        n = nxui_nodes.items[n - 1].parent;
        guard++;
    }
    return false;
}

/* Frees `node` and every descendant still owned by it. A pinned child
 * survives as a detached root (its parent link is cleared). The caller has
 * verified that `node` is unpinned, not in the tree, and not retained. */
static void nxui_free_unretained_subtree(uint64_t node) {
    size_t nchildren = nxui_nodes.items[node - 1].nchildren;
    for (size_t i = 0; i < nchildren; i++) {
        uint64_t child = nxui_nodes.items[node - 1].children[i];
        if (!nxui_node_alive(child) || nxui_nodes.items[child - 1].parent != node) {
            continue;
        }
        if (nxui_nodes.items[child - 1].pins > 0) {
            nxui_nodes.items[child - 1].parent = 0;
        } else {
            nxui_free_unretained_subtree(child);
        }
    }
    nxui_node_free_single(node);
}

static void nxui_node_unpin_now(uint64_t node) {
    if (!nxui_node_alive(node)) {
        return;
    }
    nx_ui_node_rec *rec = &nxui_nodes.items[node - 1];
    if (rec->pins == 0) {
        nx_panic_cstr("ui node unpin without a matching pin", "<nxr-ui>", 0);
    }
    rec->pins -= 1;
    if (rec->pins == 0 && !nxui_node_in_tree(node) && !nxui_node_retained(node)) {
        nxui_free_unretained_subtree(node);
    }
}

/* Applies every queued unpin. Freeing a node cannot queue another unpin
 * because no render is open while the queue drains. */
static void nxui_drain_deferred_unpins(void) {
    while (nxui_pin_deferred_len > 0) {
        uint64_t node = nxui_pin_deferred[--nxui_pin_deferred_len];
        nxui_node_unpin_now(node);
    }
}

void nx_ui_node_pin(uint64_t node) {
    if (!nxui_node_alive(node)) {
        return;
    }
    nxui_nodes.items[node - 1].pins += 1;
}

void nx_ui_node_unpin(uint64_t node) {
    if (!nxui_node_alive(node)) {
        return;
    }
    if (nxui_render_stack.len > 0) {
        nxui_pin_deferred = nxui_grow(nxui_pin_deferred, &nxui_pin_deferred_cap,
                                      nxui_pin_deferred_len, sizeof(uint64_t));
        nxui_pin_deferred[nxui_pin_deferred_len++] = node;
        return;
    }
    nxui_node_unpin_now(node);
}

void nx_ui_node_pin_many(const uint64_t *nodes, size_t n) {
    for (size_t i = 0; i < n; i++) {
        nx_ui_node_pin(nodes[i]);
    }
}

void nx_ui_node_unpin_many(const uint64_t *nodes, size_t n) {
    for (size_t i = 0; i < n; i++) {
        nx_ui_node_unpin(nodes[i]);
    }
}

size_t nx_ui_node_pin_count(uint64_t node) {
    return nxui_node_alive(node) ? nxui_nodes.items[node - 1].pins : 0;
}

size_t nx_ui_node_deferred_unpin_count(void) {
    return nxui_pin_deferred_len;
}

static int nxui_depth_desc_cmp(const void *a, const void *b) {
    nx_ui_component_id lhs = *(const nx_ui_component_id *)a;
    nx_ui_component_id rhs = *(const nx_ui_component_id *)b;
    size_t dl = nx_ui_context_depth(lhs);
    size_t dr = nx_ui_context_depth(rhs);
    if (dl != dr) {
        return dl > dr ? -1 : 1;
    }
    return lhs > rhs ? -1 : (lhs < rhs ? 1 : 0);
}

static int nxui_depth_asc_cmp(const void *a, const void *b) {
    nx_ui_component_id lhs = *(const nx_ui_component_id *)a;
    nx_ui_component_id rhs = *(const nx_ui_component_id *)b;
    size_t dl = nx_ui_context_depth(lhs);
    size_t dr = nx_ui_context_depth(rhs);
    if (dl != dr) {
        return dl < dr ? -1 : 1;
    }
    return lhs < rhs ? -1 : (lhs > rhs ? 1 : 0);
}

static void nxui_collect_post_hooks(uint64_t node,
                                    const nx_ui_id_set *mounted,
                                    const nx_ui_id_set *updated,
                                    nx_ui_id_set *visited_nodes,
                                    nx_ui_id_set *emitted_comps,
                                    nx_ui_id_set *out_ctxs,
                                    nx_ui_id_set *out_kinds) {
    if (!nxui_node_alive(node) || nxui_id_set_contains(visited_nodes, node)) {
        return;
    }
    nxui_id_set_add(visited_nodes, node);
    size_t nchildren = nxui_nodes.items[node - 1].nchildren;
    for (size_t i = 0; i < nchildren; i++) {
        uint64_t child = nxui_nodes.items[node - 1].children[i];
        nxui_collect_post_hooks(child, mounted, updated, visited_nodes,
                                emitted_comps, out_ctxs, out_kinds);
    }
    /* Emit components rooted at this node deepest-first so wrapper
     * components (e.g. `view { D() }`) run after their wrapped child. */
    size_t matched = 0;
    for (size_t i = 0; i < nxui_comp_nodes.len; i++) {
        if (nxui_comp_nodes.items[i].node == node) {
            matched++;
        }
    }
    if (matched == 0) {
        return;
    }
    nx_ui_component_id *here = nx_alloc(matched * sizeof(nx_ui_component_id));
    size_t pos = 0;
    for (size_t i = 0; i < nxui_comp_nodes.len; i++) {
        if (nxui_comp_nodes.items[i].node == node) {
            here[pos++] = nxui_comp_nodes.items[i].ctx;
        }
    }
    if (matched > 1) {
        qsort(here, matched, sizeof(nx_ui_component_id), nxui_depth_desc_cmp);
    }
    for (size_t i = 0; i < matched; i++) {
        nx_ui_component_id c = here[i];
        if (nxui_id_set_contains(emitted_comps, c)) {
            continue;
        }
        bool is_mount = nxui_id_set_contains(mounted, c);
        bool is_update = nxui_id_set_contains(updated, c);
        if (is_mount || is_update) {
            nxui_id_set_add(emitted_comps, c);
            /* Preserve parallel ctx/kind arrays (id_set deduplicates ctxs, so
             * push directly into out_ctxs/out_kinds with matched length). */
            out_ctxs->items = nxui_grow(out_ctxs->items, &out_ctxs->cap,
                                        out_ctxs->len, sizeof(uint64_t));
            out_ctxs->items[out_ctxs->len++] = c;
            out_kinds->items = nxui_grow(out_kinds->items, &out_kinds->cap,
                                         out_kinds->len, sizeof(uint64_t));
            out_kinds->items[out_kinds->len++] =
                is_mount ? NX_UI_HOOK_MOUNT : NX_UI_HOOK_UPDATE;
        }
    }
    nx_free(here);
}

static void nxui_append_hook_fallback(const nx_ui_id_set *set, int kind,
                                      nx_ui_id_set *emitted_comps,
                                      nx_ui_id_set *out_ctxs,
                                      nx_ui_id_set *out_kinds) {
    for (size_t i = 0; i < set->len; i++) {
        nx_ui_component_id c = set->items[i];
        if (nxui_id_set_contains(emitted_comps, c)) {
            continue;
        }
        nxui_id_set_add(emitted_comps, c);
        out_ctxs->items = nxui_grow(out_ctxs->items, &out_ctxs->cap,
                                    out_ctxs->len, sizeof(uint64_t));
        out_ctxs->items[out_ctxs->len++] = c;
        out_kinds->items = nxui_grow(out_kinds->items, &out_kinds->cap,
                                     out_kinds->len, sizeof(uint64_t));
        out_kinds->items[out_kinds->len++] = (uint64_t)kind;
    }
}

size_t nx_ui_schedule_execute(void) {
    if (nxui_render_stack.len > 0) {
        nx_panic_cstr("ui schedule executed during render", "<nxr-ui>", 0);
    }
    if (nxui_executing) {
        nx_panic_cstr("reentrant ui schedule execution", "<nxr-ui>", 0);
    }

    size_t sched_len = nx_ui_schedule_compute(NULL, 0);
    if (sched_len == 0) {
        nxui_drain_deferred_unpins();
        return 0;
    }
    nx_ui_component_id *sched =
        nx_alloc(sched_len * sizeof(nx_ui_component_id));
    (void)nx_ui_schedule_compute(sched, sched_len);

    nxui_executing = true;
    nxui_trace_active = true;
    nxui_commit_trace.len = 0;

    nx_ui_id_set rendered_roots;
    nx_ui_id_set mounted;
    nx_ui_id_set updated;
    nx_ui_id_set unmounts;
    nx_ui_id_set detached_nodes;
    nx_ui_id_set all_new_nodes;
    memset(&rendered_roots, 0, sizeof rendered_roots);
    memset(&mounted, 0, sizeof mounted);
    memset(&updated, 0, sizeof updated);
    memset(&unmounts, 0, sizeof unmounts);
    memset(&detached_nodes, 0, sizeof detached_nodes);
    memset(&all_new_nodes, 0, sizeof all_new_nodes);

    size_t succeeded = 0;

    /* Phase 1: render and attach in schedule order (parents before children).
     * Covered descendants are skipped and their dirty flags cleared so they
     * render at most once per frame (§11 rule 6). */
    for (size_t i = 0; i < sched_len; i++) {
        nx_ui_component_id entry = sched[i];
        bool covered = false;
        for (size_t r = 0; r < rendered_roots.len; r++) {
            if (nxui_is_proper_ancestor(rendered_roots.items[r], entry)) {
                covered = true;
                break;
            }
        }
        if (covered) {
            (void)nx_ui_dirty_take(entry);
            continue;
        }
        nx_ui_comp_rec *comp = nxui_comp_find_live(entry);
        uint64_t old_node = nx_ui_node_for_component(entry);
        if (comp == NULL || old_node == 0) {
            continue;
        }

        /* Collect old subtree nodes and component instances (pre-order)
         * before invoking the render function. */
        nx_ui_id_set old_nodes;
        nx_ui_id_set old_comps;
        nx_ui_id_set active;
        memset(&old_nodes, 0, sizeof old_nodes);
        memset(&old_comps, 0, sizeof old_comps);
        memset(&active, 0, sizeof active);
        nxui_walk_subtree(old_node, 0, entry, false, false, &active,
                          &old_nodes, &old_comps);
        nxui_id_set_free(&active);

        /* Also include any component bindings mapped to old_nodes (e.g.
         * wrapper `view { D() }` sharing a node handle), ordered parents
         * before children for §8.1 unmount semantics. */
        nx_ui_id_set extra_old;
        memset(&extra_old, 0, sizeof extra_old);
        for (size_t k = 0; k < nxui_comp_nodes.len; k++) {
            if (nxui_id_set_contains(&old_nodes, nxui_comp_nodes.items[k].node) &&
                !nxui_id_set_contains(&old_comps, nxui_comp_nodes.items[k].ctx)) {
                nxui_id_set_add(&extra_old, nxui_comp_nodes.items[k].ctx);
            }
        }
        if (extra_old.len > 1) {
            qsort(extra_old.items, extra_old.len, sizeof(uint64_t),
                  nxui_depth_asc_cmp);
        }
        for (size_t k = 0; k < extra_old.len; k++) {
            nxui_id_set_add(&old_comps, extra_old.items[k]);
        }
        nxui_id_set_free(&extra_old);

        /* §5.1: remove from pending dirty set when render attempt begins. */
        (void)nx_ui_dirty_take(entry);

        nx_ui_render_closure *closure = comp->closure;
        nx_ui_render_fn render_fn = closure->render_fn;
        void *env = closure->env;
        closure->refs += 1;

        size_t saved_stack = nxui_render_stack.len;
        size_t saved_trace = nxui_commit_trace.len;
        uint64_t new_node = render_fn(entry, env);
        nxui_render_closure_release(closure);

        if (new_node == 0 || !nxui_node_alive(new_node)) {
            /* Failed/aborted render: unwind any leaked temporary frame and
             * preserve the old subtree, state, hooks, and read set (§4). */
            while (nxui_render_stack.len > saved_stack) {
                nx_ui_component_id top =
                    nxui_render_stack.items[nxui_render_stack.len - 1].ctx;
                nx_ui_render_abort(top);
            }
            nxui_commit_trace.len = saved_trace;
            nxui_id_set_free(&old_nodes);
            nxui_id_set_free(&old_comps);
            continue;
        }

        if (!nx_ui_tree_replace_node(old_node, new_node)) {
            nxui_commit_trace.len = saved_trace;
            nxui_id_set_free(&old_nodes);
            nxui_id_set_free(&old_comps);
            continue;
        }

        nx_ui_id_set new_nodes;
        nx_ui_id_set new_comps;
        memset(&new_nodes, 0, sizeof new_nodes);
        memset(&new_comps, 0, sizeof new_comps);
        memset(&active, 0, sizeof active);
        nxui_walk_subtree(new_node, nxui_nodes.items[new_node - 1].parent,
                          entry, true, true, &active, &new_nodes, &new_comps);
        nxui_id_set_free(&active);

        /* Include components committed during this render (covers wrapper
         * `view { D() }` where C and D share the same root node handle). */
        for (size_t t = saved_trace; t < nxui_commit_trace.len; t++) {
            nx_ui_component_id c = nxui_commit_trace.items[t];
            nxui_id_set_add(&new_comps, c);
            if (c == entry) {
                continue;
            }
            /* A composed child committed inside this render owns its own
             * subtree root (the topmost node it built), not the parent's
             * root.  Bind to that node; fall back to the scheduled root only
             * when the child built no node of its own (wrapper case). */
            nx_ui_id_set visited;
            memset(&visited, 0, sizeof visited);
            uint64_t own_node = nxui_find_node_by_ctx(new_node, c, &visited);
            nxui_id_set_free(&visited);
            if (own_node != 0) {
                nxui_comp_node_set(c, own_node);
                continue;
            }
            uint64_t bound = nxui_comp_node_get(c);
            if (bound == 0 || nxui_id_set_contains(&old_nodes, bound)) {
                nxui_comp_node_set(c, new_node);
            }
        }
        nxui_id_set_add(&new_comps, entry);
        nxui_comp_node_set(entry, new_node);

        for (size_t n = 0; n < new_nodes.len; n++) {
            nxui_id_set_add(&all_new_nodes, new_nodes.items[n]);
        }
        for (size_t n = 0; n < old_nodes.len; n++) {
            uint64_t old_n = old_nodes.items[n];
            if (!nxui_id_set_contains(&new_nodes, old_n)) {
                nxui_id_set_add(&detached_nodes, old_n);
            }
        }

        /* Diff old vs new component identities: disappeared -> unmount,
         * survived -> update, new -> mount. */
        for (size_t k = 0; k < old_comps.len; k++) {
            nx_ui_component_id c = old_comps.items[k];
            if (nxui_id_set_contains(&new_comps, c)) {
                nxui_id_set_add(&updated, c);
            } else {
                nxui_id_set_add(&unmounts, c);
            }
        }
        for (size_t k = 0; k < new_comps.len; k++) {
            nx_ui_component_id c = new_comps.items[k];
            if (!nxui_id_set_contains(&old_comps, c)) {
                nxui_id_set_add(&mounted, c);
            }
        }

        nxui_id_set_add(&rendered_roots, entry);
        succeeded++;

        nxui_id_set_free(&old_nodes);
        nxui_id_set_free(&old_comps);
        nxui_id_set_free(&new_nodes);
        nxui_id_set_free(&new_comps);
    }

    nxui_trace_active = false;

    /* 9B.6a Q2: releases queued during the renders above take effect only now,
     * after every parent has committed and its subtree has been replaced. */
    nxui_drain_deferred_unpins();

    /* Remove any node that survived in another committed branch from
     * detached_nodes before freeing. */
    for (size_t i = 0; i < detached_nodes.len;) {
        if (nxui_id_set_contains(&all_new_nodes, detached_nodes.items[i])) {
            nxui_id_set_remove(&detached_nodes, detached_nodes.items[i]);
        } else {
            i++;
        }
    }

    /* Phase 2: unmount disappeared component instances (parent before
     * children per UI_LANGUAGE §8.1), then tear down their hooks, state
     * slots (reverse declaration order), dependency edges, and closures,
     * and free detached node records (releasing retained handler refs). */
    /* §7.4.2 / §8.1: cancellation is requested for each unmounting instance's
     * task scope before its on-unmount hook runs; storage drops only after the
     * scope drains (9B.5). */
    uint64_t *unmount_scopes = NULL;
    if (unmounts.len > 0) {
        unmount_scopes = nx_alloc(unmounts.len * sizeof(uint64_t));
    }
    for (size_t i = 0; i < unmounts.len; i++) {
        unmount_scopes[i] = nxui_scope_cancel_ctx(unmounts.items[i]);
    }
    for (size_t i = 0; i < unmounts.len; i++) {
        nxui_invoke_unmount(unmounts.items[i]);
    }
    for (size_t i = 0; i < unmounts.len; i++) {
        nx_ui_component_id u = unmounts.items[i];
        nx_ui_hook_clear(u, NX_UI_HOOK_MOUNT);
        nx_ui_hook_clear(u, NX_UI_HOOK_UPDATE);
        nx_ui_hook_clear(u, NX_UI_HOOK_UNMOUNT);
        nxui_instance_release_storage(u, unmount_scopes[i]);
        nx_ui_dependency_remove_component(u);
        nx_ui_component_unregister(u);
        nxui_comp_node_remove(u);
    }
    nx_free(unmount_scopes);
    /* Sweep: a pinned node, and any node beneath one, is retained (9B.6a Q2). */
    for (size_t i = 0; i < detached_nodes.len; i++) {
        if (!nxui_node_retained(detached_nodes.items[i])) {
            nxui_node_free_single(detached_nodes.items[i]);
        }
    }

    /* Phase 3: fire `on mount` / `on update` hooks in §8.1 post-order
     * (children first, siblings in source order).  Writes made by these
     * hooks enqueue in `nxui_dirty` for the next frame tick (§5.1). */
    nx_ui_id_set visited_nodes;
    nx_ui_id_set emitted_comps;
    nx_ui_id_set hook_ctxs;
    nx_ui_id_set hook_kinds;
    memset(&visited_nodes, 0, sizeof visited_nodes);
    memset(&emitted_comps, 0, sizeof emitted_comps);
    memset(&hook_ctxs, 0, sizeof hook_ctxs);
    memset(&hook_kinds, 0, sizeof hook_kinds);

    if (nxui_node_alive(nxui_tree_root_node)) {
        nxui_collect_post_hooks(nxui_tree_root_node, &mounted, &updated,
                                &visited_nodes, &emitted_comps, &hook_ctxs,
                                &hook_kinds);
    }
    nxui_append_hook_fallback(&mounted, NX_UI_HOOK_MOUNT, &emitted_comps,
                              &hook_ctxs, &hook_kinds);
    nxui_append_hook_fallback(&updated, NX_UI_HOOK_UPDATE, &emitted_comps,
                              &hook_ctxs, &hook_kinds);

    for (size_t i = 0; i < hook_ctxs.len; i++) {
        nx_ui_hook_invoke(hook_ctxs.items[i], (int)hook_kinds.items[i]);
    }

    nxui_id_set_free(&visited_nodes);
    nxui_id_set_free(&emitted_comps);
    nxui_id_set_free(&hook_ctxs);
    nxui_id_set_free(&hook_kinds);
    nxui_id_set_free(&rendered_roots);
    nxui_id_set_free(&mounted);
    nxui_id_set_free(&updated);
    nxui_id_set_free(&unmounts);
    nxui_id_set_free(&detached_nodes);
    nxui_id_set_free(&all_new_nodes);
    nx_free(sched);

    nxui_executing = false;
    return succeeded;
}

/* -- event dispatch (STATE_MODEL §7.1 / 9B.4) ----------------------------- */

/* True when `node` is alive and reachable from the committed tree root via
 * parent links (i.e. it belongs to the last committed tree). */
static bool nxui_node_in_tree(uint64_t node) {
    if (!nxui_node_alive(node) || !nxui_node_alive(nxui_tree_root_node)) {
        return false;
    }
    uint64_t n = node;
    size_t guard = 0;
    while (n != 0 && guard <= nxui_nodes.len) {
        if (n == nxui_tree_root_node) {
            return true;
        }
        n = nxui_nodes.items[n - 1].parent;
        guard++;
    }
    return false;
}

nx_ui_event nx_ui_event_make(uint64_t target, const char *kind,
                             const void *value, size_t size,
                             nx_ui_erased_drop value_drop) {
    if (kind == NULL) {
        nx_panic_cstr("ui event kind must not be null", "<nxr-ui>", 0);
    }
    if (size == 0 || value == NULL) {
        /* Handler adapters dereference the event value; a routed event must
         * carry at least the event type's bytes (zeroed if unused). */
        nx_panic_cstr("ui event payload must be non-empty", "<nxr-ui>", 0);
    }
    nx_ui_event ev;
    ev.target = target;
    ev.kind = kind;
    ev.payload = nx_alloc(size);
    memcpy(ev.payload, value, size);
    ev.payload_size = size;
    ev.payload_drop = value_drop;
    return ev;
}

static nx_ui_hslot *nxui_hslot_try(uint64_t handle);

/* Invoke the committed handler for an event, routing by slot kind
 * (ADR-0056): async slots run on the instance task scope via
 * nx_ui_handler_spawn with `instance_ctx`; sync slots keep the inline
 * erased call.  `event_drop` is honored on stale handles for both paths
 * and runs before any panic (STATE_MODEL §14.1). */
static void nxui_handler_dispatch(uint64_t handle, void *event_ptr,
                                  size_t event_size, uint64_t instance_ctx,
                                  nx_ui_erased_drop event_drop) {
    nx_ui_hslot *slot = nxui_hslot_try(handle);
    if (slot != NULL && slot->async_spawn != NULL) {
        nx_ui_handler_spawn(handle, event_ptr, event_size, instance_ctx,
                            event_drop);
        return;
    }
    if (event_drop != NULL) {
        nx_ui_handler_call_with_drop(handle, event_ptr, event_size, event_drop);
    } else {
        nx_ui_handler_call(handle, event_ptr, event_size);
    }
}

/* Destroy an unconsumed payload: type-specific value drop, then free the
 * dispatcher's container. */
static void nxui_event_destroy_payload(nx_ui_event *ev) {
    if (ev->payload == NULL) {
        return;
    }
    if (ev->payload_drop != NULL) {
        ev->payload_drop(ev->payload);
    }
    nx_free(ev->payload);
    ev->payload = NULL;
}

bool nx_ui_event_dispatch(nx_ui_event ev) {
    /* §7.1: resolve the handler from the last committed tree.  A detached or
     * unmounted target's event is discarded without calling the handler. */
    uint64_t handle = 0;
    bool routed = false;
    uint64_t instance_ctx = 0;
    if (ev.kind != NULL && nxui_node_in_tree(ev.target)) {
        nx_ui_node_rec *rec = &nxui_nodes.items[ev.target - 1];
        instance_ctx = rec->owner_ctx;
        for (size_t i = 0; i < rec->nprops; i++) {
            const nx_ui_prop *p = &rec->props[i];
            if (p->kind != NX_UIV_HANDLER || p->name == NULL ||
                strcmp(p->name, ev.kind) != 0) {
                continue;
            }
            /* E1012: at most one prop per name; an optional handler is zero
             * or one (NX_UIV_NONE means absent).  Legacy pre-ADR-0020 thunk
             * handles (gen == 0) are not invocable through the erased call
             * path and are discarded like an absent handler. */
            if (p->v.handle != 0 &&
                nx_ui_href_unpack(p->v.handle).gen != 0) {
                handle = p->v.handle;
                routed = true;
            }
            break;
        }
    }
    if (!routed) {
        /* Discarded (§7.1): the runtime-owned payload is destroyed without
         * invoking any handler. */
        nxui_event_destroy_payload(&ev);
        return false;
    }
    if (ev.payload == NULL) {
        nx_panic_cstr("ui event dispatch with no payload", "<nxr-ui>", 0);
    }
    /* §14.1: the payload value's ownership transfers into the handler
     * invocation (the closure is invoked with `E` by value); the dispatch
     * helper destroys a drop-needing payload first on a stale rejection.
     * The dispatcher frees only its container.  An async handler
     * (ADR-0056) spawns its frame on the instance's task scope instead of
     * running inline. */
    nxui_handler_dispatch(handle, ev.payload, ev.payload_size,
                          instance_ctx, ev.payload_drop);
    nx_free(ev.payload);
    ev.payload = NULL;
    return true;
}

/* -- whole-tree teardown + host runner (9B.4) ----------------------------- */

void nx_ui_tree_shutdown(void) {
    if (nxui_render_stack.len > 0) {
        nx_panic_cstr("ui tree shutdown during render", "<nxr-ui>", 0);
    }
    if (nxui_executing) {
        nx_panic_cstr("ui tree shutdown during schedule execution",
                      "<nxr-ui>", 0);
    }
    if (nxui_polling) {
        nx_panic_cstr("ui tree shutdown during a task segment", "<nxr-ui>", 0);
    }
    nxui_drain_deferred_unpins();

    /* Collect committed nodes and component instances (pre-order). */
    nx_ui_id_set active;
    nx_ui_id_set nodes;
    nx_ui_id_set comps;
    memset(&active, 0, sizeof active);
    memset(&nodes, 0, sizeof nodes);
    memset(&comps, 0, sizeof comps);
    if (nxui_node_alive(nxui_tree_root_node)) {
        nxui_walk_subtree(nxui_tree_root_node, 0, nxui_tree_root_ctx, true,
                          true, &active, &nodes, &comps);
        nxui_id_set_free(&active);
        /* Include component bindings mapped to collected nodes (e.g. wrapper
         * `view { D() }` sharing a node handle). */
        for (size_t k = 0; k < nxui_comp_nodes.len; k++) {
            if (nxui_id_set_contains(&nodes, nxui_comp_nodes.items[k].node) &&
                !nxui_id_set_contains(&comps, nxui_comp_nodes.items[k].ctx)) {
                nxui_id_set_add(&comps, nxui_comp_nodes.items[k].ctx);
            }
        }
    }
    /* Root exit also detaches live instance scopes outside the committed
     * tree, so no task outlives the runner (ADR-0011). */
    for (size_t i = 0; i < nxui_scopes.len; i++) {
        const nx_ui_scope_rec *s = &nxui_scopes.items[i];
        if (!s->dead && !s->cancelled &&
            !nxui_id_set_contains(&comps, s->ctx)) {
            nxui_id_set_add(&comps, s->ctx);
        }
    }
    /* §8.1: unmount runs parent before children. */
    if (comps.len > 1) {
        qsort(comps.items, comps.len, sizeof(uint64_t), nxui_depth_asc_cmp);
    }

    /* Cancellation is requested for every instance before any on-unmount hook
     * runs (§7.4.2). */
    uint64_t *scope_ids = NULL;
    if (comps.len > 0) {
        scope_ids = nx_alloc(comps.len * sizeof(uint64_t));
    }
    for (size_t i = 0; i < comps.len; i++) {
        scope_ids[i] = nxui_scope_cancel_ctx(comps.items[i]);
    }

    /* Phase 1: invoke `on unmount` parent-before-children. */
    for (size_t i = 0; i < comps.len; i++) {
        nxui_invoke_unmount(comps.items[i]);
    }
    /* Phase 2: clear hooks, drop or retire state slots (reverse declaration
     * order when dropped), remove dependency edges, and unregister render
     * closures. */
    for (size_t i = 0; i < comps.len; i++) {
        nx_ui_component_id c = comps.items[i];
        nx_ui_hook_clear(c, NX_UI_HOOK_MOUNT);
        nx_ui_hook_clear(c, NX_UI_HOOK_UPDATE);
        nx_ui_hook_clear(c, NX_UI_HOOK_UNMOUNT);
        nxui_instance_release_storage(c, scope_ids[i]);
        nx_ui_dependency_remove_component(c);
        nx_ui_component_unregister(c);
        nxui_comp_node_remove(c);
    }
    /* Phase 3: free node records, releasing owned erased handler refs. */
    for (size_t i = 0; i < nodes.len; i++) {
        nxui_node_free_single(nodes.items[i]);
    }
    nx_free(scope_ids);
    nxui_id_set_free(&nodes);
    nxui_id_set_free(&comps);

    nxui_tree_root_node = 0;
    nxui_tree_root_ctx = 0;
    nxui_comp_nodes.len = 0;

    /* Phase 4: drain every task scope (cancelled tasks complete at their await
     * points; retired slots drop as their scopes drain). */
    nxui_drain_at_shutdown();
}

/* Fire `on mount` for every component instance of a freshly committed tree
 * in §8.1 post-order (children first, siblings in source order).  Reuses the
 * §5.3/§8.1 hook ordering machinery of `nx_ui_schedule_execute` with the
 * whole initial tree in the mounted set. */
static void nxui_fire_initial_mounts(uint64_t root_node) {
    nx_ui_id_set active;
    nx_ui_id_set nodes;
    nx_ui_id_set comps;
    nx_ui_id_set empty;
    nx_ui_id_set mounted;
    memset(&active, 0, sizeof active);
    memset(&nodes, 0, sizeof nodes);
    memset(&comps, 0, sizeof comps);
    memset(&empty, 0, sizeof empty);
    memset(&mounted, 0, sizeof mounted);
    nxui_walk_subtree(root_node, 0, nxui_tree_root_ctx, true, true, &active,
                      &nodes, &comps);
    nxui_id_set_free(&active);
    for (size_t i = 0; i < nxui_comp_nodes.len; i++) {
        if (nxui_id_set_contains(&nodes, nxui_comp_nodes.items[i].node)) {
            nxui_id_set_add(&comps, nxui_comp_nodes.items[i].ctx);
        }
    }
    for (size_t i = 0; i < comps.len; i++) {
        nxui_id_set_add(&mounted, comps.items[i]);
    }

    nx_ui_id_set visited_nodes;
    nx_ui_id_set emitted_comps;
    nx_ui_id_set hook_ctxs;
    nx_ui_id_set hook_kinds;
    memset(&visited_nodes, 0, sizeof visited_nodes);
    memset(&emitted_comps, 0, sizeof emitted_comps);
    memset(&hook_ctxs, 0, sizeof hook_ctxs);
    memset(&hook_kinds, 0, sizeof hook_kinds);
    nxui_collect_post_hooks(root_node, &mounted, &empty, &visited_nodes,
                            &emitted_comps, &hook_ctxs, &hook_kinds);
    nxui_append_hook_fallback(&mounted, NX_UI_HOOK_MOUNT, &emitted_comps,
                              &hook_ctxs, &hook_kinds);
    for (size_t i = 0; i < hook_ctxs.len; i++) {
        nx_ui_hook_invoke(hook_ctxs.items[i], (int)hook_kinds.items[i]);
    }

    nxui_id_set_free(&nodes);
    nxui_id_set_free(&comps);
    nxui_id_set_free(&empty);
    nxui_id_set_free(&mounted);
    nxui_id_set_free(&visited_nodes);
    nxui_id_set_free(&emitted_comps);
    nxui_id_set_free(&hook_ctxs);
    nxui_id_set_free(&hook_kinds);
}

static bool nxui_running;

int nx_ui_run(nx_ui_component_id root_ctx, nx_ui_render_fn render_fn,
              nx_ui_erased_drop env_drop, const void *env, size_t env_size,
              nx_ui_event_pump pump, void *host) {
    if (nxui_running || nxui_executing || nxui_render_stack.len > 0) {
        nx_panic_cstr("reentrant ui run", "<nxr-ui>", 0);
    }
    if (render_fn == NULL) {
        return 1;
    }
    if (!nx_ui_context_is_valid(root_ctx)) {
        return 1;
    }
    nxui_running = true;

    /* One root per call: register the root render closure and run the
     * initial render (§5.3: "Initial rendering is started by the root
     * runner/host, not by a state write"). */
    nx_ui_component_register(root_ctx, render_fn, env_drop, env, env_size);
    nx_ui_comp_rec *comp = nxui_comp_find_live(root_ctx);
    nx_ui_render_closure *closure = comp->closure;
    closure->refs += 1;
    uint64_t node = closure->render_fn(root_ctx, closure->env);
    nxui_render_closure_release(closure);

    if (node == 0 || !nxui_node_alive(node)) {
        /* A failed initial render leaves no committed tree: report an error
         * (nonzero status), releasing the registered closure. */
        nx_ui_component_unregister(root_ctx);
        nxui_running = false;
        return 1;
    }
    nx_ui_tree_set_root(root_ctx, node);

    /* §8.1: mount runs after the first commit of the component and whole
     * subtree, children first and siblings in source order. */
    nxui_fire_initial_mounts(node);

    /* Frame loop (§5.3): dispatch → schedule execution → repeat.  Each
     * pump-served input event is followed by one frame tick; the loop ends on
     * host termination (pump 0), host error (pump <0, status 2), or root
     * unmount.  There is no signal API (provisional §13.2 contract). */
    int ret = 0;
    for (;;) {
        if (!nxui_node_alive(nxui_tree_root_node)) {
            break; /* root unmounted ends the loop (§5.3) */
        }
        nx_ui_event ev;
        memset(&ev, 0, sizeof ev);
        int pr = (pump != NULL) ? pump(host, &ev) : 0;
        if (pr == 0) {
            break;
        }
        if (pr < 0) {
            ret = 2;
            break;
        }
        (void)nx_ui_event_dispatch(ev);
        /* Executor turn: spawned tasks run their next segment (9B.5). */
        (void)nx_ui_task_poll_turn();
        (void)nx_ui_schedule_execute();
    }

    /* Drain frames pending from hook writes (§5.1: a hook write schedules the
     * next tick).  §5.3: detect runaway hook-driven self-invalidation after
     * N = 50 consecutive input-free frames (provisional), with a diagnostic
     * naming the pending component rather than silent throttling. */
    size_t drained = 0;
    while (nxui_node_alive(nxui_tree_root_node) && nx_ui_dirty_count() > 0) {
        if (drained >= 50) {
            char msg[128];
            nx_ui_component_id culprit = nx_ui_dirty_at(0);
            (void)snprintf(msg, sizeof msg,
                           "ui frame loop exceeded 50 consecutive input-free "
                           "frames (runaway update loop); pending component "
                           "ctx %llu",
                           (unsigned long long)culprit);
            nx_panic_cstr(msg, "<nxr-ui>", 0);
        }
        (void)nx_ui_schedule_execute();
        drained++;
    }

    /* Shutdown (provisional §13.2: shutdown = program exit / host
     * termination): unmount the root tree, cancelling task scopes, clearing
     * hooks, and dropping handler handles and state slots (§8.1 ordering);
     * then drain every task scope (9B.5). */
    nx_ui_tree_shutdown();
    nxui_running = false;
    return ret;
}

/* Graph-only cleanup.  The existing runtime intentionally retains context and
 * state arena records; these hooks remove dependency references so a future
 * unmount/slot teardown can use them without retaining dead graph edges. */
void nx_ui_dependency_remove_component(nx_ui_component_id ctx) {
    for (size_t i = 0; i < nxui_render_stack.len; i++) {
        if (nxui_render_stack.items[i].ctx == ctx) {
            nx_panic_cstr("cannot remove a component during its render",
                          "<nxr-ui>", 0);
        }
    }
    nxui_id_set_remove(&nxui_dirty, ctx);
    for (size_t i = 0; i < nxui_states.len; i++) {
        nxui_id_set_remove(&nxui_states.items[i].readers, ctx);
    }
    for (size_t i = 0; i < nxui_reads.len;) {
        if (nxui_reads.items[i].ctx != ctx) {
            i++;
            continue;
        }
        nxui_id_set_free(&nxui_reads.items[i].reads);
        if (i + 1 < nxui_reads.len) {
            memmove(&nxui_reads.items[i], &nxui_reads.items[i + 1],
                    (nxui_reads.len - i - 1) * sizeof(nx_ui_read_rec));
        }
        nxui_reads.len--;
    }
}

void nx_ui_dependency_remove_state(nx_ui_state_id state) {
    nx_ui_state_rec *rec = nxui_state(state);
    for (size_t i = 0; i < nxui_reads.len; i++) {
        nxui_id_set_remove(&nxui_reads.items[i].reads, state);
    }
    for (size_t i = 0; i < nxui_render_stack.len; i++) {
        nxui_id_set_remove(&nxui_render_stack.items[i].reads, state);
    }
    nxui_id_set_free(&rec->readers);
}

/* -- handlers and hooks --------------------------------------------------- */

uint64_t nx_ui_handler_new(nx_ui_thunk thunk) {
    nxui_handlers.items = nxui_grow(nxui_handlers.items, &nxui_handlers.cap,
                                    nxui_handlers.len,
                                    sizeof(nx_ui_handler_rec));
    nxui_handlers.items[nxui_handlers.len++].thunk = thunk;
    return (uint64_t)nxui_handlers.len;
}

/* -- erased handler table (ADR-0020 Option C / STATE_MODEL §14.1) --------- */

uint64_t nx_ui_href_pack(nx_ui_href href) {
    return ((uint64_t)href.gen << 32) | (uint64_t)href.idx;
}

nx_ui_href nx_ui_href_unpack(uint64_t handle) {
    nx_ui_href href;
    href.idx = (uint32_t)(handle & 0xFFFFFFFFu);
    href.gen = (uint32_t)(handle >> 32);
    return href;
}

static NX_NORETURN void nxui_handler_stale(const char *what) {
    char msg[128];
    /* ADR-0020/§14.1: a stale handle is a detected contract violation
     * (panic + abort, ADR-0005), never undefined behavior. */
    (void)snprintf(msg, sizeof msg, "handler %s after replace/drop (stale handle)",
                   what);
    nx_panic_cstr(msg, "<nxr-ui>", 0);
}

/* Resolve a handle to its slot.  Returns NULL when the handle is null, out of
 * range, dead, or carries an outdated generation. */
static nx_ui_hslot *nxui_hslot_try(uint64_t handle) {
    nx_ui_href href = nx_ui_href_unpack(handle);
    if (href.idx == 0 || (size_t)href.idx > nxui_hslots.len) {
        return NULL;
    }
    nx_ui_hslot *slot = &nxui_hslots.items[href.idx - 1];
    if (!slot->live || slot->gen != href.gen) {
        return NULL;
    }
    return slot;
}

static nx_ui_hslot *nxui_hslot(uint64_t handle, const char *what) {
    nx_ui_hslot *slot = nxui_hslot_try(handle);
    if (slot == NULL) {
        nxui_handler_stale(what);
    }
    return slot;
}

static void nxui_hslot_push_free(size_t idx) {
    if (nxui_hslots.nfree == nxui_hslots.free_cap) {
        size_t next = nxui_hslots.free_cap == 0 ? 8 : nxui_hslots.free_cap * 2;
        nxui_hslots.free_idx = nx_realloc(nxui_hslots.free_idx,
                                          next * sizeof(size_t));
        nxui_hslots.free_cap = next;
    }
    nxui_hslots.free_idx[nxui_hslots.nfree++] = idx;
}

/* Release one reference.  The final release runs the environment drop glue
 * exactly once, frees the environment, marks the slot dead and advances the
 * generation BEFORE the slot can be reused (STATE_MODEL §14.1). */
static void nxui_hslot_release(size_t idx) {
    nx_ui_hslot *slot = &nxui_hslots.items[idx];
    if (slot->refs == 0) {
        nx_panic_cstr("ui handler reference count underflow", "<nxr-ui>", 0);
    }
    slot->refs -= 1;
    if (slot->refs > 0) {
        return;
    }
    /* Final release: take ownership of the entry state, then tear it down so
     * reentrant runtime access during the drop glue cannot observe a
     * half-released entry. */
    nx_ui_erased_drop drop = slot->drop;
    void *env = slot->env;
    slot->live = false;
    slot->call = NULL;
    slot->drop = NULL;
    slot->env = NULL;
    slot->env_size = 0;
    slot->refs = 0;
    /* Generation must not wrap: a slot at UINT32_MAX is retired for good
     * rather than reused, so an old handle can never become valid again. */
    bool reusable = slot->gen < UINT32_MAX;
    if (reusable) {
        slot->gen += 1;
    }
    if (drop != NULL) {
        /* The glue may create/release handlers and grow the table; `idx`
         * stays valid and is not on the free list yet, so it cannot be
         * reused underneath us. */
        drop(env);
    }
    nx_free(env);
    if (reusable) {
        nxui_hslot_push_free(idx);
    }
}

uint64_t nx_ui_handler_new_erased(nx_ui_erased_call call,
                                  nx_ui_erased_drop drop_fn,
                                  const void *env, size_t env_size) {
    if (call == NULL) {
        nx_panic_cstr("ui handler adapter must not be null", "<nxr-ui>", 0);
    }
    if (env_size > 0 && env == NULL) {
        nx_panic_cstr("ui handler new with a null environment and a nonzero size",
                      "<nxr-ui>", 0);
    }
    size_t idx;
    nx_ui_hslot *slot;
    if (nxui_hslots.nfree > 0) {
        idx = nxui_hslots.free_idx[--nxui_hslots.nfree];
        slot = &nxui_hslots.items[idx];
    } else {
        nxui_hslots.items = nxui_grow(nxui_hslots.items, &nxui_hslots.cap,
                                      nxui_hslots.len, sizeof(nx_ui_hslot));
        idx = nxui_hslots.len++;
        slot = &nxui_hslots.items[idx];
        slot->gen = 1; /* a fresh slot starts its generation sequence */
    }
    /* The runtime owns the environment: copy it out of generated code's
     * render-stack local (design-b §4.1 dangling-env fix). */
    void *copy = NULL;
    if (env_size > 0) {
        copy = nx_alloc(env_size);
        memcpy(copy, env, env_size);
    }
    slot->call = call;
    slot->drop = drop_fn;
    slot->async_spawn = NULL;
    slot->env = copy;
    slot->env_size = env_size;
    slot->refs = 1;
    slot->live = true;
    nx_ui_href href;
    href.idx = (uint32_t)(idx + 1);
    href.gen = slot->gen;
    return nx_ui_href_pack(href);
}

uint64_t nx_ui_handler_new_erased_async(nx_ui_async_spawn_adapter spawn,
                                        nx_ui_erased_drop drop_fn,
                                        const void *env, size_t env_size) {
    if (spawn == NULL) {
        nx_panic_cstr("ui handler async spawn adapter must not be null",
                      "<nxr-ui>", 0);
    }
    if (env_size > 0 && env == NULL) {
        nx_panic_cstr("ui handler new with a null environment and a nonzero size",
                      "<nxr-ui>", 0);
    }
    size_t idx;
    nx_ui_hslot *slot;
    if (nxui_hslots.nfree > 0) {
        idx = nxui_hslots.free_idx[--nxui_hslots.nfree];
        slot = &nxui_hslots.items[idx];
    } else {
        nxui_hslots.items = nxui_grow(nxui_hslots.items, &nxui_hslots.cap,
                                      nxui_hslots.len, sizeof(nx_ui_hslot));
        idx = nxui_hslots.len++;
        slot = &nxui_hslots.items[idx];
        slot->gen = 1; /* a fresh slot starts its generation sequence */
    }
    /* The runtime owns the environment copy, same as the sync form. */
    void *copy = NULL;
    if (env_size > 0) {
        copy = nx_alloc(env_size);
        memcpy(copy, env, env_size);
    }
    slot->call = NULL; /* async slots are never invoked through the sync path */
    slot->drop = drop_fn;
    slot->async_spawn = spawn;
    slot->env = copy;
    slot->env_size = env_size;
    slot->refs = 1;
    slot->live = true;
    nx_ui_href href;
    href.idx = (uint32_t)(idx + 1);
    href.gen = slot->gen;
    return nx_ui_href_pack(href);
}

uint64_t nx_ui_handler_retain(uint64_t handle) {
    nx_ui_hslot *slot = nxui_hslot(handle, "retain");
    slot->refs += 1;
    return handle;
}

static void nxui_handler_call_impl(uint64_t handle, void *event_ptr,
                                   size_t event_size,
                                   nx_ui_erased_drop event_drop) {
    nx_ui_hslot *slot = nxui_hslot_try(handle);
    if (slot == NULL) {
        /* §14.1: the runtime owns the event payload and must drop it with
         * its type-specific glue before panicking. */
        if (event_drop != NULL) {
            event_drop(event_ptr);
        }
        nxui_handler_stale("call");
    }
    /* Async slots are never invocable through the synchronous path; the
     * event dispatcher routes them to nx_ui_handler_spawn (ADR-0056). */
    if (slot->async_spawn != NULL) {
        if (event_drop != NULL) {
            event_drop(event_ptr);
        }
        nx_panic_cstr("ui handler call invoked on an async handler",
                      "<nxr-ui>", 0);
    }
    nx_ui_erased_call call = slot->call;
    void *env = slot->env;
    nx_ui_href href = nx_ui_href_unpack(handle);
    /* Temporary retain across the adapter invocation: a reentrant
     * replace/drop from inside the adapter cannot reclaim the environment
     * under the running call (design-b §5.2/§5.3). */
    slot->refs += 1;
    call(env, event_ptr, event_size);
    /* Reacquire by index: the adapter may have grown the table.  The
     * temporary reference guarantees this slot was not reused. */
    nxui_hslot_release((size_t)href.idx - 1);
}

static void nxui_handler_spawn_impl(uint64_t handle, void *event_ptr,
                                    size_t event_size, uint64_t instance_ctx,
                                    nx_ui_erased_drop event_drop) {
    nx_ui_hslot *slot = nxui_hslot_try(handle);
    if (slot == NULL) {
        /* §14.1: the runtime owns the event payload and must drop it with
         * its type-specific glue before panicking. */
        if (event_drop != NULL) {
            event_drop(event_ptr);
        }
        nxui_handler_stale("spawn");
    }
    /* Synchronous slots are never invocable through the async path either
     * (defense in depth; the dispatcher picks by slot kind). */
    nx_ui_async_spawn_adapter spawn = slot->async_spawn;
    if (spawn == NULL) {
        if (event_drop != NULL) {
            event_drop(event_ptr);
        }
        nx_panic_cstr("ui handler spawn invoked on a synchronous handler",
                      "<nxr-ui>", 0);
    }
    void *env = slot->env;
    nx_ui_href href = nx_ui_href_unpack(handle);
    /* Temporary retain across the adapter invocation: a reentrant
     * replace/drop from inside the adapter cannot reclaim the environment
     * under the running call (mirrors the sync path). */
    slot->refs += 1;
    spawn(env, event_ptr, event_size, instance_ctx);
    /* Reacquire by index: the adapter may have grown the table.  The
     * temporary reference guarantees this slot was not reused. */
    nxui_hslot_release((size_t)href.idx - 1);
}

void nx_ui_handler_spawn(uint64_t handle, void *event_ptr,
                         size_t event_size, uint64_t instance_ctx,
                         nx_ui_erased_drop event_drop) {
    nxui_handler_spawn_impl(handle, event_ptr, event_size, instance_ctx,
                            event_drop);
}

void nx_ui_handler_call(uint64_t handle, void *event_ptr, size_t event_size) {
    nxui_handler_call_impl(handle, event_ptr, event_size, NULL);
}

void nx_ui_handler_call_with_drop(uint64_t handle, void *event_ptr,
                                  size_t event_size,
                                  nx_ui_erased_drop event_drop) {
    nxui_handler_call_impl(handle, event_ptr, event_size, event_drop);
}

void nx_ui_handler_replace(uint64_t old_handle, uint64_t new_handle) {
    if (old_handle == new_handle) {
        /* Replacing a committed handler with itself transfers nothing and
         * releases nothing; releasing would drop the reference the committed
         * slot still holds. */
        return;
    }
    /* Validate both sides before mutating anything, so a bad `new` handle
     * does not leave the old reference released. */
    (void)nxui_hslot(new_handle, "replace (new)");
    (void)nxui_hslot(old_handle, "replace (old)");
    nx_ui_href old_href = nx_ui_href_unpack(old_handle);
    /* The new handle's already-owned reference becomes the committed one
     * (transfer, not retain); the old committed reference is released. */
    nxui_hslot_release((size_t)old_href.idx - 1);
}

void nx_ui_handler_drop(uint64_t handle) {
    (void)nxui_hslot(handle, "drop");
    nx_ui_href href = nx_ui_href_unpack(handle);
    nxui_hslot_release((size_t)href.idx - 1);
}

void nx_ui_hook(uint64_t ctx, int kind, nx_ui_thunk thunk) {
    /* Legacy §9.3.1 thunk registration: preserve its by-value replacement
     * behavior, without claiming ownership or lifecycle dispatch. */
    for (size_t i = 0; i < nxui_hooks.len; i++) {
        nx_ui_hook_rec *rec = &nxui_hooks.items[i];
        if (rec->ctx == ctx && rec->kind == kind) {
            rec->thunk = thunk;
            return;
        }
    }
    nxui_hooks.items = nxui_grow(nxui_hooks.items, &nxui_hooks.cap,
                                 nxui_hooks.len, sizeof(nx_ui_hook_rec));
    nx_ui_hook_rec *rec = &nxui_hooks.items[nxui_hooks.len++];
    rec->ctx = ctx;
    rec->kind = kind;
    rec->thunk = thunk;
}

static nx_ui_erased_hook_rec *nxui_erased_hook_find(uint64_t ctx, int kind) {
    for (size_t i = 0; i < nxui_erased_hooks.len; i++) {
        nx_ui_erased_hook_rec *rec = &nxui_erased_hooks.items[i];
        if (rec->ctx == ctx && rec->kind == kind) {
            return rec;
        }
    }
    return NULL;
}

/* Release one slot/invocation reference. A detached closure is destroyed
 * only after its final active adapter returns. */
static void nxui_hook_closure_release(nx_ui_hook_closure *closure) {
    if (closure == NULL) {
        return;
    }
    if (closure->refs == 0) {
        nx_panic_cstr("ui hook reference count underflow", "<nxr-ui>", 0);
    }
    closure->refs -= 1;
    if (closure->refs > 0) {
        return;
    }

    nx_ui_erased_drop drop = closure->drop;
    void *env = closure->env;
    closure->adapter = NULL;
    closure->drop = NULL;
    closure->env = NULL;
    closure->env_size = 0;
    if (drop != NULL) {
        /* Drop code may register hooks and grow the table; this detached
         * closure is no longer reachable from a slot. */
        drop(env);
    }
    nx_free(env);
    nx_free(closure);
}

void nx_ui_hook_set_erased(uint64_t ctx, int kind,
                           nx_ui_hook_adapter adapter,
                           nx_ui_erased_drop drop_fn,
                           const void *env, size_t env_size) {
    if (adapter == NULL) {
        nx_panic_cstr("ui hook adapter must not be null", "<nxr-ui>", 0);
    }
    if (env_size > 0 && env == NULL) {
        nx_panic_cstr("ui hook set with a null environment and a nonzero size",
                      "<nxr-ui>", 0);
    }

    /* Copy before replacing the previous slot, so even an input env that
     * aliases the old storage is fully read before its drop callback runs. */
    nx_ui_hook_closure *next = nx_alloc(sizeof(*next));
    next->adapter = adapter;
    next->drop = drop_fn;
    next->env = NULL;
    next->env_size = env_size;
    next->refs = 1; /* the slot owns the initial reference */
    if (env_size > 0) {
        next->env = nx_alloc(env_size);
        memcpy(next->env, env, env_size);
    }

    nx_ui_erased_hook_rec *rec = nxui_erased_hook_find(ctx, kind);
    if (rec == NULL) {
        nxui_erased_hooks.items = nxui_grow(
            nxui_erased_hooks.items, &nxui_erased_hooks.cap,
            nxui_erased_hooks.len, sizeof(nx_ui_erased_hook_rec));
        rec = &nxui_erased_hooks.items[nxui_erased_hooks.len++];
        rec->ctx = ctx;
        rec->kind = kind;
        rec->closure = next;
        return;
    }

    /* Publish the replacement before releasing the old closure. Any reentrant
     * registration performed by its drop glue is a later write and wins. */
    nx_ui_hook_closure *old = rec->closure;
    rec->closure = next;
    nxui_hook_closure_release(old);
}

void nx_ui_hook_invoke(uint64_t ctx, int kind) {
    nx_ui_erased_hook_rec *rec = nxui_erased_hook_find(ctx, kind);
    if (rec == NULL || rec->closure == NULL) {
        return;
    }
    nx_ui_hook_closure *closure = rec->closure;
    nx_ui_hook_adapter adapter = closure->adapter;
    void *env = closure->env;
    /* Temporary retain: adapter may replace/clear this same slot, and the
     * closure/env must remain alive until it returns. */
    closure->refs += 1;
    adapter(env);
    nxui_hook_closure_release(closure);
}

void nx_ui_hook_clear(uint64_t ctx, int kind) {
    nx_ui_erased_hook_rec *rec = nxui_erased_hook_find(ctx, kind);
    if (rec == NULL || rec->closure == NULL) {
        return;
    }
    nx_ui_hook_closure *old = rec->closure;
    rec->closure = NULL;
    nxui_hook_closure_release(old);
}

/* -- inspection ----------------------------------------------------------- */

static const nx_ui_node_rec *nxui_node(uint64_t node) {
    if (!nxui_node_alive(node)) {
        nx_panic_cstr("invalid ui node handle", "<nxr-ui>", 0);
    }
    return &nxui_nodes.items[node - 1];
}

size_t nx_ui_node_count(uint64_t node) {
    const nx_ui_node_rec *rec = nxui_node(node);
    size_t total = 1;
    for (size_t i = 0; i < rec->nchildren; i++) {
        total += nx_ui_node_count(rec->children[i]);
    }
    return total;
}

const char *nx_ui_node_kind(uint64_t node) {
    if (!nxui_node_alive(node)) {
        return NULL;
    }
    return nxui_nodes.items[node - 1].kind;
}

static void nxui_dump_prop(const nx_ui_prop *p) {
    switch (p->kind) {
    case NX_UIV_NONE:
        printf("%s: <none>", p->name);
        break;
    case NX_UIV_STR:
        printf("%s: \"", p->name);
        if (p->v.s.ptr != NULL && p->v.s.len > 0) {
            fwrite(p->v.s.ptr, 1, p->v.s.len, stdout);
        }
        putchar('"');
        break;
    case NX_UIV_F32:
        printf("%s: %.9g", p->name, (double)p->v.f32);
        break;
    case NX_UIV_F64:
        printf("%s: %.17g", p->name, p->v.f64);
        break;
    case NX_UIV_I64:
        printf("%s: %" PRId64, p->name, p->v.i64);
        break;
    case NX_UIV_U64:
        printf("%s: %" PRIu64, p->name, p->v.u64);
        break;
    case NX_UIV_BOOL:
        printf("%s: %s", p->name, p->v.b ? "true" : "false");
        break;
    case NX_UIV_U32:
        printf("%s: %" PRIu32, p->name, p->v.u32);
        break;
    case NX_UIV_NODES:
        /* Children are printed recursively after the property list. */
        break;
    case NX_UIV_HANDLER:
        printf("%s: <handler#%" PRIu64 ">", p->name, p->v.handle);
        break;
    case NX_UIV_STATE:
        printf("%s: <state#%" PRIu64 ">", p->name, p->v.handle);
        break;
    default:
        printf("%s: <?>", p->name);
        break;
    }
}

static void nxui_dump_rec(uint64_t node, size_t depth) {
    const nx_ui_node_rec *rec = nxui_node(node);
    for (size_t i = 0; i < depth; i++) {
        fputs("  ", stdout);
    }
    fputs(rec->kind, stdout);
    putchar('(');
    bool first = true;
    for (size_t i = 0; i < rec->nprops; i++) {
        if (rec->props[i].kind == NX_UIV_NODES) {
            continue;
        }
        if (!first) {
            fputs(", ", stdout);
        }
        first = false;
        nxui_dump_prop(&rec->props[i]);
    }
    putchar(')');
    putchar('\n');
    for (size_t i = 0; i < rec->nchildren; i++) {
        nxui_dump_rec(rec->children[i], depth + 1);
    }
}

void nx_ui_dump(uint64_t node) {
    nxui_dump_rec(node, 0);
    fflush(stdout);
}

int64_t nx_ui_state_update(uint64_t state, size_t size,
                           nx_ui_update_adapter adapter, void *env) {
    nx_ui_state_rec *rec = nxui_state_try(state);
    if (!rec) return 1;
    nxui_check_access(rec);
    if (rec->with_depth) {
        nx_panic_cstr("reentrant ui state write during with", "<nxr-ui>", 0);
    }
    if (rec->size != size) return 2;
    if (!adapter) return 3;
    nxui_check_write_allowed();
    rec->updating = true;
    adapter(env, rec->bytes);
    /* The callback can grow the record arena, but slot bytes stay stable. */
    rec = nxui_state(state);
    rec->updating = false;
    nxui_dirty_mark(rec->ctx);
    return 0;
}
