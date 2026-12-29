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
 * crosses this ABI as a plain `uint64_t`. Most handles are arena indices
 * (1-based; 0 is the null handle) scoped per arena — pass a handle back only
 * to the family that produced it.  Handles returned by
 * `nx_ui_handler_new_erased` additionally carry a generation counter in their
 * upper 32 bits (ADR-0020 / STATE_MODEL §14.1); they are opaque integers and
 * must go back to the handler entry points, not into index arithmetic.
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

/* LEGACY escaping-closure payload handed to `Handler::new` / `ui::__hook_*`.
 * `fn` is the generated closure entry point cast to `uint64_t`; `env` points
 * at the generated closure environment struct (NULL when the closure captures
 * nothing).  OQ-UI-16 is resolved by ADR-0020: this thunk is not a callable
 * ownership representation (its `env` dangles after render returns and `fn`
 * is per-closure typed), so it is retained only for pre-ADR-0020 codegen and
 * no runtime path invokes or drops it.  The callable representation is the
 * erased handle table below. */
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

/* -- dependency-tracking identities ---------------------------------------
 *
 * The current C runtime has one arena per embedded UI runtime.  These are
 * stable, arena-local handles rather than pointers: a component id identifies
 * an entry in the context arena (whose parent/slot/key frames form the full
 * instance path), and a state id identifies an entry in the state arena
 * (whose ctx/ordinal fields form the logical StateId).  Keeping the handles
 * as keys lets later write-side invalidation resolve a slot's readers in
 * constant time without exposing arena pointers in generated code. */
typedef uint64_t nx_ui_component_id;
typedef uint64_t nx_ui_state_id;

/* -- context (§9.1: instance identity is the path of (slot, key) frames) -- */
uint64_t nx_ui_context_root(void);
uint64_t nx_ui_context_child(uint64_t ctx, uint64_t slot, uint64_t key);
uint64_t nx_ui_context_keyed(uint64_t ctx, uint64_t key);

/* -- context tree navigation (STATE_MODEL §5 / 9B.3c-1) ------------------
 *
 * Minimal parent-chain access for schedule computation.  Context records
 * already store the parent/slot/key frames; these entry points expose the
 * tree edges without leaking arena pointers.  The context arena is a forest
 * (each record links to its parent; a root's parent is 0). */
/* True when `ctx` is a live 1-based context-arena handle. */
bool nx_ui_context_is_valid(uint64_t ctx);
/* Parent frame of `ctx`; 0 for the root context and for invalid handles
 * (use `nx_ui_context_is_valid` to distinguish the two). */
uint64_t nx_ui_context_parent(uint64_t ctx);
/* Distance of `ctx` from its root in frames: the root has depth 0, its
 * children depth 1, and so on.  An ancestor always has a strictly smaller
 * depth than its descendants.  Returns 0 for invalid handles. */
size_t nx_ui_context_depth(uint64_t ctx);

/* -- keys (§4.6) ---------------------------------------------------------- */
uint64_t nx_ui_key_none(void);
uint64_t nx_ui_key_index(uint64_t index);
uint64_t nx_ui_key_from_i64(int64_t value);
uint64_t nx_ui_key_from_str(nx_str value);

/* -- elements (§9.3.2 / §4.7): builds one node; a prop named "children"
 *    with kind NX_UIV_NODES becomes the node's children.  Live erased
 *    handler handles (`gen != 0`) are retained for the lifetime of the node
 *    and released when the detached node is freed by schedule execution;
 *    legacy thunk handles (`gen == 0`) are left unretained/undropped. ---- */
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
/* Internal fresh-slot initialization. This is distinct from a state write:
 * component initialization may occur inside render, does not dirty the owner,
 * and is permitted by the render-purity rule. Generated code calls this only
 * after nx_ui_state_is_fresh returns true. */
