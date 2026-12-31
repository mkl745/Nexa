# Runtime API

Status: **implemented** (`runtime/nexa-runtime-core`, crate `nexa-runtime-core`,
37 tests: 21 lib + 15 lifecycle + 1 doc-example mirror). Everything below is
exported from the crate root and exercised by the tests named at the end of this
document. Anything *not* listed here does not exist yet — see [Limits](#limits).

There are two runtimes in the tree, and they are not the same thing:

| Layer | What it is | Who uses it |
| --- | --- | --- |
| **C runtime** (`runtime/nxr-core`) | A header-only `static` `nx_*` helper set plus a small lifecycle unit (`nxr_runtime.c`) that compiler-emitted C links against. | Programs produced by `nexa build` / `nexa run`. |
| **Rust runtime core** (`nexa-runtime-core`) | Process-level lifecycle, module graph, resource ledger, metrics, diagnostics and error model for hosted services. | `nexa-async`, `nexa-net`, `nexa-http`, `nexa-db`, `nexa-platform`, `nexa-server`. |

The C layer is the ABI the compiler targets. The Rust layer is the platform a
service is built on. Phase 08 implements both; it does **not** merge them (no
Rust → C callback bridge and no C → Rust embedding API exist).

## Scope of Async Runtime

Nexa's async runtime provides **task-level concurrency**, not I/O-level async.
`nexa-runtime-core` owns lifecycle; `nexa-async` owns tasks. Neither performs
I/O.

Provided:

- Tasks, spawn, cancel, join, channels, timers
- Blocking task isolation (blocking I/O runs in dedicated threads)
- Structured shutdown

Not provided (and not claimed):

- Async I/O (epoll, kqueue, readiness, non-blocking sockets)
- Reason: epoll/kqueue require libc/unsafe, restricted to three audited
  crates by policy (see ADR-0018 §1 and ADR-0019)
- Consequence: all I/O is blocking, executed thread-per-connection
- Documented envelope: keep-alive to 32 clients; connection-per-request
  to ~8 clients (see ADR-0018 §2)
- Async I/O is a future milestone requiring a policy change

Equivalently: a `nexa-http` handler may be declared `async` and is driven by
`AsyncRuntime::block_on`, but the socket read underneath it is a blocking
`read(2)` on a worker thread — the `async` keyword schedules the *handler*, it
does not make the socket non-blocking. See
[`ASYNC_MODEL.md`](ASYNC_MODEL.md#scope-of-async-runtime).

## C runtime contract (compiler target)

Generated C code calls `nx_*` helpers declared in `runtime/nxr-core/nxr_core.h`:
checked arithmetic (`nx_add_*`, `nx_div_*`), string helpers, allocation helpers,
printing and `nx_drop_*` destructor calls. `compiler/nexa-codegen-c` emits those
calls; the contract is verified by the compiler crate's own tests plus a
standalone C test.

`nxr_runtime.h` adds explicit hosted lifecycle hooks:

```sh
cc -std=c11 -Wall -Wextra -Werror runtime/nxr-core/nxr_runtime.c \
  runtime/nxr-core/test_runtime.c -o /tmp/nxr-runtime-test
/tmp/nxr-runtime-test
```

`nx_runtime_init` has no static constructor, installs no signal handlers, and is
a process singleton — it is not a restartable or multi-tenant context. Resource
adapters pair `nx_runtime_resource_acquire`/`_release`; shutdown rejects live
resources instead of leaking them silently. `max_allocation` and diagnostics
counters are *recorded metadata*: the C allocator does **not** enforce a byte cap
today, and this document does not claim it does.

Verified on 2026-12-17: the command above compiles clean with
`-Wall -Wextra -Werror` and the test binary exits 0.

### UI state ABI (`runtime/nexa-ui/nxr_ui.h`)

The `nxr-ui` C runtime stores each `ui::State<T>` slot as opaque, size-checked
byte storage. The generated-C contract through Phase 09 9B.1f-impl-b is:

| Operation | C ABI | Current generated-C payload scope |
| --- | --- | --- |
| slot creation | `nx_ui_state_slot(ctx, ordinal, size)` or `nx_ui_state_slot_with_drop(ctx, ordinal, size, drop_fn)` + `nx_ui_state_is_fresh` | one fresh-guarded initializer run per `(instance, ordinal)`; drop callback and size are fixed for the slot |
| `get` | `nx_ui_state_read(state, &out, size)` | `T: Copy` only; non-Copy payloads remain E0920 |
| `set` | Copy: `nx_ui_state_write(state, &value, size)`; drop-bearing non-Copy: `nx_ui_state_write_drop(state, &value, size)` | Copy and tested non-Copy non-enum payloads (`String`, `Vec<I32>`, owned structs); drop old initialized value before storing incoming owner |
| `replace` | `nx_ui_state_read_untracked(state, &old, size)`, then raw `nx_ui_state_write(state, &new, size)` | Copy and supported non-Copy **non-enum** payloads; returns the old owned `T`; never uses drop-write; the old-value ownership copy is not a §4 dependency read |
| `with` | `nx_ui_state_with(state, sizeof(T), adapter, env, &out)` | Copy and supported non-Copy **non-enum** payloads; synchronous shared borrow |
| `update` | `nx_ui_state_update(state, sizeof(T), adapter, env)` | `T: Copy` only; non-Copy mutable lifecycle work remains unimplemented |
| `get_clone` | `UiStateGetClone` → size-checked `nx_ui_state_read` into staging storage; Copy/resource-free values are assigned to the result, supported owned non-Copy values use `nx_clone_<MirTyId>(&tmp, &result)` | Copy payloads and supported non-Copy non-enum payloads; returns an independent owned `T`; unsupported payloads retain E0920 gates |

#### Non-Copy `set` drop ABI and contract

```c
typedef void (*nx_ui_drop_fn)(void *value);
uint64_t nx_ui_state_slot_with_drop(uint64_t ctx, uint64_t ordinal,
                                    size_t size, nx_ui_drop_fn drop_fn);
void nx_ui_state_write_drop(uint64_t state, const void *value, size_t size);
```

The generated callback is the monomorphized `nx_drop_<MirTyId>_void` adapter.
For a `needs_drop(T)` slot, codegen registers that exact callback when creating
the slot. The runtime validates both callback identity and byte size when the
same `(ctx, ordinal)` is reacquired. Copy payloads continue using the legacy
slot/write ABI; `nx_ui_state_slot` and `nx_ui_state_write` remain available and
raw writes retain their no-drop meaning.

A successful raw initializer/replace write marks a separate `initialized` bit;
`nx_ui_state_is_fresh` does not determine initialization. `nx_ui_state_write_drop`
checks the handle, size, registration, and existing with/update access guards
before calling user cleanup. If initialized, it clears the bit, marks the slot
as dropping, invokes the callback on the previous slot bytes, then copies the
incoming owned temporary and marks the slot initialized. A fresh first write
skips destruction. Drop occurs before the new value is stored; same-slot reads
or writes from a destructor panic, while access to other slots is not blocked.
`replace` remains raw because its read result owns the old value.

Non-Copy `set` is enabled for tested `String`, `Vec<I32>`, and owned structs
containing owned fields. The backend rejects projected partial moves into both
`set` and `replace` with E0920 to bound the pre-existing Core drop-flag defect.
This is not slot teardown: the current state arena retains slots for process
lifetime, so no final slot drop or leak-free lifetime is claimed. Mutex payloads are rejected by a separate recursive State-payload E0920 check at slot emission; the existing Option/Result/enum gate is unchanged. OQ-UI-18 is open.

#### `get_clone` clone ABI and ownership

`State::get_clone` lowers to `RuntimeOp::UiStateGetClone { slot, dest_type }`;
the lowering invariant is `slot == dest_type == T`, with one State-handle
operand. No new runtime entry point or `nx_ui_state_read_ptr` ABI was added.
The operation uses the existing size-checked `nx_ui_state_read(state, &tmp,
sizeof(T))` memcpy and then selects one of two paths:

- **Copy or resource-free `T`:** assign the staged value to the result. No
  per-payload clone function is needed.
- **Supported owned non-Copy `T`:** call the generated
  `static void nx_clone_<MirTyId>(void *src, void *dst)` with the staged bytes
  as `src` and the zero-initialized MIR result as `dst`. The clone function
  fully initializes an independent owner; its `dst` is write-only and never
  drops prior contents.

For the non-Copy path, `tmp` is only a C staging local containing a shallow
alias of the slot bytes. It is not a MIR-owned local and is deliberately never
passed to `nx_drop_*`; dropping it would alias and double-free the slot. The
clone writes directly into the result, so there is no second shallow result
temporary. Normal MIR cleanup owns and drops the returned clone. The slot is
not moved or destroyed by the read.

The currently tested owned shapes are `String`, `Vec<I32>`, and owned structs
containing owned fields; the impl-a glue also supports supported nested Vec,
array, tuple, and struct children. `Option`/Result/user enums and Mutex retain
their E0920 State gates, and a type for which no sound clone glue exists is
rejected rather than emitting a call to a missing symbol. `get_clone` uses the
same read access check as `get`: same-slot access during active `update` or
`drop` panics, while the existing shared-`with` read rules are unchanged.

**OPEN-CLONE-1 resolution (A3):** struct cloning is field-wise. A user-written
`impl Clone` is not called and its customized behavior is not honored; see
[Known Limitations](../release/KNOWN_LIMITATIONS.md). Ordinary `.clone()` on
String/Vec/structs remains a separate unsupported MIR-lowering path (E0801).

#### Enabled non-Copy `replace`/`with` contract

The tested non-Copy shapes are `String`, `Vec<I32>`, and owned structs such as a
struct containing `String` and `I32`. For `replace`, codegen reads the old
payload into a distinct temporary, overwrites that temporary completely through
the size-checked read, writes the new payload, and assigns the old temporary to
the expression destination. This transfers the old ownership; it does not clone
the payload or add drop/clone glue. For `with`, a typed adapter receives `const
T *` and runs inline, so the payload itself is not memcpy'd. The closure result
must be owned and must not contain a view/borrow into the slot.

This is a tested contract for those shapes, not a universal proof for every
non-enum type. Custom ownership, `Box`/`Shared`, interior mutability, and other
payloads require their existing lifecycle analysis; OQ-UI-18 is unchanged. See
[Known Limitations](../release/KNOWN_LIMITATIONS.md).

#### Mandatory structural non-Copy enum gate

Before emitting `set`, `replace`, `with`, `update`, or `get_clone`, codegen
recursively walks owned payload structure (including structs, tuples, arrays,
Vec/Box/Shared/Mutex wrappers, ranges, futures, and closure environments). If
it finds an enum for which MIR's nominal `is_copy` is false, emission stops
with **E0920** at the State operation.
This rejects, among others:

- `State<Option<String>>` and `State<Result<String, I32>>`;
- `State<Vec<Option<String>>>`;
- structs containing `Option<String>`; and
- nominally non-Copy user enums, including drop-free scalar-payload enums.

Copy enums such as `Option<I32>` and derived-Copy user enums remain eligible.
The gate is State-operation-specific: it does not reject ordinary non-state
Option/Result functions, locals, arguments, structs, or returns. The separate
Core enum ownership defect and the older retained-user-enum declaration
workaround remain in force; this gate is additive and is not a Core fix.

`get` remains permanently Copy-only. Phase 10.5h / 9B.1g removes only the
Copy-only generated-C gate for non-Copy `State::update`; `get_clone` keeps the
typed MIR/C path and structural payload gates described above.

#### Bounded non-Copy `State::update` (Phase 10.5h / 9B.1g)

The generated-C backend accepts non-Copy payloads through the existing inline,
synchronous mutable slot adapter when the recursive enum and
interior-mutability checks pass. The slot stays in place; `update` does not
clone, transfer, or byte-copy its payload. For reassignment inside the closure,
the only drop-bearing target behavior relied on here is the committed Phase
10.5f / ADR-0038 MIR rule: evaluate the RHS once, drop the initialized old
target immediately before the write, and install the replacement for the whole
pointee of one safe `MutRef<T>` dereference or a supported static `Field` path.

The generated-C ASan/UBSan/LSan regressions run at O0 and O2. They cover whole
`String` replacement and a static field in an owned struct, assert RHS-once
ordering and exact old/final drops, read the replacements from a subsequent
render, and pass leak detection through `nx_ui_run` shutdown. This is a bounded
normal-execution contract, not a universal ownership proof. Dynamic indices,
enum/interior-mutability projections, moved or uninitialized targets, and all
other unsupported 10.5f assignment shapes remain fail-closed. Non-Copy enum
updates remain E0920-rejected by the recursive State-operation enum gate;
interior-mutable payloads remain E0920-rejected. `get` remains Copy-only, and
`set`, `replace`, `with`, and `get_clone` keep their separate existing
boundaries. The runtime ABI and Rust host mirror are unchanged.

#### Adapters, reentrancy, and verification boundary

```c
typedef void (*nx_ui_with_adapter)(void *env, void *slot, void *out);
typedef void (*nx_ui_update_adapter)(void *env, void *slot);
int64_t nx_ui_state_with(uint64_t state, size_t size,
                         nx_ui_with_adapter adapter,
                         void *env, void *out);
int64_t nx_ui_state_update(uint64_t state, size_t size,
                           nx_ui_update_adapter adapter, void *env);
```

The with adapter receives the borrowed payload at `slot` and writes the owned
result at `out`; capturing closures receive their generated environment at
`env`, while non-capturing closures pass `NULL`. The mutable update adapter
similarly runs inline once. Zero means success; an invalid handle, size, or
required callback/output returns nonzero and generated code panics. Neither
pointer may escape, and these adapters are never stored or dispatched through
`nx_ui_thunk`.

During `with`, nested reads and nested `with` calls on the same slot are
allowed. A `set`, `replace`, or `update` reaching the same slot while its adapter
is active panics as forbidden reentrancy; writes to other slots remain
permitted. While `update` is active, same-slot get/get_clone/with/set/replace/
update must panic. Invalid handles, sizes, and callbacks follow the existing
panic policy; panic aborts without rollback.

`compiler/nexa-codegen-c/tests/state_noncopy_runtime.rs` exercises the supported
String/Vec/struct cases, captures, an owned `with` result, Copy regressions, and
component-body/hook behavior under ASan/UBSan. Its hook regression invokes a
String-capturing mount closure after render returns, then clears it, exercising
the erased-env copy and generated drop glue. `compiler/nexa-codegen-c/tests/get_clone_wiring.rs`
adds Copy and non-Copy get_clone execution, independent-lifetime C checks,
payload rejections, and update/drop reentrancy coverage; its hook body is
invoked directly by its test harness. Leak checking is disabled in these runs
because UI arenas intentionally retain process-lifetime allocations; the tests
are **not** evidence of leak-free slot storage. The Rust `nexa-ui` host mirror
now includes `HookTable` replace/invoke/clear semantics; its State bounds remain
separate from this generated-C contract.

See `docs/ui/STATE_MODEL.md` for the abstract State model,
`docs/release/KNOWN_LIMITATIONS.md` for current deviations, and
`reports/PHASE_09_9B1D_REPORT.md` for the phase evidence and exact test matrix.

#### Render dependency collection (STATE_MODEL §4 / 9B.3a)

Component functions lowered with the hidden first `__ctx: ui::Context`
parameter emit render markers at their function boundaries. The emitter
recognizes that hidden parameter without changing HIR or MIR:

```c
/* component entry, after emitter-only local initialization */
nx_ui_render_begin(__ctx);
/* ... component body and dynamic state reads ... */
nx_ui_render_commit(__ctx); /* ordinary MIR return */
```

An explicit MIR `Abort` terminator emits `nx_ui_render_abort(__ctx)` before the
panic/abort path. Component render has no recoverable error return, so every
ordinary `Return` is a successful commit; there is no invented early-error
return convention. Ordinary functions do not emit these markers. Nested
components push independent frames, and only the innermost active frame receives
new reads, so a child's reads are not attributed to its parent.

The concrete C identity types are stable arena-local handles, not pointers:

```c
typedef uint64_t nx_ui_component_id; /* context-arena handle: full instance path */
typedef uint64_t nx_ui_state_id;     /* state-arena handle: (ctx, ordinal) */
```

The context record retains the parent/slot/key path, and the state record
retains its owning context and ordinal. Thus the handles preserve the logical
`StateId = (arena, instance path, ordinal)` identity for owner-only dirty
marking and later scheduler/inspection use of the reader index. The 9B.3b write
path does not look up or directly dirty committed readers. The current embedded
runtime has one arena per translation unit; no cross-arena global state API is
introduced.

The committed graph lives in the UI runtime's existing process-global arena
family:

- `nxui_reads`: `Map<ComponentInstanceId, Set<StateId>>`, the source of truth
  for each component's committed reads;
- each `nx_ui_state_rec.readers`: `Set<ComponentInstanceId>`, the derived
  reverse index for that slot;
- `nxui_render_stack`: independent temporary `ReadSet(C)` frames for nested
  renders.

`get` and `get_clone` use `nx_ui_state_read`, which records a whole-slot edge
when a render is active. `nx_ui_state_with` records the same edge before its
synchronous adapter. `replace` deliberately uses
`nx_ui_state_read_untracked` for its old-value ownership transfer: §4.1 lists
`get`, `get_clone`, and `with`, not the internal read portion of `replace`.
`set` and `update` do not record reads. With no active render frame, all of
these read paths are tracking no-ops; handler, hook, and task reads therefore
do not acquire render edges merely by being invoked outside render.

`nx_ui_render_commit(ctx)` transfers the temporary set to the committed map,
removes stale reverse edges, and adds current edges. A later render that skips
a branch therefore removes that branch's old edge. `nx_ui_render_abort(ctx)`
discards only the temporary set and leaves the last successful graph unchanged.
The inspection entry points are:

```c
size_t nx_ui_dependency_read_count(nx_ui_component_id ctx);
bool nx_ui_dependency_has_read(nx_ui_component_id ctx, nx_ui_state_id state);
size_t nx_ui_dependency_reader_count(nx_ui_state_id state);
bool nx_ui_dependency_has_reader(nx_ui_state_id state,
                                 nx_ui_component_id ctx);
```

`nx_ui_dependency_remove_component(ctx)` and
`nx_ui_dependency_remove_state(state)` are cleanup hooks called on the
lifecycle teardown path. They remove dead forward, reverse, and in-flight
references without destroying context records, payloads, or arena storage;
the 9B.4 runner calls them from `nx_ui_tree_shutdown` during unmount.

The Rust host mirror provides the same semantics through `DependencyTable`,
`ComponentInstanceId = Context`, and `StateId { context, ordinal }`.
`UiRuntime::render_begin`, `render_commit`, and `render_abort` drive host-side
renders explicitly. `State::get`, `get_clone`, and `with` record through the
shared table; reads outside a host render do not. Awaited tasks have no active
render set, and this session does not add an async executor or dependency
tracking for suspension.

#### Owner-dirty state writes and pending set (STATE_MODEL §5 / 9B.3b)

The C runtime keeps a deduplicated pending set of owner component handles.
Successful `set`, `replace`, and `update` operations mark the **state slot's
owner only**, unconditionally and without comparing values. Repeated writes to
one owner coalesce; equal-value writes still mark it. The 9B.3b write path does
not directly dirty committed readers or change the 9B.3a read graph. The reverse
reader index remains available to the later scheduler described by STATE_MODEL
§4.2. `get`, `get_clone`, and `with` are reads and never mark the dirty set.

The C query/consumption surface is:

```c
size_t nx_ui_dirty_count(void);
bool nx_ui_dirty_is_dirty(nx_ui_component_id ctx);
nx_ui_component_id nx_ui_dirty_at(size_t index);
bool nx_ui_dirty_take(nx_ui_component_id ctx);
```

`nx_ui_dirty_at` enumerates pending handles in insertion order and returns zero
when `index` is out of range. `nx_ui_dirty_take(ctx)` removes only that owner
and returns whether it was pending. A consumer calls `take` when that component's
render attempt begins, so a later write can enqueue it again. The API does not
start rendering, schedule a host frame, drain other entries, or clear entries
at render commit.

The Rust host mirror exposes `dirty_is_dirty`, `dirty_count`,
`dirty_components` (a non-consuming `BTreeSet` snapshot), and `dirty_take` on
both `DependencyTable` and `UiRuntime`. `State::set`, `State::replace`, and
`State::update` mark the `StateId`'s owning context after successful completion,
with no equality check. Reads do not dirty. As on the C surface, these APIs
provide storage and consumption but no reactive scheduler.

Generated first-slot initialization uses the separate internal
`nx_ui_state_initialize` path after consuming `nx_ui_state_is_fresh`. It
initializes the slot without marking its owner and is allowed while the
component is rendering; it is not a user state mutation. Ordinary writes,
drop-aware writes (the C path used for owned non-Copy `set`), and updates panic
with `state written during render` if a component render is active. This keeps
the render-purity rule in UI_LANGUAGE §6.6 while permitting state declarations
to initialize during first render.

**Still out of scope:** executing the schedule (render calls, tree
replacement), frame draining by the host, `ui::run`, real handler dispatch,
lifecycle invocation, and automatic unmount/slot teardown. The dirty
query/take API plus the 9B.3c-1 schedule computation below are the handoff
for 9B.3c-2 and 9B.4.

#### Re-render schedule computation (STATE_MODEL §5 / 9B.3c-1)

`nx_ui_schedule_compute` turns the current pending owner-dirty set, the
committed reader index, and the context tree into the ordered list of
components to re-render at the next host frame tick. It is **pure logic**:
it reads a snapshot, mutates no runtime state (the dirty set is not
drained), and makes no render calls.

```c
size_t nx_ui_schedule_compute(nx_ui_component_id *out, size_t cap);
```

The function writes up to `cap` handles into `out` and returns the total
number of schedule entries; pass `out == NULL` or `cap == 0` to query the
size only. Schedule contents, per STATE_MODEL §5 and §11:

- **Dirty owners.** Every pending dirty owner appears exactly once (the
  pending set is already deduplicated by 9B.3b; a dirty owner appears even
  when an ancestor is also scheduled).
- **Reader targeting (§4.2).** For each slot whose owner is dirty, every
  committed reader of that slot is a candidate. A candidate is added only
  when parent reconciliation does not already reach it — that is, it has no
  proper ancestor in the dirty-union-candidate set. A dirty parent's
  re-render covers its descendants (UI_LANGUAGE §6.4), so a covered reader
  is pruned from the schedule.
- **No clean components are added.** A clean parent of a dirty child does
  not re-render: the dirty child schedules itself (§5.2 reconciles dirty
  components and their descendants; UI_LANGUAGE §6.6 re-renders only the
  written owner). A subtree with no dirty member is never scheduled (§11).
- **Ordering.** Deterministic tree order: ascending context depth, so every
  parent precedes its descendants in the same logical frame (§5.2); ties
  break by context-arena creation index (C) or context path order (Rust).
  Same inputs always produce the same output.

**Frame boundary (§5.1).** A frame is a logical host tick delivered by the
platform; several writes between ticks accumulate in the pending set and
produce one schedule. `nx_ui_schedule_compute` does not itself define or
consume the tick: 9B.4's `ui::run` calls it at each frame tick, then
executes the result. Removal from the pending set happens when a component's
render attempt begins (`nx_ui_dirty_take`), not at schedule computation.

**Tree navigation (9B.3c-1 additions).** The context arena already stores
parent/slot/key frames; the runtime now exposes the minimal parent-chain
access the scheduler and its tests need:

```c
bool nx_ui_context_is_valid(uint64_t ctx);
uint64_t nx_ui_context_parent(uint64_t ctx);   /* 0 for root/invalid */
size_t nx_ui_context_depth(uint64_t ctx);      /* root = 0 */
```

**Rust mirror.** `Context::depth()` and `Context::is_ancestor_of()` (proper
ancestor via path-prefix), plus `DependencyTable::schedule_compute()` and
the `UiRuntime::schedule_compute()` delegate, returning
`Vec<ComponentInstanceId>` with the same contents and ordering contract.

**Known precision note.** The pending set records owners, not individual
written slots, so reader targeting considers all slots owned by a dirty
owner; a reader of an owner's unwritten slot may be scheduled
unnecessarily. This errs toward extra work, never toward a missed update.

#### Re-render schedule execution (STATE_MODEL §§4, 5, 8, 11 / 9B.3c-2)

`nx_ui_schedule_execute` executes one logical frame tick of the schedule
computed by `nx_ui_schedule_compute`:

```c
typedef uint64_t (*nx_ui_render_fn)(nx_ui_component_id ctx, void *env);

void nx_ui_component_register(nx_ui_component_id ctx,
                              nx_ui_render_fn render_fn,
                              nx_ui_erased_drop drop_fn,
                              const void *env, size_t env_size);
void nx_ui_component_unregister(nx_ui_component_id ctx);

void nx_ui_tree_set_root(nx_ui_component_id root_ctx, uint64_t root_node);
uint64_t nx_ui_tree_root(void);
uint64_t nx_ui_node_for_component(nx_ui_component_id ctx);
bool nx_ui_node_is_alive(uint64_t node);
bool nx_ui_tree_replace_node(uint64_t old_node, uint64_t new_node);

size_t nx_ui_schedule_execute(void);
```

- **Execution order (§5.2, §11 rule 6).** Renders entries in schedule order,
  skipping descendants covered by an ancestor already re-rendered in the same
  frame (clearing their dirty bits). Unregistered/unmounted entries are
  skipped without consuming dirty bits. Calling during an active render or
  reentrantly panics.
- **Dirty clearing (§5.1).** `nx_ui_dirty_take(entry)` runs at render-attempt
  begin, so writes from later `on mount`/`on update` hooks enqueue for the next
  frame tick rather than looping within the current frame.
- **Subtree replacement & failed render (§4).** The replacement subtree is
  built before swapping into the parent's `children` list (or committed tree
  root). A render callback returning `0` (Rust `None`) signals a failed or
  aborted render: leaked render frames are unwound with `nx_ui_render_abort`,
  the old subtree, state slots, hooks, and committed dependency graph remain
  intact, and no post-commit hook fires for that entry.
- **Unmount & ownership cleanup (9B.1/9B.2/§8.1).** Disappeared component
  instances run `on unmount` parent-before-children, then clear erased hooks
  (`MOUNT`/`UPDATE`/`UNMOUNT`), drop state slots in reverse declaration order
  (`ordinal` descending, removing dependency edges before running `drop_fn`),
  remove component dependency edges, and unregister render closures. Detached
  node records are freed flatly and release retained erased handler references
  (`nx_ui_element` retains `gen != 0` handles; legacy `gen == 0` handles are
  untouched for `test_nxr_ui.c`). Reading/writing a destroyed state slot or
  calling a detached-only erased handler panics as stale.
- **Post-commit hooks (§5.3, §8.1).** After all renders, commits, and unmounts
  complete, `on mount` (newly appearing instances) and `on update` (surviving
  re-rendered instances) fire in committed-tree post-order (children first,
  siblings in source order; inner child before wrapper sharing a root node).
- **Context interning & element prop ownership fixes (9B.3c-2 integration).**
  - `nx_ui_context_child` / `nx_ui_context_keyed` now intern `(parent, slot,
    key)` so repeated renders of nested generated components resolve to the
    same stable instance identity (matching `UI_LANGUAGE.md` §4.6 and the Rust
    mirror's path-equality `Context`), preserving child state slots and avoiding
    spurious unmount/remount on every parent re-render.
  - In `compiler/nexa-codegen-c/src/emit.rs` (`RuntimeOp::UiElement`), because
    `lower_ui_operand` moves by-value operands into an untracked temporary,
    moved `NX_UIV_HANDLER` handles are dropped via `nx_ui_handler_drop` (leaving
    the node's retained ref at `1 -> 0` on detach) and moved `NX_UIV_NODES`
    buffers are freed via `nx_free` immediately after `nx_ui_element` copies
    their child handles. Borrowed (`MirTy::Ref`) props are untouched.
- **Rust mirror (`runtime/nexa-ui/src/lib.rs`).** Exposes `component_register`,
  `component_unregister`, `tree_set_root`, `tree_root`, and `schedule_execute`
  on `UiRuntime` without altering `Node`'s public fields; `StateCell<T>` adds
  a `destroyed` guard and drops values in descending `ordinal` order on
  unmount.
- **Not yet implemented (as of 9B.3c-2):** `ui::run`'s outer platform frame
  loop and real input-event dispatch/routing to stored handlers — landed in
  9B.4 as the provisional contract documented in the next section.

### Escaping UI handlers (ADR-0020 / STATE_MODEL §14.1)

Generated `Handler<E>` values are opaque `uint64_t` handles (packed slot index
and generation), not `nx_ui_thunk` values. `Handler::new(closure)` emits a
per-closure adapter with the uniform
`void (*)(void *env, void *event_ptr, size_t event_size)` signature, plus an
environment drop callback when the captured closure environment needs drop.
Codegen passes the closure's stack-local environment and size to
`nx_ui_handler_new_erased`; the runtime heap-copies the environment and owns
that copy. Capture-less or all-Copy environments pass a NULL drop callback.
The old `nx_ui_handler_new(nx_ui_thunk)` entry point remains for ABI
compatibility and is no longer emitted for `Handler::new`. The legacy
`nx_ui_hook(ctx, kind, nx_ui_thunk)` entry point likewise remains available,
but current hook codegen uses the erased-env API below.

A `Handler<E>` owner is non-Copy and releases exactly one handle-table
reference at scope exit/reassignment through `nx_ui_handler_drop`. The generated
drop helper calls that function. `Handler::call(event)` is recognized by sema
and MIR and emits `nx_ui_handler_call(handle, &event, sizeof(event))`; for a
drop-needing event type, codegen selects
`nx_ui_handler_call_with_drop(..., nx_drop_<type>_void)`. On a live handle, the
synchronous adapter transfers the event by value to the generated closure's
event parameter. Existing MIR scope/drop-flag cleanup destroys an unmoved,
drop-needing event once on normal closure exit; if the closure moves it onward,
the destination owns it and the source flag prevents a second drop. The owned
transfer is defined **per dispatch site in the compiler's dispatch-site
registry** (13A-impl-4 / ADR-0050): the registry maps a dispatch-site callee
to its closure-argument position and contains exactly one entry today — the
generated `Handler::new` constructor (its first callback argument). Ordinary
source-level closure parameters are never registry entries and keep
`ParamMode::Borrow`. The runtime
does not drop the event after a successful callback. If the handle is stale or
rejected before the adapter runs, the runtime instead uses the supplied drop
callback once before aborting — owned transfer (successful dispatch; the
callback's cleanup owns the event) and stale/rejected drop (runtime cleanup,
adapter never invoked) are alternative, mutually exclusive paths for the same
event — never both. The runtime validates the generation and keeps a
temporary retain during the synchronous adapter invocation; handler-environment
retention and destruction remain independent. The table and non-atomic
refcounts remain UI-executor confined.

This C-level creation/call/drop path plus the 9B.4 dispatch entry points
below now routes real UI events from the committed tree.

#### Event dispatch and the provisional `ui::run` host runner (STATE_MODEL §7.1/§13.2 / 9B.4)

**Provisional contract** (documented per the 9B.4 re-run authorization;
OQ-UI-21 stays OPEN for 9G/Phase 10 — see `STATE_MODEL.md` §13.2): blocking,
returns `i32` (0 clean, nonzero error; no handle), one root per call, the
runner owns the application task scope (ADR-0011; no `ui::spawn` exists
before 9B.5 so nothing cancels yet), shutdown = program exit / host
termination (no signal API), and preview uses schedule-compute/execute
directly instead of `ui::run`.

**Event dispatch (`nx_ui_event` / `nx_ui_event_make` /
`nx_ui_event_dispatch`).** An input event names the target committed element
node handle and the event property (`"on_click"`) and carries the
runtime-owned payload (`nx_alloc`'d value bytes plus optional in-place
type-specific drop glue). `nx_ui_event_dispatch(ev)` consumes the event:

- **Routed** — the named `NX_UIV_HANDLER` prop is found on a live node
  reachable from the committed tree root and its generation-checked handle is
  invoked via `nx_ui_handler_call`, or `nx_ui_handler_call_with_drop` when
  `payload_drop != NULL` (§14.1: a stale rejection destroys a drop-needing
  payload before panicking). The payload **value's ownership transfers into
  the invocation** (§14.1: the closure is invoked with `E` by value); the
  dispatcher frees only its payload container. For a generated Handler
  callback, MIR scope/drop-flag cleanup destroys an unmoved drop-needing event
  once on normal closure exit; moving it onward transfers ownership and
  suppresses a second source drop. There is no runtime drop after successful
  callback return. The runtime's stale/rejected path still invokes the payload
  drop callback before aborting.
- **Discarded** (§7.1) — detached/unmounted/not-in-committed-tree target,
  unknown event kind, absent optional handler (`NX_UIV_NONE`), or a legacy
  pre-ADR-0020 thunk handle (`gen == 0`): the payload value is destroyed
  with `payload_drop` and the container freed; the handler is not called.

Returns `true` when a handler was invoked, `false` when the event was
discarded.

**Host runner (`nx_ui_event_pump` / `nx_ui_run` / `nx_ui_tree_shutdown`).**
The host pump fills one event per frame tick (return 1), ends the run
(return 0), or fails it (negative return → status 2). `nx_ui_run(root_ctx,
render_fn, env_drop, env, env_size, pump, host)`:

1. registers `render_fn` as the root render closure (runtime-owned env copy,
   as `nx_ui_component_register`);
2. initial render + `nx_ui_tree_set_root` (failed initial render returns 1);
3. fires `on mount` for every component of the initial tree in §8.1
   post-order (children first, siblings in source order);
4. loops one input event per iteration — `nx_ui_event_dispatch` then one
   `nx_ui_schedule_execute` frame tick — ending on pump 0 (clean), pump
   error (status 2), or root unmount (§5.3);
5. drains frames pending from hook writes (§5.1 next-tick delivery) under
   the §5.3 runaway guard: panic after 50 consecutive input-free frames,
   naming the pending component (provisional N=50);
6. shuts down via `nx_ui_tree_shutdown`: unmount hooks parent-before-children
   (§8.1), then `nx_ui_hook_clear` ×3, state-slot drops in reverse
   declaration order, dependency-edge removal, render-closure unregister,
   and node-record frees (releasing owned erased handler refs). Since 9B.5 the
   sequence first cancels every task scope and drains tasks (see the 9B.5
   section above); tasks run their drop glue on completion.

`nx_ui_tree_shutdown()` is also callable directly (preview/test teardown).

**Rust mirror (`runtime/nexa-ui/src/lib.rs`).** `Event` (target by
`Context`, `kind`, payload bytes, optional `value_drop` glue),
`UiRuntime::event_dispatch`, `UiRuntime::tree_shutdown`, `UiRuntime::run`
(same provisional shape; the pump is `FnMut(&mut UiRuntime) -> Option<Event>`
with `None` = host termination; the pump-error status has no mirror),
`UiRuntime::render_component` (nested component composition inside a parent
render), and `UiRuntime::handlers()` (the ADR-0020 table used for routed
calls). Two documented representation divergences: (1) mirror events target
elements by `Context` instead of arena node handles; (2) the mirror's erased
adapters borrow the payload (`Fn(&[u8])`), so `value_drop` runs exactly once
in both the routed and discarded paths — the C ABI instead transfers the
value into the invocation and runs `payload_drop` only on discard/stale
rejection (§14.1). Mirror `Node` props carry non-owning handler handles;
node-held retain/release at attach/detach is a C-arena behavior covered by
the C tests.

### Erased lifecycle hooks (`ui::__hook_*`, STATE_MODEL §8)

Lifecycle hooks are zero-argument closures: the adapter ABI is
`typedef void (*nx_ui_hook_adapter)(void *env)`. STATE_MODEL §14.1 specifies
the three-argument adapter only for `Handler<E>`; it does not prescribe a hook
adapter signature. Since `on mount`, `on update`, and `on unmount` carry no
event argument, this runtime uses the natural one-argument env adapter rather
than the handler event ABI.

```c
typedef void (*nx_ui_hook_adapter)(void *env);
void nx_ui_hook_set_erased(uint64_t ctx, int kind,
                           nx_ui_hook_adapter adapter,
                           nx_ui_erased_drop drop_fn,
                           const void *env, size_t env_size);
void nx_ui_hook_invoke(uint64_t ctx, int kind);
void nx_ui_hook_clear(uint64_t ctx, int kind);
```

The stable `(ctx, kind)` pair identifies a hook slot; kinds are
`NX_UI_HOOK_MOUNT` (0), `NX_UI_HOOK_UPDATE` (1), and
`NX_UI_HOOK_UNMOUNT` (2), so no generation handle is required. At registration,
codegen passes `&closure_env_local` and its size, or `NULL`/zero for a
capture-less closure. The runtime heap-copies the env bytes. When the closure
environment needs destruction, codegen passes the existing
`nx_drop_<MirTyId>_void` adapter from 9B.1e; otherwise `drop_fn` is `NULL`.
The runtime owns the copy and calls `drop_fn(old_env)` exactly once when a
registration replaces the same key or when that key is cleared.

Invocation is synchronous. The runtime temporarily retains the current
closure/env across its adapter, so a reentrant replace or clear of the same key
cannot free the active environment; its drop is deferred until invocation
returns. Invoking an empty slot and clearing an empty slot are both no-ops.
`nx_ui_hook_clear` is the runtime entry point for unmount cleanup. The Rust
`nexa-ui::HookTable` host mirror uses an owned `Fn()` closure and `Rc` temporary
retain to implement matching replace/invoke/clear behavior.

The legacy `nx_ui_hook(ctx, kind, nx_ui_thunk)` remains as a compatibility
entry point and continues to store the thunk by value without owning or
invoking its `env`; codegen no longer emits it. The erased invoke/clear
functions are driven by the 9B.4 lifecycle loop: `nx_ui_run` fires `on
mount` after the initial commit and `on update` after each re-render (via
`nx_ui_schedule_execute`), and `nx_ui_tree_shutdown` invokes `on unmount`
parent-first before `nx_ui_hook_clear` ×3.

### Instance task scopes and `ui::spawn` (STATE_MODEL §§8, 13.1 / 9B.5)

Spawned work is a C-ABI future owned by a component instance. The C contract
below is the target of generated code: since 9B.5b, `ui::spawn(f)` in a
component body is lowered to `ui::__spawn(__ctx, f)` and emitted as
`nx_ui_spawn` (see "Async fn lowering" below and ADR-0022). The Rust `nexa-ui`
mirror has no spawn API yet.

```c
#define NX_UI_TASK_PENDING 0
#define NX_UI_TASK_READY 1
#define NX_UI_SHUTDOWN_DRAIN_TURNS 50
typedef int (*nx_ui_task_poll_fn)(void *env, bool cancelled);
void nx_ui_spawn(uint64_t ctx, nx_ui_task_poll_fn poll, nx_ui_erased_drop drop,
                 const void *env, size_t env_size);
size_t nx_ui_task_poll_turn(void);
size_t nx_ui_task_live_count(void);
size_t nx_ui_task_draining_count(void);
```

- **Executor ABI.** `poll(env, cancelled)` returns `NX_UI_TASK_PENDING` at an
  await point or `NX_UI_TASK_READY` on completion. `cancelled` reports whether
  the owning scope has been cancelled. `env` (`env_size` bytes) is copied into
  runtime-owned storage at spawn. `drop` (may be NULL) runs exactly once with
  that copy. A zero-size env has no storage, so `poll` and `drop` receive NULL
  and the drop glue is never invoked with NULL.
- **Scope.** Each instance owns one task scope, created lazily by its first
  spawn from a live hook or handler body (`ctx` is the spawning component).
  Spawns from the instance's own on-unmount hook, or into a cancelled scope,
  are no-ops: the future is dropped unpolled (§7.4.2). Tasks are not serialized
  or de-duplicated (the §7.4.5 generation-counter idiom is recommended).
- **Frame execution.** `nx_ui_run` calls `nx_ui_task_poll_turn` once per frame
  tick, between event dispatch and schedule execution. Each live task is polled
  once per turn, in spawn order. A task that completes is removed and its
  `drop` runs.
- **Unmount (§8).** When an instance is unmounted, its scope is cancelled
  before the on-unmount hook runs. If the scope still has live tasks, the
  instance's state slots are retired into the draining scope (`retired_scope`
  tag): they stay readable and writable, but writes mark nothing dirty. A
  re-mounted identity gets fresh slots and a new scope. Slot storage is dropped
  in reverse declaration order only when the scope has drained; with no live
  tasks, the slots are released immediately as before (9B.3c-2).
- **Root exit (§8.1).** `nx_ui_tree_shutdown` (and therefore `nx_ui_run`'s
  return) cancels every scope, runs the unmount sequence, then drains with at
  most `NX_UI_SHUTDOWN_DRAIN_TURNS` (50) turns. A task still pending after that
  is a contract violation: the runtime panics, naming the pending instance
  (ADR-0005). It does not leak silently.
- **Async state.** An async value is an ordinary `State<T>` enum slot
  (`Loading` / `Ready(T)` / `Failed(E)`, §9). A task completes by writing the
  slot (`nx_ui_state_write` or `nx_ui_state_write_drop` for owned payloads),
  which schedules the owner's re-render through the normal dirty path. Errors
  are values rendered through `match` / `if` (§10); there is no error
  boundary and no first-class async syntax (OQ-UI-20 stays OPEN).
- **Threading.** The executor is single-threaded on the UI thread. Futures need
  not be `Send` here; worker offload and the X-29 / E0603 Send classification
  are out of scope for 9B.5.

The C tests (`tests/test_nxr_ui_spawn.c`, `tests/spawn_abi_smoke.rs`) use
manual futures with worker and await gates to cover spawn-on-mount completion
(Ready and Error), cancel-on-unmount with drain across frames, re-mount during
drain, spawn-from-unmount no-op, root-exit drain, owned error-value drop, the
zero-size env path, and the bounded-drain diagnostic.

**9B.4 host runner update.** Step 6 of the host-runner sequence now cancels
every instance scope, then drains tasks before the state-slot drops described
above. Before 9B.5, `ui::spawn` did not exist and nothing was cancelled.

### Async fn lowering and `ui::__spawn` emission (STATE_MODEL §§8, 13.1 / 9B.5b)

9B.5b lowers the async subset that the Nexa-source async state sample needs.
ADR-0022 records the decision and the narrow HIR exception. The C shape of each
`async fn F` is:

- **Environment (frame).** `struct nx_afr_K { uint32_t state; …; }` holds
  `state`, every MIR local (`_lN`), each copied value parameter (`_vN`), and one
  `nx_fut_X await_J` per await point. `state` is `0` before the first poll, `J+1`
  when suspended at await `J`, `returned` after the output is written, and
  `taken` once a caller has consumed a returned frame.
- **Constructor.** `nx_fut_N F(args)` allocates the frame (`nx_alloc`), zeroes
  it, and moves the arguments in. A Copy parameter is copied into `_vN`, and
  `_lN` points at `&fr->_vN`. An owned (`take`) parameter is moved into `_lN`
  and its drop flag is set. It returns `{ poll, drop, frame, out, size }`.
- **Poll.** `static int F__poll(void *env, bool cancelled)`. A cancelled poll
  returns `NX_UI_TASK_READY` at once and changes no state. Otherwise it
  re-points every copied-parameter `_lN` to `&fr->_vN` (the frame may have been
  copied by spawn), switches on `state`, and runs the body. At an `.await` the
  child future is stored in `fr->await_J` and `state` is set to `J+1`. The child
  is polled; PENDING returns PENDING. READY reads the child output, marks the
  child frame `taken`, and drops the child. Returning sets `state` to `returned`
  and returns READY.
- **Drop.** `static void F__drop(void *env)`. If `returned`, it drops the output
  and returns. If `taken`, it returns. If suspended, it drops `await_J`. Then, in
  reverse order, it drops each owned local whose per-local drop flag
  (`if (fr->_lFLAG) nx_drop_T(&fr->_lN)`) is set. The drop glue
  `nx_drop_N(nx_fut_N *p)` calls `p->drop(p->frame)` and frees `p->frame` once.
- **Spawn.** `ui::__spawn(__ctx, f)` emits
  `nx_ui_spawn(ctx, f.poll, f.drop, f.frame, f.size); nx_free(f.frame);`. The
  runtime copies the `size` bytes into its task record (§ above), so the original
  heap frame is freed without a drop. Ownership of owned locals moves to the
  task.
- **Cancel path.** A cancelled task is polled once with `cancelled = true`. That
  poll returns READY, and the runtime then runs the drop glue once. Locals that
  were not yet initialized are not dropped, because their flags are clear.

Restrictions (E0920, unlowerable): a non-Copy or mutable `borrow` parameter of
an async fn is rejected, because caller-owned storage cannot outlive the frame.
Async handlers (`Handler::new_async`) and async blocks remain E0801
(`nxr-async`). Verified under ASan+LSan by `compiler/nexa-codegen-c/tests/async_e2e.rs`.

Task-turn order (9B.6b, verified). `nx_ui_run` runs, per input tick, event
dispatch, then one `nx_ui_task_poll_turn`, then `nx_ui_schedule_execute`. A task
spawned in `on mount` is polled on the first tick after mount. An instance is
removed in `nx_ui_schedule_execute` (Phase 2), so a hide that is the next event
runs the task's first poll before the removal commits. A task that is still
unpolled when the pump ends is cancelled by the shutdown drain
(`nxui_drain_at_shutdown`, called after the frame loop) with `cancelled = true`.
Its body does not run, and its frame drop glue frees the locals.

### Reactive sync verification and Handler clone (9B.6a)

- `Handler::clone()` lowers to `RuntimeOp::UiHandlerClone` (MIR) and emits
  `nx_ui_handler_retain(*(h))`. It adds one reference and returns the same handle
  (ADR-0020). It is the only builtin `clone` lowered for `Handler` receivers.
- Composed children (9B.6a-fix): generated code registers a child at each
  parent call with `nx_ui_component_register` and renders it through its stored
  env (`nx_ui_component_env`). The env holds scalar props by value, `borrow`
  scalars as stored values read through a pointer into the env, and
  `take Handler` fields as owned references. Each child render retains a handle
  field; the env drop releases it. Re-registration replaces the env. Children of
  other shapes keep the direct call (see `KNOWN_LIMITATIONS.md`).
- Composed props (9B.6a-spec, ADR-0021): a `borrow str` prop is a literal view
  stored by value (`nx_str`, static bytes) in the env. Non-literal `str` views,
  non-Copy `borrow` values, and forwarded `borrow` props are rejected at the
  element call with E0412 by the generated-C backend, so no pointer into a
  caller frame reaches the env. A `Copy` aggregate `borrow` is stored by value
  like a scalar.
- Node pins (9B.6a-pin, UI_LANGUAGE §4.3, STATE_MODEL §5.4). A composed child
  whose `take` property is a `Vec<ui::Node>` (or `children`) keeps its node
  handles in its env. Generated code pins each handle with
  `nx_ui_node_pin_many` before `nx_ui_component_register` replaces the previous
  env. The env drop unpins them with `nx_ui_node_unpin`. Public functions added:
  `nx_ui_node_pin`, `nx_ui_node_unpin`, `nx_ui_node_pin_many`,
  `nx_ui_node_unpin_many`, `nx_ui_node_pin_count` (diagnostic), and
  `nx_ui_node_deferred_unpin_count` (diagnostic). A pinned node is not swept
  when detached. An unpin that reaches zero frees the node unless it is in the
  committed tree or has a pinned ancestor. An unpin issued during a render is
  deferred until the schedule has committed the parent and replaced its subtree.
  Shutdown drains the deferred queue, and each component's env drop releases its
  pins before the node records are freed. A `take` type that holds a node handle
  in another form keeps the direct call (KNOWN_LIMITATIONS).
- Inside `nx_ui_schedule_execute`, each composed child committed during a
  render is bound to its own topmost node, not to the scheduled parent's root
  (internal behavior; no public function).
- Render counts (STATE_MODEL §11.6) are measured by the test harness, not by a
  public API. Each count is one invocation of a root component's render closure
  for one `nx_ui_run` tick, observed by a print in that closure. Composed child
  render counts are not measurable yet. See the child-registration limitation in
  `docs/release/KNOWN_LIMITATIONS.md`.
- Tests: `compiler/nexa-codegen-c/tests/sync_reactive_e2e.rs` (V-01, V-12, V-13
  roots through `nx_ui_run`, same-frame coalescing, the guarded Pager deviation).

### Async state end-to-end and State read typing (9B.6b)

- No ABI change. The C runtime and the generated-C surface are unchanged from
  9B.5b. Async state samples run through `nx_ui_spawn`, `nx_ui_run`, and the
  scripted pump under ASan+LSan.
- `State<T>` read operands (MIR, semantic change). `State::get`, `get_clone`,
  and `replace` now type the read operand as the payload `T` (helper
  `state_value_ty` strips one reference from sema's `borrow T`). Before, a read
  passed to a `borrow` parameter was emitted at pointer size
  (`sizeof(const int32_t *)`) and panicked at runtime with "ui state read with
  mismatched size". The fix is in MIR lowering only. Parser, sema, and HIR are
  unchanged.
- Tests: `compiler/nexa-codegen-c/tests/async_e2e.rs` (loading→ready, loading→error
  with Retry, sequence consistency, hide after first poll, root exit before the
  first poll, remount, the `State::get` regression, and Compact/Pro trace
  equivalence for ready and error).

## Rust runtime core

### Lifecycle

```rust
pub struct Runtime { /* private */ }

impl Runtime {
    pub fn new(config: RuntimeConfig) -> Result<Runtime, RuntimeError>;
    pub fn register_module(&self, module: Arc<dyn Module>) -> Result<(), RuntimeError>;
    pub fn start(&self) -> Result<(), RuntimeError>;
    pub fn shutdown(&self, force: bool) -> Result<ShutdownReport, RuntimeError>;

    pub fn state(&self) -> RuntimeState;
    pub fn profile(&self) -> RuntimeProfile;
    pub fn name(&self) -> &str;
    pub fn config(&self) -> &RuntimeConfig;
    pub fn is_ready(&self) -> bool;
    pub fn last_error(&self) -> Option<String>;

    pub fn resources(&self) -> &Arc<ResourceRegistry>;
    pub fn metrics(&self) -> &Metrics;
    pub fn modules(&self) -> &ModuleRegistry;
    pub fn track(&self, class: ResourceClass, bytes: u64) -> Result<ResourceGuard, RuntimeError>;
    pub fn diagnostics(&self) -> Diagnostics;
}

pub fn start_runtime(config: RuntimeConfig) -> Result<Runtime, RuntimeError>;
```

`RuntimeState` moves `Created → Starting → Running → Stopping → Stopped`, with
`Failed` reachable from `Starting`/`Running` when a start or stop hook fails.
Transitions are guarded: double `start`, `start` after `shutdown`, and
`shutdown` before `start` are rejected with `ErrorKind::Lifecycle` rather than
being ignored.

`shutdown(force)`:
1. stops modules in reverse start order,
2. reports residual resources,
3. fails with `ErrorKind::ResourceLimit` when resources are still live **unless**
   `force` is set (then `ShutdownReport::forced` is true),
4. returns the elapsed time.

### Configuration

```rust
pub struct RuntimeConfig {
    pub name: String,
    pub profile: RuntimeProfile,      // Core | Service | Tool (see below)
    pub resources: ResourceLimits,
    pub shutdown_grace: Duration,     // default 500 ms
    pub diagnostics: bool,            // default false
    pub panic_policy: PanicPolicy,    // Isolate (default) | Propagate
}
```

Builders: `with_name`, `with_profile`, `with_resources`, `with_shutdown_grace`,
`with_panic_policy`; `validate()` rejects a zero grace window, worker counts of
zero and inconsistent limits. `RuntimeProfile` is the *core* profile
(`core`/`service`/`tool`), which is a different axis from the deployment
profiles in [`PROFILES.md`](PROFILES.md).

`PanicPolicy::Isolate` catches a panic inside a module/task boundary and
converts it into `RuntimeError`; `Propagate` lets it unwind out of the process.
The runtime never claims panic *safety*: unwinding through FFI is undefined, so
`nexa-tls`/`nexa-db` never call back into Rust code from a signal or abort path.

### Modules

```rust
pub trait Module: Send + Sync {
    fn name(&self) -> &'static str;
    fn dependencies(&self) -> &'static [&'static str] { &[] }
    fn start(&self, ctx: &ModuleContext<'_>) -> Result<(), RuntimeError>;
    fn stop(&self, _ctx: &ModuleContext<'_>) -> Result<(), RuntimeError> { Ok(()) }
}

pub struct ModuleContext<'a> {
    pub runtime_name: &'a str,
    pub diagnostics: bool,
    pub shutdown_grace: Duration,
}

impl ModuleRegistry {
    pub fn register(&self, module: Arc<dyn Module>) -> Result<(), RuntimeError>;
    pub fn start_order(&self) -> Result<Vec<&'static str>, RuntimeError>;
    pub fn start_all(&self, ctx: &ModuleContext<'_>) -> Result<(), RuntimeError>;
    pub fn stop_all(&self, ctx: &ModuleContext<'_>) -> Result<(), RuntimeError>;
    pub fn entries(&self) -> Vec<ModuleEntry>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}
```

* Duplicate names and unknown dependencies are rejected at `register`/`start`.
* Cycles are detected and reported as `ErrorKind::ModuleInit` with the cycle
  path, not as a stack overflow.
* A failed `start` stops the modules that did start (in reverse order) and
  returns the original error; `FnModule::new(name, hook)` plus
  `.with_deps(..)`/`.with_stop(..)` covers the common case without a new type.

### Resource ledger

```rust
pub enum ResourceClass { Buffers, Connections, Tasks, Files, Strings, Handles, Memory }

pub struct ResourceRegistry { /* ... */ }
impl ResourceRegistry {
    pub fn new(limits: ResourceLimits) -> Self;
    pub fn into_shared(self) -> Arc<ResourceRegistry>;
    pub fn acquire(&self, class: ResourceClass, bytes: u64) -> Result<ResourceGuard, RuntimeError>;
    pub fn live(&self) -> usize;
    pub fn bytes(&self) -> u64;
    pub fn is_clean(&self) -> bool;
    pub fn snapshot(&self) -> ResourceSnapshot;
    pub fn uptime(&self) -> Duration;
}
```

`ResourceGuard` releases on `Drop`. `ResourceGuard::detached(class)` models a
resource the ledger cannot own (e.g. a handle created by a native library
before tracking existed) and is counted but never freed by the guard. This is
the honest shape: **there is no RAII wrapper for foreign handles** and the
ledger does not police the global allocator.

`ResourceSnapshot` exposes `live`, `bytes`, `peak_live`, `peak_bytes`,
`total_acquired`, `total_rejected` and per-class `ClassUsage`. Limits are
enforced at `acquire`: exceeding `max_live`/`max_bytes` returns
`ErrorKind::ResourceLimit` and increments `total_rejected`.

### Metrics and diagnostics

`Metrics` is a name-keyed counter/gauge store driven by atomics:
`incr(name, delta)`, `counter(name)`, `set_gauge(name, value)`, `gauge(name)`,
`counters_snapshot()`, `gauges_snapshot()`. Snapshots are sorted, so two dumps
can be diffed. `Diagnostics::render()` produces a deterministic multi-line block
(state, profile, uptime, modules, resources per class, metrics) used by
`nexa-platform` startup logs.

### Errors

```rust
pub enum ErrorKind {
    Config, ResourceLimit, Lifecycle, ModuleInit, ModuleShutdown, Timeout,
    Cancelled, Io, Network, Database, Internal,
}

pub struct RuntimeError { /* kind + message + context chain + source */ }
```

`RuntimeError::new/kind/message/context/flattened/is_configuration_failure`,
`with_context`, `with_source`, `From<std::io::Error>`, and the `ResultExt` trait
(`.context("...")`, `.kind_set(..)`). All lower crates map into this type, so a
single `ErrorKind` vocabulary spans config, network, database and lifecycle
failures.

## Executable examples

These are the tests, not snippets: they run in CI-less form with
`cargo test --offline -p nexa-runtime-core --lib --tests` (36 tests).

| Behaviour | Test file |
| --- | --- |
| lifecycle transitions, double start, shutdown before start | `tests/lifecycle.rs` |
| module ordering, cycle detection, partial-failure rollback | `tests/lifecycle.rs`, `src/module.rs` |
| ledger limits, peaks, detached guards, clean shutdown | `tests/lifecycle.rs`, `src/resource.rs` |
| metrics/diagnostics rendering | `src/diag.rs` |
| error context chains | `src/error.rs` |

## Limits

* **No allocation cap enforcement.** The ledger counts declared bytes for
  tracked resources. `Vec`/`String` allocations are not intercepted; there is no
  custom global allocator.
* **No RAII for foreign handles.** Native handles (OPENSSL objects, `sqlite3*`)
  are owned by the crates that create them (`nexa-tls`, `nexa-db`), not by the
  ledger.
* **No async I/O anywhere in the runtime.** See
  [Scope of Async Runtime](#scope-of-async-runtime) and ADR-0019.
* **No structured concurrency in the core.** Task trees live in `nexa-async`
  (`TaskScope`); the core only owns modules and resources.
* **No signal handling in the core.** `nexa-platform` installs
  SIGTERM/SIGINT/SIGUSR1; the core never touches signals.
* **Not `no_std`.** `std` threads, `Mutex`, `Instant` are used directly.
* **No hot reload or restart.** A `Runtime` is started once and stopped once.
