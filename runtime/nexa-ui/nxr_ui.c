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

/* -- arenas --------------------------------------------------------------- */

typedef struct {
    const char *kind;
    uint64_t ctx;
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
    nx_ui_erased_call call; /* per-closure adapter; NULL when dead */
    nx_ui_erased_drop drop; /* env drop glue, or NULL (no owned fields) */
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
    nxui_ctxs.items = nxui_grow(nxui_ctxs.items, &nxui_ctxs.cap, nxui_ctxs.len,
                                sizeof(nx_ui_ctx_rec));
    nx_ui_ctx_rec *rec = &nxui_ctxs.items[nxui_ctxs.len++];
    rec->parent = ctx;
    rec->slot = slot;
    rec->key = key;
    return (uint64_t)nxui_ctxs.len;
}

uint64_t nx_ui_context_keyed(uint64_t ctx, uint64_t key) {
    nxui_ctxs.items = nxui_grow(nxui_ctxs.items, &nxui_ctxs.cap, nxui_ctxs.len,
                                sizeof(nx_ui_ctx_rec));
    nx_ui_ctx_rec *rec = &nxui_ctxs.items[nxui_ctxs.len++];
    rec->parent = ctx;
    rec->slot = 0;
    rec->key = key;
    return (uint64_t)nxui_ctxs.len;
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
    rec->kind = kind;
    rec->ctx = ctx;
    rec->nprops = nprops;
    rec->props = NULL;
    rec->children = NULL;
    rec->nchildren = 0;

    if (nprops > 0) {
        rec->props = nx_alloc(nprops * sizeof(nx_ui_prop));
        for (size_t i = 0; i < nprops; i++) {
            rec->props[i] = props[i];
            if (props[i].kind == NX_UIV_NODES &&
                props[i].name != NULL &&
                strcmp(props[i].name, "children") == 0) {
                if (props[i].v.nodes.len > 0 && props[i].v.nodes.ptr != NULL) {
                    rec->nchildren = props[i].v.nodes.len;
                    rec->children =
                        nx_alloc(rec->nchildren * sizeof(uint64_t));
                    memcpy(rec->children, props[i].v.nodes.ptr,
                           rec->nchildren * sizeof(uint64_t));
                }
            }
        }
    }
    return (uint64_t)nxui_nodes.len;
}

/* -- state ---------------------------------------------------------------- */

static uint64_t nxui_state_slot_register(uint64_t ctx, uint64_t ordinal,
                                         size_t size, nx_ui_drop_fn drop_fn) {
    for (size_t i = 0; i < nxui_states.len; i++) {
        nx_ui_state_rec *rec = &nxui_states.items[i];
        if (rec->ctx == ctx && rec->ordinal == ordinal) {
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
    return &nxui_states.items[state - 1];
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
    nxui_dirty_mark(rec->ctx);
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
    nxui_dirty_mark(rec->ctx);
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
        if (!nxui_id_set_contains(&relevant, state->ctx)) {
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
    if (node == 0 || node > nxui_nodes.len) {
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
    if (node == 0 || node > nxui_nodes.len) {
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