void nx_ui_state_initialize(uint64_t state, const void *value, size_t size);
/* Size-checked memcpy read/write. Generated code implements
 * `State::replace` as read-into-temporary then write, so no dedicated replace
 * entry point exists. Since 9B.1d this transfers old ownership for supported
 * non-Copy non-enum payloads as well as Copy payloads; structurally non-Copy
 * enums remain rejected by codegen. User writes during render panic. See
 * docs/ui/STATE_MODEL.md §3. */
/* `nx_ui_state_read` records a render dependency when a component render is
 * active.  The untracked form is for ownership-transfer internals such as
 * State::replace, whose old-value copy is not one of §4.1's get/get_clone/with
 * dependency-read operations.  Both forms preserve the existing size checks
 * and value-return behavior. */
void nx_ui_state_read(uint64_t state, void *out, size_t size);
void nx_ui_state_read_untracked(uint64_t state, void *out, size_t size);
/* Successful set/write, replace (read-untracked + write), and update calls
 * dirty only the slot's owning component unconditionally; no value comparison
 * is performed. User writes and updates during an active component render
 * panic. The internal fresh-slot initializer above is the exception. */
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

/* -- render dependency collection (STATE_MODEL §4) ------------------------
 *
 * A component render pushes an independent temporary read set.  Reads record
 * only into the top frame; commit atomically replaces that component's
 * committed read set and maintains the reverse reader index.  Abort discards
 * the temporary set and leaves the previous committed graph untouched.
 * Nested components therefore attribute reads to their own innermost ctx. */
void nx_ui_render_begin(nx_ui_component_id ctx);
void nx_ui_render_commit(nx_ui_component_id ctx);
void nx_ui_render_abort(nx_ui_component_id ctx);

/* Read-only inspection of the committed graph.  Unknown/empty sets have count
 * zero; membership queries return false.  These functions do not record reads. */
size_t nx_ui_dependency_read_count(nx_ui_component_id ctx);
bool nx_ui_dependency_has_read(nx_ui_component_id ctx, nx_ui_state_id state);
size_t nx_ui_dependency_reader_count(nx_ui_state_id state);
bool nx_ui_dependency_has_reader(nx_ui_state_id state, nx_ui_component_id ctx);

/* Pending owner-dirty set (STATE_MODEL §5).  The set is deduplicated.  The
 * `at` function returns 0 for an out-of-range index; `take` removes one
 * component when its render attempt begins and reports whether it was queued.
 * Querying/consuming the set never starts a render or schedules host work. */
size_t nx_ui_dirty_count(void);
bool nx_ui_dirty_is_dirty(nx_ui_component_id ctx);
nx_ui_component_id nx_ui_dirty_at(size_t index);
bool nx_ui_dirty_take(nx_ui_component_id ctx);

/* -- re-render schedule computation (STATE_MODEL §5 / 9B.3c-1) -----------
 *
 * Pure computation over the current pending owner-dirty set (9B.3b), the
 * committed reader index (9B.3a), and the context tree.  Writes the
 * ordered schedule — the component handles to re-render at the next host
 * frame tick — into `out` (at most `cap` handles) and returns the total
 * number of schedule entries; pass `out == NULL` or `cap == 0` to query
 * the size only.
 *
 * Schedule contents (STATE_MODEL §5, §11): every pending dirty owner, plus
 * each committed reader of a slot owned by a dirty owner that parent
 * reconciliation does not already reach (no proper ancestor in the
 * dirty-union-candidate set).  Ordering is deterministic tree order:
 * ascending depth (parents before children), ties broken by context-arena
 * creation index.
 *
 * The function does not mutate the dirty set, the dependency graph, or the
 * tree, and makes no render calls: executing the schedule (rendering each
 * scheduled ctx, replacing its subtree) is 9B.3c-2 below.  The frame boundary
 * itself — calling this at each host frame tick — belongs to 9B.4's
 * `ui::run`. */
size_t nx_ui_schedule_compute(nx_ui_component_id *out, size_t cap);

/* -- re-render schedule execution (STATE_MODEL §5, §8, §11 / 9B.3c-2) ----
 * Declared after `nx_ui_erased_drop` below. */

