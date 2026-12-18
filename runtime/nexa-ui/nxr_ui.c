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
 *  - Handler/hook thunks are stored, never invoked (OQ-UI-16 stays open).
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

typedef struct {
    uint64_t ctx;
    uint64_t ordinal;
    uint8_t *bytes;
    size_t size;
    bool fresh;
    bool initialized;
    nx_ui_drop_fn drop_fn;
    /* Number of active shared `with` borrows on this slot.  Reads and nested
     * `with` calls are allowed; writes while this is nonzero are rejected. */
    size_t with_depth;
    bool updating;
    bool dropping;
} nx_ui_state_rec;

typedef struct {
    nx_ui_thunk thunk;
} nx_ui_handler_rec;

typedef struct {
    uint64_t ctx;
    int kind;
    nx_ui_thunk thunk;
} nx_ui_hook_rec;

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

static struct {
    nx_ui_handler_rec *items;
    size_t len;
    size_t cap;
} nxui_handlers;

static struct {
    nx_ui_hook_rec *items;
    size_t len;
    size_t cap;
} nxui_hooks;

static void *nxui_grow(void *items, size_t *cap, size_t len, size_t elem) {
    if (len < *cap) {
        return items;
    }
    size_t next = (*cap == 0) ? 8 : (*cap * 2);
    void *p = nx_realloc(items, next * elem);
    *cap = next;
    return p;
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

void nx_ui_state_read(uint64_t state, void *out, size_t size) {
    nx_ui_state_rec *rec = nxui_state(state);
    nxui_check_access(rec);
    if (rec->size != size) {
        nx_panic_cstr("ui state read with mismatched size", "<nxr-ui>", 0);
    }
    if (size > 0) {
        memcpy(out, rec->bytes, size);
    }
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
    if (size > 0) {
        memcpy(rec->bytes, value, size);
    }
    rec->initialized = true;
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

    rec->with_depth++;
    /* The adapter runs inline and cannot retain either pointer.  Reacquire
     * the record afterwards: a closure may create another slot, growing the
     * state arena and invalidating the old record pointer (not the bytes). */
    adapter(env, rec->bytes, out);
    rec = nxui_state(state);
    rec->with_depth--;
    return 0;
}

/* -- handlers and hooks --------------------------------------------------- */

uint64_t nx_ui_handler_new(nx_ui_thunk thunk) {
    nxui_handlers.items = nxui_grow(nxui_handlers.items, &nxui_handlers.cap,
                                    nxui_handlers.len,
                                    sizeof(nx_ui_handler_rec));
    nxui_handlers.items[nxui_handlers.len++].thunk = thunk;
    return (uint64_t)nxui_handlers.len;
}

void nx_ui_hook(uint64_t ctx, int kind, nx_ui_thunk thunk) {
    /* §9.3.1: a render's closure replaces the instance's stored hook of
     * that kind; hooks are never invoked in this build. */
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
    rec->updating = true;
    adapter(env, rec->bytes);
    /* The callback can grow the record arena, but slot bytes stay stable. */
    nxui_state(state)->updating = false;
    return 0;
}
