/*
 * Nexa UI runtime (nxr-ui, minimal tree-only build) — Phase 09 part of
 * docs/ui/UI_LANGUAGE.md §9.3.
 *
 * The C ABI the C backend (nexa-codegen-c) targets for the `ui::*` builtins
 * that HIR lowering emits. Following the nxr-core pattern, this header and
 * its implementation unit are embedded into every generated translation unit
 * that references the UI runtime.
 *
 * Scope of this build (Phase 09 / 9A.1.5): construction and inspection of an
 * in-memory node tree, context/key handles, state slots, handler/hook
 * registration. There is NO reactive update, layout, rendering, or event
 * dispatch — those are 9B/9C/9D. The tree is the observable output: call
 * `nx_ui_dump` on a root node to print it.
 *
 * Handle convention: every opaque `ui` value (`Node`, `Context`, `State<T>`,
 * `Handler<E>`, `Key`) is a `struct { uint64_t h; }` in generated code and
 * crosses this ABI as a plain `uint64_t`. Handles are arena indices (1-based;
 * 0 is the null handle) scoped per arena — pass a handle back only to the
 * family that produced it.
 */
#ifndef NXR_UI_H
#define NXR_UI_H

/* `nx_str`, `nx_vec_raw`, `NXR_API`, … — skipped when nxr_core.h is already
 * part of this translation unit (generated code embeds it first). */
#ifndef NXR_CORE_H
#include "nxr_core.h"
#endif

#ifdef __cplusplus
extern "C" {
#endif

/* Property value kinds carried through `nx_ui_prop`. */
typedef enum {
    NX_UIV_NONE = 0,
    NX_UIV_STR,
    NX_UIV_F32,
    NX_UIV_F64,
    NX_UIV_I64,
    NX_UIV_U64,
    NX_UIV_BOOL,
    NX_UIV_U32,
    /* `Vec<ui::Node>` payload; elements are 1-based node handles stored in
     * an `nx_vec_raw`-shaped header (ptr/len/cap of `uint64_t`). */
    NX_UIV_NODES,
    NX_UIV_HANDLER,
    NX_UIV_STATE
} nx_ui_val_kind;

/* One named element property, packed by generated C in declaration order. */
typedef struct {
    const char *name;
    nx_ui_val_kind kind;
    union {
        nx_str s;
        float f32;
        double f64;
        int64_t i64;
        uint64_t u64;
        bool b;
        uint32_t u32;
        nx_vec_raw nodes;
        uint64_t handle;
    } v;
} nx_ui_prop;

/* Escaping-closure payload handed to `Handler::new` / `ui::__hook_*`.
 * `fn` is the generated closure entry point cast to `uint64_t`; `env` points
 * at the generated closure environment struct (NULL when the closure captures
 * nothing). Invocation through this representation is deliberately NOT
 * implemented here: OQ-UI-16 (how Backend 0 represents an erased escaping
 * closure for calling) stays open, and no runtime path calls these yet. */
typedef struct {
    uint64_t fn;
    void *env;
    size_t env_size;
} nx_ui_thunk;

/* Synchronous, non-escaping adapter for `State::with`.  `env` is the generated
 * closure environment (or NULL), `slot` points at the borrowed payload, and
 * `out` points at storage for the closure's R result.  The adapter is invoked
 * inline by nx_ui_state_with and must not be retained by the runtime. */
typedef void (*nx_ui_with_adapter)(void *env, void *slot, void *out);
typedef void (*nx_ui_update_adapter)(void *env, void *slot);

/* Lifecycle hook kinds (§2.8 / §9.3.1). */
#define NX_UI_HOOK_MOUNT 0
#define NX_UI_HOOK_UPDATE 1
#define NX_UI_HOOK_UNMOUNT 2

/* -- context (§9.1: instance identity is the path of (slot, key) frames) -- */
uint64_t nx_ui_context_root(void);
uint64_t nx_ui_context_child(uint64_t ctx, uint64_t slot, uint64_t key);
uint64_t nx_ui_context_keyed(uint64_t ctx, uint64_t key);

/* -- keys (§4.6) ---------------------------------------------------------- */
uint64_t nx_ui_key_none(void);
uint64_t nx_ui_key_index(uint64_t index);
uint64_t nx_ui_key_from_i64(int64_t value);
uint64_t nx_ui_key_from_str(nx_str value);

/* -- elements (§9.3.2 / §4.7): builds one node; a prop named "children"
 *    with kind NX_UIV_NODES becomes the node's children ------------------- */
uint64_t nx_ui_element(uint64_t ctx, const char *kind, size_t nprops,
                       const nx_ui_prop *props);

/* -- state slots (§9.3.1 `ui::__state_slot`) ----------------------------- */
typedef void (*nx_ui_drop_fn)(void *value);
/* Creates or returns a slot with no registered drop callback. */
uint64_t nx_ui_state_slot(uint64_t ctx, uint64_t ordinal, size_t size);
/* Additive drop-aware registration for drop-bearing payloads. The callback
 * identity and size are fixed for a (ctx, ordinal) slot. */
uint64_t nx_ui_state_slot_with_drop(uint64_t ctx, uint64_t ordinal,
                                    size_t size, nx_ui_drop_fn drop_fn);
bool nx_ui_state_is_fresh(uint64_t state);
/* Size-checked memcpy read/write. Generated code implements
 * `State::replace` as read-into-temporary then write, so no dedicated replace
 * entry point exists. Since 9B.1d this transfers old ownership for supported
 * non-Copy non-enum payloads as well as Copy payloads; structurally non-Copy
 * enums remain rejected by codegen. See docs/ui/STATE_MODEL.md §3. */
void nx_ui_state_read(uint64_t state, void *out, size_t size);
void nx_ui_state_write(uint64_t state, const void *value, size_t size);
/* Drop the previous initialized payload (when registered) before copying the
 * incoming owned representation. Intended for non-Copy State::set only. */
void nx_ui_state_write_drop(uint64_t state, const void *value, size_t size);
/* Synchronous shared borrow for `State::with` (Copy and supported non-Copy
 * non-enum payloads since 9B.1d; structurally non-Copy enums remain gated).
 * Returns 0 on success and nonzero for an invalid handle/size or missing
 * required adapter/output pointer.  A same-slot write from the adapter is a
 * forbidden reentrant mutation and panics, as required by STATE_MODEL §3. */
int64_t nx_ui_state_update(uint64_t state, size_t size, nx_ui_update_adapter adapter, void *env);
int64_t nx_ui_state_with(uint64_t state, size_t size,
                         nx_ui_with_adapter adapter,
                         void *env, void *out);

/* -- handlers (§9.3.5 rule H: `ui::Handler::new`) ------------------------ */
uint64_t nx_ui_handler_new(nx_ui_thunk thunk);

/* -- lifecycle hooks (§9.3.1 `ui::__hook_*`) ----------------------------- */
void nx_ui_hook(uint64_t ctx, int kind, nx_ui_thunk thunk);

/* -- inspection (test/preview observable output) ------------------------- */
/* Number of nodes in the subtree rooted at `node` (1 for a leaf). */
size_t nx_ui_node_count(uint64_t node);
/* Kind name of a node (static string; NULL for handle 0). */
const char *nx_ui_node_kind(uint64_t node);
/* Recursive indented dump of the subtree to stdout, one node per line,
 * e.g. `Column(gap: 4)` — followed by a newline after the root. */
void nx_ui_dump(uint64_t node);

#ifdef __cplusplus
}
#endif
#endif /* NXR_UI_H */