/* Graph-only cleanup entry points for a future unmount/slot-destruction
 * path.  They remove all committed and in-flight references without destroying
 * context records, state payloads, or arena storage; actual lifecycle teardown
 * remains 9B.4 work. */
void nx_ui_dependency_remove_component(nx_ui_component_id ctx);
void nx_ui_dependency_remove_state(nx_ui_state_id state);

/* -- handlers (§9.3.5 rule H: `ui::Handler::new`) ------------------------ */
/* LEGACY thunk form (pre-ADR-0020 codegen, design-b §4.1).  Stores the
 * 24-byte thunk by value and never invokes or drops it; the `env` pointer it
 * stores is a render-stack local and dangles (design-b §4.1).  Kept
 * unchanged so existing codegen and its tests keep working; 9B.2-impl-b
 * replaces its call sites with the erased form below. */
uint64_t nx_ui_handler_new(nx_ui_thunk thunk);

/* -- erased escaping closures (ADR-0020 Option C, STATE_MODEL §14.1) ----
 *
 * `Handler<E>` is an integer handle encoding a packed `(idx, gen)` pair into
 * a UI-executor-local table.  Each slot is
 *
 *     { call, drop_fn, env, env_size, gen, refs, live }
 *
 * and owns a heap copy of the closure environment, which is what fixes the
 * dangling-env bug: generated code still passes `&stack_local` plus
 * `sizeof(env)`; the runtime copies it and owns the copy.
 *
 * Handle arithmetic: 0 is the null handle; a live handle is
 * `((uint64_t)gen << 32) | idx` with a 1-based `idx`.  Handles are opaque:
 * generated code stores the `uint64_t` and passes it back, never decoding it.
 *
 * Ownership rules (STATE_MODEL §14.1):
 *  - `nx_ui_handler_new_erased` copies the environment, creates a live slot
 *    with `refs == 1`, and returns the owner's handle.
 *  - `nx_ui_handler_retain` adds one reference (`Handler::clone`; no
 *    allocation) and returns the same handle.
 *  - `nx_ui_handler_call` checks `live && gen`, takes a temporary reference
 *    across the adapter invocation, then releases it.  A stale handle (entry
 *    already released and reclaimed, generation advanced) is a contract
 *    violation: the adapter is NOT invoked, the process panics and aborts
 *    (ADR-0005).  The temporary reference is what makes a reentrant
 *    replace/drop from inside the adapter safe.
 *  - `nx_ui_handler_new_erased_async` creates an async sibling slot
 *    (ADR-0056, impl-2): the stored adapter runs at event time and spawns
 *    the handler frame on the owning instance's task scope; the event
 *    dispatcher selects it from the node's `owner_ctx`.  The frame owns the
 *    moved event value and drops it exactly once; the spawned task is a
 *    scoped child of the instance and is cancelled with it on unmount.
 *  - `nx_ui_handler_replace(old, new)` transfers the caller's already-owned
 *    reference for `new` into the committed slot and releases exactly the old
 *    committed reference.  Outstanding retained clones of `old` stay valid;
 *    `replace(h, h)` is a no-op.
 *  - `nx_ui_handler_drop` releases one reference.  The final release runs the
 *    environment drop glue exactly once, frees the environment, marks the
 *    slot dead, and advances the slot generation before the slot is reusable.
 *
 * The table, the (non-atomic) reference counts and dispatch are confined to
 * the UI executor (ADR-0020; X-29 stays blocked).  Reference counts are
 * intentionally not atomic. */

/* Adapter: erases a per-closure typed `static R nx_fn_closure_N(nx_cl_N*, E)`
 * to a uniform call ABI.  `env` is the runtime-owned environment copy,
 * `event_ptr` the caller-owned event payload, `event_size` its size in bytes
 * (ABI metadata; it is forwarded, not validated against a stored type). */
typedef void (*nx_ui_erased_call)(void *env, void *event_ptr,
                                  size_t event_size);
/* Async adapter: the erased form of a rule-H async handler
 * (`|E| -> Future<()>`, ADR-0056).  Invoked at event time with the
 * runtime-owned environment copy, the event payload pointer, its size and
 * the owning component instance's context (`owner_ctx` of the event
 * target's node).  The adapter constructs the handler's future from the
 * event and spawns it on that instance's task scope (it does NOT poll the
 * future inline); a second event while a first task is pending spawns a
 * second task. */
typedef void (*nx_ui_async_spawn_adapter)(void *env, void *event_ptr,
                                          size_t event_size,
                                          uint64_t instance_ctx);
/* Environment drop glue: field-wise drop of the owned captures.  MAY be NULL
 * when the environment owns nothing.  Runs exactly once, at final release,
 * before the environment bytes are freed. */
typedef void (*nx_ui_erased_drop)(void *env);

/* Packed handle shape (§14.1).  Not part of the generated-code surface; the
 * runtime exposes pack/unpack so codegen only ever handles a `uint64_t`. */
typedef struct {
    uint32_t idx; /* 1-based slot index; 0 is the null handle */
    uint32_t gen; /* slot generation; advances at final release */
} nx_ui_href;

uint64_t nx_ui_href_pack(nx_ui_href href);
nx_ui_href nx_ui_href_unpack(uint64_t handle);

/* Create: heap-copies `env` (size `env_size`; `env == NULL` with
 * `env_size == 0` is the capture-less case), records the adapter and drop
 * glue, and returns a live handle with one reference. */
uint64_t nx_ui_handler_new_erased(nx_ui_erased_call call,
                                  nx_ui_erased_drop drop_fn,
                                  const void *env, size_t env_size);
/* Create an ASYNC erased handler (ADR-0056, 13C-pending-future-impl-2):
 * heap-copies `env`, records the async spawn adapter and drop glue, and
 * returns a live handle with one reference.  The slot is stored in the same
 * table as sync handlers; `nx_ui_handler_call` on an async slot and
 * `nx_ui_handler_spawn` on a sync slot are contract violations (panic +
 * abort, ADR-0005). */
uint64_t nx_ui_handler_new_erased_async(nx_ui_async_spawn_adapter spawn,
                                        nx_ui_erased_drop drop_fn,
                                        const void *env, size_t env_size);
/* `Handler::clone`: add one reference, return the same handle. */
uint64_t nx_ui_handler_retain(uint64_t handle);
/* Invoke the adapter with the runtime-owned environment and the event.
 * Panics + aborts on a stale handle, without invoking the adapter. */
void nx_ui_handler_call(uint64_t handle, void *event_ptr, size_t event_size);
/* Stale-safe variant used where the runtime owns a droppable event payload:
 * on a stale handle `event_drop(event_ptr)` runs first, then the panic +
 * abort (STATE_MODEL §14.1).  `event_drop` may be NULL (payload holds no
 * owned fields). */
void nx_ui_handler_call_with_drop(uint64_t handle, void *event_ptr,
                                  size_t event_size,
                                  nx_ui_erased_drop event_drop);
/* Invoke an ASYNC handler slot (ADR-0056): the spawn adapter is called at
 * event time with the owning instance's context; the handler frame runs on
 * the instance's task scope on a later turn.  Mirrors
 * `nx_ui_handler_call_with_drop`: on a stale handle `event_drop(event_ptr)`
 * runs first, then the panic + abort.  Panics + aborts on a handle that
 * names a synchronous slot (contract violation).  `event_drop` may be NULL. */
void nx_ui_handler_spawn(uint64_t handle, void *event_ptr,
                         size_t event_size, uint64_t instance_ctx,
                         nx_ui_erased_drop event_drop);
/* Release the old committed reference and adopt `new` as committed. */
void nx_ui_handler_replace(uint64_t old_handle, uint64_t new_handle);
/* Release one reference; the final release runs drop glue and frees. */
void nx_ui_handler_drop(uint64_t handle);

/* -- lifecycle hooks (§9.3.1 `ui::__hook_*`) ----------------------------- */
/* LEGACY thunk form. Kept for source/ABI compatibility; it stores the thunk
 * by value but does not own its env, invoke it, or drop it. New codegen uses
 * the erased-env form below. */
void nx_ui_hook(uint64_t ctx, int kind, nx_ui_thunk thunk);

/* Zero-argument lifecycle-hook adapter. Hooks have no event parameter; the
 * adapter converts the erased runtime-owned env back to its closure type. */
typedef void (*nx_ui_hook_adapter)(void *env);

/* Erased-env lifecycle hooks, keyed by the stable (ctx, kind) pair (no
 * generation handle is needed). The runtime copies env_size bytes at
 * registration, so generated code may pass a stack-local environment. A
 * non-NULL drop_fn receives that owned copy exactly once when replaced or
 * cleared. Replacement installs the new closure and releases the old one.
 *
 * Invoke runs synchronously. The runtime keeps a temporary retain across the
 * adapter, so replacement/clear of the same key from inside the adapter is
 * safe and defers the old env drop until the invocation returns. Invoking an
 * empty slot and clearing an empty slot are no-ops. */
void nx_ui_hook_set_erased(uint64_t ctx, int kind,
                           nx_ui_hook_adapter adapter,
                           nx_ui_erased_drop drop_fn,
                           const void *env, size_t env_size);
void nx_ui_hook_invoke(uint64_t ctx, int kind);
void nx_ui_hook_clear(uint64_t ctx, int kind);

/* -- re-render schedule execution (STATE_MODEL §5, §8, §11 / 9B.3c-2) ----
 *
 * Executes the schedule computed by `nx_ui_schedule_compute` for one logical
 * frame tick:
 *   1. Renders each scheduled component in schedule order (skipping entries
 *      covered by an ancestor already re-rendered this frame — §11 rule 6).
 *      Pending dirty bits are taken at render-attempt begin (§5.1), so
 *      writes from later hooks enqueue for the next frame tick.
 *   2. Replaces each rendered component's subtree in its parent's children
 *      list (or as the committed tree root).  A render callback returning 0
 *      signals a failed/aborted render: per §4, the old subtree, state
 *      slots, hooks, and committed dependency graph stay intact and no hook
 *      fires for that component.
 *   3. Unmounts disappeared component instances (parent before children):
 *      invokes `on unmount`, clears erased hooks, drops state slots in
 *      reverse declaration order, removes dependency-graph edges,
 *      unregisters render closures, and frees detached node records
 *      (releasing owned erased handler refs).
 *   4. After all renders, commits, and unmounts complete (§5.3, §8.1),
 *      fires `on mount` for newly appearing instances and `on update` for
 *      re-rendered surviving instances in post-order (children first,
 *      siblings in source order).
 *
 * Concrete names are chosen here because §5/§8 specify semantics without
 * prescribing API names (same pattern as 9B.3a/b/c-1).  This does NOT
 * implement `ui::run` or event dispatch (both remain 9B.4). */

/* Component render callback.  Returns the newly built subtree root node
 * handle for `ctx`, or 0 on a failed/aborted render (without aborting the
 * process). */
typedef uint64_t (*nx_ui_render_fn)(nx_ui_component_id ctx, void *env);

/* Register or replace `ctx`'s render closure.  The runtime copies `env_size`
 * bytes into heap-owned storage (`env == NULL` with `env_size == 0` for
 * capture-less callbacks); `drop_fn`, if non-NULL, runs once when replaced,
 * unregistered, or unmounted. */
void nx_ui_component_register(nx_ui_component_id ctx,
                              nx_ui_render_fn render_fn,
                              nx_ui_erased_drop drop_fn,
                              const void *env, size_t env_size);
/* Remove `ctx`'s registered render closure and release its env.  No-op if
 * absent. */
void nx_ui_component_unregister(nx_ui_component_id ctx);
/* Stable address of `ctx`'s registered env copy (NULL if unregistered).  The
 * generated caller of a composed child reads props through this pointer, so
 * `borrow` props refer to runtime-owned storage that outlives the parent's
 * render frame.  The address is valid until `ctx` is registered again or
 * unregistered. */
void *nx_ui_component_env(nx_ui_component_id ctx);

/* Install `root_node` as the committed tree root belonging to `root_ctx`,
 * recording parent links and component subtree bindings. */
void nx_ui_tree_set_root(nx_ui_component_id root_ctx, uint64_t root_node);
/* Current committed tree root node handle (0 if unset). */
uint64_t nx_ui_tree_root(void);
/* Current subtree root node handle for `ctx` (0 if unmounted/not found). */
uint64_t nx_ui_node_for_component(nx_ui_component_id ctx);
/* True while `node` refers to a live, non-detached node record. */
bool nx_ui_node_is_alive(uint64_t node);

/* Node pins (9B.6a Q2, UI_LANGUAGE §4.3, STATE_MODEL §5.4). A composed child's
 * env owns one pin for each node handle it retains (`take Vec<ui::Node>`).
 * A pinned node is not swept when detached, and neither is any node beneath
 * it. An unpin that reaches zero frees the node unless it is in the committed
 * tree or has a pinned ancestor. Unpins issued during a render are deferred
 * until the schedule has committed the parent and replaced its subtree.
 * Pin and unpin on a dead or null handle are no-ops. */
void nx_ui_node_pin(uint64_t node);
void nx_ui_node_unpin(uint64_t node);
void nx_ui_node_pin_many(const uint64_t *nodes, size_t n);
void nx_ui_node_unpin_many(const uint64_t *nodes, size_t n);
/* Diagnostics: pin count of a live node (0 if dead); queued unpins. */
size_t nx_ui_node_pin_count(uint64_t node);
size_t nx_ui_node_deferred_unpin_count(void);
/* Replace `old_node` with `new_node` inside `old_node`'s parent's children
 * list (or as the committed tree root if `old_node` is the root).  Does not
 * free `old_node`.  Returns false if either handle is invalid or `old_node`
 * is unattached. */
bool nx_ui_tree_replace_node(uint64_t old_node, uint64_t new_node);

/* Execute one frame tick of `nx_ui_schedule_compute`.  Returns the number of
 * top-level scheduled entries whose render succeeded (0 for an empty
 * schedule).  Panics if called during an active render or reentrantly. */
size_t nx_ui_schedule_execute(void);

/* -- event dispatch (STATE_MODEL §7.1 / 9B.4) -----------------------------
 *
 * An input event identifies the target committed element node and the event
 * kind/property name (e.g. "on_click"), and carries the runtime-owned event
 * payload (§7.1: "the runtime resolves the handler from the last committed
 * tree, creates/owns the event payload, and invokes the handler"). */

typedef struct {
    uint64_t target;  /* committed element node handle */
    const char *kind; /* event property name; must stay valid through
                       * dispatch (a static string) */
    void *payload;    /* `nx_alloc`'d payload buffer holding the event value
                       * bytes, or NULL for no payload */
    size_t payload_size;
    nx_ui_erased_drop payload_drop; /* in-place type-specific value drop glue
                                     * (e.g. `nx_drop_<ty>_void`), or NULL for
                                     * trivially copyable payloads */
} nx_ui_event;

/* Build a runtime-owned event payload: copies `value` (`size` bytes, must be
 * nonzero and non-NULL — handler adapters dereference the event value) into
 * `nx_alloc`'d storage. */
nx_ui_event nx_ui_event_make(uint64_t target, const char *kind,
                             const void *value, size_t size,
                             nx_ui_erased_drop value_drop);

/* Resolve `(target, kind)` against the last committed tree and invoke the
 * stored `on_*` handler via `nx_ui_handler_call`, or
 * `nx_ui_handler_call_with_drop` whenever `payload_drop != NULL` (so a stale
 * rejection destroys a drop-needing payload first, §14.1).  Consumes `ev`:
 *
 *  - Routed (a live handler prop is found and invoked): the payload value's
 *    ownership transfers into the handler invocation (§14.1 — "invokes the
 *    closure with E"); the dispatcher frees only its payload container.  The
 *    callee-side drop of the moved value belongs to the frozen Core
 *    call-argument ownership path (see KNOWN_LIMITATIONS).
 *  - Discarded (target detached/unmounted/not in the committed tree, no
 *    matching handler prop, or the prop is `NX_UIV_NONE` / a legacy pre-
 *    ADR-0020 thunk handle): the payload value is destroyed with
 *    `payload_drop`, then the container is freed; the handler is not called
 *    (§7.1: "An event delivered to a detached/unmounted instance is
 *    discarded").
 *
 * Returns true when a handler was invoked, false when the event was
 * discarded. */
bool nx_ui_event_dispatch(nx_ui_event ev);

/* -- spawned tasks (`ui::spawn`, UI_LANGUAGE §7.4 / STATE_MODEL §13.1; 9B.5) --
 *
 * A spawned future is a poll-driven state machine owned by the runtime.
 *  - `poll(env, cancelled)` runs one synchronous segment on the UI executor.
 *    It returns NX_UI_TASK_PENDING at an await point, or NX_UI_TASK_READY when
 *    the future completes.  `cancelled` is true once cancellation was requested
 *    for the owning instance (unmount, or root exit).  A cancelled future must
 *    observe that at its await point and complete without further work.
 *  - `env` (`env_size` bytes) is copied into runtime-owned storage at spawn.
 *    `drop` (may be NULL) runs exactly once with that copy: on completion, or
 *    immediately when the spawn is a no-op because the instance is detached
 *    (§7.4.2).  A zero-size env has no storage and no captures, so `poll` and
 *    `drop` receive NULL and the drop glue is never invoked with NULL.
 *
 * Scope (§7.4.2): each component instance owns one task scope, created lazily
 * by its first spawn from a live hook or handler.  A spawn issued from the
 * instance's own on-unmount hook, or from a task of a cancelled scope, is a
 * no-op.  Tasks are not serialized or de-duplicated; every live task is polled
 * once per frame tick (nx_ui_task_poll_turn, called by nx_ui_run between event
 * dispatch and schedule execution).
 *
 * Lifetime (§8.1 / §7.4.2): unmount requests cancellation before the on-unmount
 * hook runs.  If the instance still has live tasks, its state slots are
 * retired to the draining scope: they stay readable and writable, but writes
 * mark nothing dirty and a re-mounted identity gets fresh slots.  The slots
 * are dropped (reverse declaration order) only after the last task completes.
 * Root exit (nx_ui_tree_shutdown, and therefore nx_ui_run's return) cancels
 * every scope and drains with at most NX_UI_SHUTDOWN_DRAIN_TURNS turns; a task
 * that is still pending after that aborts the process (ADR-0005).
 *
 * Scope limits (9B.5): tasks run only on the UI executor (no worker offload;
 * the X-29 / E0603 Send classification is a Core prerequisite).  Generated
 * `async` lowering does not exist yet (UI_LANGUAGE §7.4.4), so this ABI is
 * exercised by C tests with manual futures (STATE_MODEL §12). */
#define NX_UI_TASK_PENDING 0
#define NX_UI_TASK_READY 1
#define NX_UI_SHUTDOWN_DRAIN_TURNS 50

typedef int (*nx_ui_task_poll_fn)(void *env, bool cancelled);

/* `ui::__spawn(__ctx, future)` target: spawns on the instance scope of `ctx`. */
void nx_ui_spawn(uint64_t ctx, nx_ui_task_poll_fn poll, nx_ui_erased_drop drop,
                 const void *env, size_t env_size);
/* One executor turn: polls each live task once in spawn order, finishes
 * drained scopes, and returns the number of segments polled.  Panics when
 * called during render, schedule execution, or reentrantly. */
size_t nx_ui_task_poll_turn(void);

/* Timer futures (13C-pending-future, ADR-0055; impl-1).
 *
 * A Nexa-level await child that suspends until a monotonic deadline. The
 * frame (`delay` measured in milliseconds from `CLOCK_MONOTONIC` on
 * Unix-likes, `timespec_get(TIME_UTC)` on Windows) is entirely
 * self-contained: each poll of the child computes readiness against the
 * deadline, so no scope registration, timer list, or OS wake primitive is
 * involved.  The host task turn re-polls the parent, which re-polls the
 * child, so firing is quantized to pump ticks (never before the deadline,
 * never more precisely than a turn — no sub-tick resolution is promised;
 * `sleep(0)` fires on the current turn).
 *
 * Protocol identical to the frame protocol: `nx_ui_timer_poll` returns
 * NX_UI_TASK_PENDING until the deadline, NX_UI_TASK_READY afterwards (or
 * immediately on `cancelled`).  `env` is owned by the parent frame slot;
 * codegen's future drop glue performs `drop(frame)` then frees it. */
void nx_ui_timer_frame_create(uint64_t delay_ms, void **frame_out, void **out_out);
int nx_ui_timer_poll(void *env, bool cancelled);
void nx_ui_timer_drop(void *env);
/* Live (not yet completed) tasks across all scopes. */
size_t nx_ui_task_live_count(void);
/* Instance scopes that are cancelled but not yet finished (detached and
 * draining). */
size_t nx_ui_task_draining_count(void);

/* -- host runner (provisional `ui::run`, STATE_MODEL §13.2 / OQ-UI-21) ----
 *
 * Provisional contract recorded per the 9B.4 re-run authorization; OQ-UI-21
 * stays OPEN for 9G/Phase 10:
 *   - Blocking; returns `i32` (0 clean, nonzero error).  No handle.
 *   - One root per call.
 *   - `nx_ui_run` owns the application task scope (ADR-0011): on return every
 *     instance scope is cancelled and drained (9B.5).
 *   - Internal: initial render, frame loop (dispatch, task turn, schedule
 *     execution), event dispatch.  Shutdown = program exit / host termination
 *     (no signal API).
 *   - Preview (Phase 10) uses `nx_ui_schedule_compute`/`_execute` directly,
 *     not `nx_ui_run`. */

/* Host input pump.  Fills `*out` with a fully built event (use
 * `nx_ui_event_make`) and returns 1 to deliver it for this frame tick;
 * returns 0 to end the run (host termination, clean exit); returns a
 * negative value to abort the run with a nonzero status. */
typedef int (*nx_ui_event_pump)(void *host, nx_ui_event *out);

/* Run the root component `root_ctx` until the host pump terminates (or the
 * committed root unmounts):
 *   1. Registers `render_fn` as the root render closure (the runtime copies
 *      `env_size` bytes; `env_drop` runs at unregistration, as with
 *      `nx_ui_component_register`).
 *   2. Initial render: builds the root subtree and installs it with
 *      `nx_ui_tree_set_root`.  A failed initial render returns 1.
 *   3. Fires `on mount` for every component instance of the initial tree in
 *      §8.1 post-order (children first, siblings in source order).
 *   4. Frame loop: one input event per iteration — `nx_ui_event_dispatch`,
 *      then one `nx_ui_schedule_execute` frame tick.  The loop ends on pump
 *      return 0 (clean), pump return <0 (status 2), or root unmount.
 *   5. Drains pending frames scheduled by hook writes (§5.1 next-tick
 *      delivery) with the §5.3 runaway guard (panic after 50 consecutive
 *      input-free frames, naming the pending component).
 *   6. Shutdown: `nx_ui_tree_shutdown`.
 *
 * Returns 0 when the run ends cleanly. */
int nx_ui_run(nx_ui_component_id root_ctx, nx_ui_render_fn render_fn,
              nx_ui_erased_drop env_drop, const void *env, size_t env_size,
              nx_ui_event_pump pump, void *host);

/* Tear down the whole committed tree: unmounts every component instance
 * parent-before-children (§8.1 — `on unmount` first), then clears erased
 * hooks (`nx_ui_hook_clear`), drops state slots in reverse declaration
 * order, removes dependency-graph edges, unregisters render closures, and
 * frees the detached node records (releasing owned erased handler refs).
 * No-op when no committed tree is installed. */
void nx_ui_tree_shutdown(void);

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
