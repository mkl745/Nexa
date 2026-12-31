# Known Limitations

## Re-render schedule execution (Phase 09 9B.3c-2)

`nx_ui_schedule_execute` (C ABI) and `UiRuntime::schedule_execute` (Rust
mirror) now execute one frame tick of the 9B.3c-1 schedule, including subtree
replacement, failed-render rollback (§4), unmount/teardown of disappeared
subtrees (reverse-ordinal state slot drops, erased hook clearing, dependency
cleanup, detached node freeing, and erased handler ref release), and post-order
`on mount` / `on update` firing (§8.1).

Remaining boundaries:

- **`ui::run` is provisional; no automatic self-registration yet.** 9B.4
  landed a documented provisional host runner (`nx_ui_run` /
  `UiRuntime::run`, recorded in `STATE_MODEL.md` §13.2 as "provisional per
  9B.4; OQ-UI-21 stays OPEN — revisit in 9G/Phase 10") with real event
  dispatch (`nx_ui_event_dispatch`) and lifecycle invocation (mount after
  initial commit, update after each re-render, unmount at shutdown). The
  provisional shape is blocking `i32`, one root per call, shutdown = host
  termination, no signal API; multiple roots, a handle-returning runner, and
  any OQ resolution are deferred to 9G/Phase 10. Generated components still
  do not automatically register themselves with `nx_ui_component_register`;
  host/test drivers register component render closures explicitly (or as
  `nx_ui_run`'s root render wrapper).
- **Legacy `gen == 0` handler handles are not retained by `nx_ui_element`.**
  Only erased generation-checked handles (`gen != 0`, ADR-0020) are retained on
  element attach and released on node free, preserving compatibility with the
  legacy `nx_ui_handler_new(thunk)` ABI.
- **Borrowed `children` slice (`NX_UIV_NODES`).** `nx_ui_element` copies child
  handles out of the caller's `Vec<Node>` without freeing the caller's vector
  buffer; `NX_UIV_STATE` remains non-owning.
- **Process-lifetime UI arenas.** Detached nodes, hooks, handlers, and
  unmounted state payloads are freed/dropped cleanly under ASan + LSan
  (`detect_leaks=1`), while the top-level global arena arrays themselves stay
  allocated for the lifetime of the process (still reachable at exit).
- **Root-level teardown runs at shutdown since 9B.4.** Cleanup runs when a
  subtree disappears during `nx_ui_schedule_execute`, and the whole root tree
  is torn down by `nx_ui_tree_shutdown` (invoked at `nx_ui_run` exit, or
  directly by a preview/test host).
- **Pre-existing `borrow State<T>` parameter mismatch in C codegen.** While
  building the 9B.3c-2 generated-C fixture, `shared: State<I32>` (default
  borrow mode) lowered to `const uint64_t *` and was passed directly to
  `nx_ui_state_read` without dereferencing, failing `-Werror=int-conversion`.
  Using `take shared: State<I32>` works cleanly (as `State<T>` is a copyable
  handle); fixing borrow-mode `State<T>` dereferencing in `emit.rs` is left
  as a small follow-up outside 9B.3c-2.
- **Fresh `nx_ui_context_root()` per call.** Only `(parent, slot, key)` in
  `nx_ui_context_child`/`nx_ui_context_keyed` is interned; each call to
  `nx_ui_context_root()` still allocates a fresh root handle for C test
  isolation.

## State `get_clone` (Phase 09 9B.1f-impl-b)

The generated-C backend now wires `State<T>::get_clone` through
`RuntimeOp::UiStateGetClone`. Copy payloads use the existing size-checked read
and value assignment. Supported owned non-Copy payloads read into a shallow C
staging temporary and call `nx_clone_<MirTyId>` to initialize an independent
result; the staging temporary is never dropped, and normal Core cleanup drops
the returned owner. Tested cases include `I32`, `Bool`, `F32`, `String`,
`Vec<I32>`, and owned structs containing `String`, including repeated clones
and slot replacement under ASan/UBSan.

Current boundaries:

- **OPEN-CLONE-1 is resolved as documented limitation A3, not custom dispatch.**
  Struct payloads are cloned field-wise. A user-written `impl Clone` is not
  called and its customized result is ignored because the MIR codegen input
  does not carry a derive/impl-Clone discriminator. The regression test
  deliberately demonstrates the field-wise result. Ordinary `.clone()` uses
  the separate bounded generated-C path below; it does not change
  `State::get_clone` behavior.
- **Ordinary owned `.clone()` is supported in generated C for the ADR-0039
  allowlist (Phase 10.5g).** Supported roots are `String`, `Vec<T>` when the
  existing structural clone predicates accept `T`, fixed arrays and tuples
  with supported children, and non-opaque user structs with supported fields.
  The source remains borrowed and initialized; the result is an independent
  owner. Existing clone glue handles resource-bearing shapes and resource-free
  values use a value copy. Direct `Shared::clone` and `Handler::clone` retain
  their existing special paths, and user `impl Clone` method resolution is
  unchanged. Non-Copy enums (including owned `Option`/`Result` payloads),
  `Box`, `Mutex`, `LockGuard`, closures, and shapes with unsupported children
  remain unavailable and fail closed; sema method-resolution behavior is
  unchanged, and types it recognizes but ordinary clone does not support retain
  E0801. This is a generated-C feature; the preview interpreter continues to
  treat `OrdinaryClone` as unsupported. No State API is broadened,
  and the separate `OPEN-CLONE-1` limitation for `State::get_clone` is unchanged.
- **The clone payload boundary is not universal.** For `State::get_clone`,
  non-Copy Option/Result/user enums and Mutex remain E0920-gated. Box/LockGuard/
  closures and other types without sound generated clone glue are rejected
  rather than called through a missing symbol. State enum clone operations and
  general partial-move/reassignment support remain separate from ordinary
  enum-match ownership; see `PHASE_09_9B1D_CLEANUP_REPORT.md` and
  `PHASE_09_9B1E_IMPL_A_REPORT.md` §4.6.
- **Slot teardown landed on the 9B.4 shutdown path.** Cloning does not
  destroy or move the slot value. `set` still drops displaced initialized
  values; final slot teardown (drop in reverse declaration order) runs from
  `nx_ui_tree_shutdown` at unmount. Sanitizer component tests run under ASan
  + LSan (`detect_leaks=1`) and are clean.
- **Reentrancy and frontend bounds are unchanged.** The read rejects same-slot
  access during active update/drop. `get` remains permanently Copy-only;
  non-Copy `update` is enabled only within the bounded Phase 10.5h contract
  below. Sema still does not add a `Clone` bound to `get_clone`, and no
  parser/sema/HIR-lowering change was made. The Rust runtime mirror is
  unchanged.

See `reports/PHASE_09_9B1F_IMPL_B_REPORT.md` for the implementation and test
matrix.

## State non-Copy set/replace/with (Phase 09 9B.1e-impl-b)

The generated-C backend supports non-Copy `set`, `replace`, and `with` for the
tested non-enum shapes `String`, `Vec<I32>`, and owned structs containing
fields such as `String` and `I32`. For drop-bearing `set`, the runtime destroys
the previous initialized slot value before copying the incoming moved owner.
`replace` transfers the old payload to its result; `with` lends a synchronous
shared borrow. `get` remains permanently Copy-only. Non-Copy `update` is
supported only within the separate bounded Phase 10.5h / 9B.1g contract below.
`get_clone` has the separate boundary documented above.

Current boundaries:

- **Not a universal ownership proof.** Other ownership-bearing types, custom
  Drop and Box are not certified by the String/Vec/struct tests. OQ-UI-18 is
  resolved: interior-mutable State payloads are prohibited. A separate recursive
  E0920 State-payload check rejects known Mutex/RefCell/LocalCell builtins and,
  conservatively, Shared/LocalShared/Weak handles and their structural
  occurrences; the enum gate is unchanged. LocalCell is registered but not
  source-importable today. Cell, RwLock, UnsafeCell and named atomic builtins
  are not currently registered and must be classified if added. This is not a
  proof against mutation hidden in arbitrary foreign or opaque APIs.
- **Arena lifetime and teardown.** UI state storage remains process-lifetime
  byte storage without slot teardown. Displaced values are dropped by `set`, but
  the current slot value has no final teardown drop. Sanitizer tests disable
  leak checking for arena-retained allocations; this must not be described as
  leak-free.
- **P0.3 one-shot State closure environments are cleaned up (Phase 10.5d +
  Phase 13A-impl-3; ADR-0036, ADR-0049).** Generated C tracks each
  drop-bearing aggregate environment field at per-leaf static `Field` paths,
  clears the moved subtree's bits for a static-field capture sub-move (or the
  capture's complete bits for a whole-capture move), and drops consumed
  `UiStateSlot` initializer environments after the freshness branch and
  `State::with`/`State::update` environments after successful synchronous
  adapter return. O0/O2 ASan/UBSan/LSan regressions assert exact
  destruction for fresh and skipped initialization, nested static-field
  capture moves, and early/normal exits. The MIR verifier admits supported
  capture-rooted static paths into the ordinary consumed-path state machine
  (sibling disjointness, overlap/read-after-move rejection, branch joins,
  remainder drop). Reinitialization of a moved capture-rooted path stays
  fail-closed (`E0913`): the lowering synthesizes no reinit drop for capture
  roots, and ADR-0049 Decision 4 forbids a divergent capture reinit rule;
  enabling it requires its own authorization. Panic/abort cleanup is exempt per
  `MEMORY_MODEL.md` §4. `E0920` remains for capture sub-moves through
  `Index`, non-environment `Deref`, `VariantField`, user-`Drop` aggregate
  containers, and borrowed capture roots; persistent Handler/hook
  environments remain runtime-owned until their existing release path. This
  one-shot cleanup result does not broaden the separately bounded non-Copy
  `update` support or other State API boundaries below.
- **P1.1 static projected reinitialization is verified (Phase 13A-impl-2;
  ADR-0048; see `reports/PHASE_13_13A_IMPL_2_REPORT.md`).** A static-field
  write that *covers* a moved path — an identical path (e.g. `holder.name =
  …` after `let moved = holder.name`) or a whole-local overwrite after a
  partial move — reinitializes the path: the still-owned remainder is
  dropped before the store, the per-leaf ownership bits are re-armed, and
  the new value's leaves drop exactly once at scope exit or async-frame
  cancellation. The O0/O2 ASan/UBSan/LSan regression checks exact traces
  for the whole-local overwrite, the in-place leaf reinitialization,
  sibling use, one-edge reinitialization at a branch join and async-frame
  cancellation parity. Partial overlaps (a write strictly inside a consumed
  path, or a projected strict prefix of one), dynamic-index/dereference/
  `VariantField` shapes, user-`Drop` aggregate containers and read-after-move
  remain rejected unchanged (`E0913`/`E0915`); branch joins keep the
  conservative union rule. No dynamic or cross-variant reinitialization is
  claimed; panic/abort cleanup is exempt per `MEMORY_MODEL.md` §4.
- **P1.1 static aggregate field moves and remainder cleanup are supported in a
  bounded shape set (Phase 10.5e; ADR-0037; see
  `reports/PHASE_10_5E_REPORT.md`).** Owned struct/tuple roots without a
  user-defined `Drop` on the root or any strict aggregate container may be
  partially moved through nested static `Field` projections. Generated C
  tracks drop-bearing leaves and destroys only the still-owned remainder on
  scope exit or async-frame cancellation. The O0/O2 ASan/UBSan/LSan matrix
  checks exact drops for remaining fields, sibling use, nested fields and
  subtrees, branch cleanup, and cancellation. Supported static-field operands
  can also transfer into the existing non-enum `State::set`/`replace` paths;
  this does not relax the State enum/interior-mutability gates. Non-Copy
  `State::update` uses only the separate bounded 10.5h contract below.
- **The remainder is deliberately fail-closed outside that shape set.**
  General partial moves through dynamic indices or dereferences, from borrowed
  places, through user-`Drop` containers, or from closure-environment captures
  remain rejected. The State set/replace E0920 backstop remains for unsupported
  enum-payload, index, and dereference origins, including lowerer-created move
  temporaries; the existing P0.1 `VariantField` proof remains match-only. The
  sole indexed-loop compatibility exception recognizes the canonical
  `Len`-bounded, zero-initialized, increment-by-one `Vec` loop only for
  non-Copy elements that need no drop glue. It enables no dynamic-index
  remainder cleanup or general index-overlap reasoning. Reads that overlap a
  moved static path remain invalid. Writes covering a moved static path (an
  identical field path, or a whole-local overwrite of a non-`Drop` root) now
  reinitialize it, per ADR-0048; partial overlaps stay rejected. The bounded
  old-value replacement contract is separate P1.2 work (see below).
  Panic/abort cleanup is not claimed.
- **P1.2 owned reassignment has a bounded normal-execution contract (Phase
  10.5f; ADR-0038; see `reports/PHASE_10_5F_REPORT.md`).** For drop-bearing
  targets, MIR evaluates the RHS once, then emits an old-value drop immediately
  before the write for the whole pointee of one safe `MutRef<T>` dereference
  (optionally followed by static `Field` projections), or a static `Field` path
  rooted in an initialized mutable owned struct/tuple local. Every strict
  struct/tuple container along a field path must have no user-defined `Drop`.
  The O0/O2 ASan/UBSan/LSan regression asserts RHS-once/order and exact old and
  replacement drops, including a field replacement after a disjoint sibling
  move. Existing whole-local assignment behavior is unchanged; this is not a
  universal assignment or reassignment proof. Unsupported drop-bearing
  projected writes fail closed, and moved/uninitialized projected targets are
  not reinitialized. Dynamic indices, enum payloads, raw/shared/owning-pointer
  and interior-mutability projections remain outside the contract. Phase 10.5h
  consumes only the documented safe `MutRef<T>`/static-field paths through
  non-Copy `State::update`; all State enum/interior-mutability gates remain
  unchanged. Panic/abort cleanup is exempt per `MEMORY_MODEL.md` §4.
- **State enum operations remain gated.** A recursive State-operation gate
  rejects nominally non-Copy Option/Result/user enums and owned nested
  occurrences with E0920 before set/replace/with/update/get_clone emission.
  Copy enums remain eligible. Ordinary enum matches have the separately
  bounded P0.1 contract above; this does not certify every enum ownership
  shape or lift any State-operation gate.
- **Rust mirror State bounds remain separate.** `runtime/nexa-ui/src/lib.rs`
  still does not gain the generated-C non-Copy State operations from this
  backend work. It now includes a `HookTable` host mirror for erased hook
  replace/invoke/clear semantics.
- **Real UI event/lifecycle dispatch is wired provisionally (9B.4).**
  `Handler::new` creates an erased generation-checked handle; generated
  adapters can be invoked through `Handler::call`, `nx_ui_event_dispatch`,
  or the C ABI, and scope exit releases handles. The committed tree's
  routing from an input event to its stored handler and the `ui::run` loop
  landed in 9B.4 (`nx_ui_event_dispatch` / `nx_ui_run`, provisional per
  9B.4; OQ-UI-21 stays OPEN); 9B.3 still owns dependency tracking and
  re-render replacement. Lifecycle hook codegen now uses
  `nx_ui_hook_set_erased`: the runtime owns a heap copy of each captured env,
  safely replaces it on re-render, exposes `nx_ui_hook_invoke` for lifecycle
  timing, and drops it on replacement or `nx_ui_hook_clear`. The legacy
  `nx_ui_hook` thunk entry point remains for compatibility but is no longer
  emitted by codegen. OQ-UI-16 is resolved by ADR-0020; generated-C lifecycle
  timing and dispatch are driven by the 9B.4 runner, not an open
  erased-closure design question.
- **The fifth Core debt, the owned-event temporary leak, is closed for
  synchronous generated Handler callbacks (Phase 10.5c P0.2; ADR-0035;
  mechanism converted to a dispatch-site registry in Phase 13A-impl-4;
  ADR-0050).** The lowerer keeps an explicit lowerer-only dispatch-site
  registry (`compiler/nexa-mir/src/lower.rs`) mapping a dispatch-site callee
  to its closure-argument position; the registry contains exactly one entry
  today (`ui::Handler::new` → its first callback argument) and is the single
  place a future by-value erased dispatch site must be added. The owned-transfer
  rule is unchanged: the registered closure's drop-needing by-value event
  parameter is recorded as an initialized owned local (owned-at-entry drop
  flag; onward moves clear the flag) and drops exactly once on normal scope
  exit. The evidence matrix was extended (two handlers in one function; a
  mixed Copy and non-Copy event in one component — the Copy parameter is
  never scope-registered, the non-Copy one is; an ordinary closure nested
  inside a marked callback whose `Borrow` parameter is never registered; an
  event forwarded onward through a second `Handler::call`, exactly one drop
  totals across the chain; the stale/rejected runtime drop path re-run
  unchanged) with O0/O2 ASan/UBSan/LSan exact-drop assertions; the 10.5c
  fixture, its `EEE` markers, and every existing assertion are retained.
  Source-level *expected-type* closure-parameter mode inference in frozen
  sema/HIR remains **explicitly deferred and not authorized**: no in-tree
  by-value erased dispatch site exists outside `Handler::call` and
  `check_typed_call` performs no ownership transfer across closure-typed
  calls, so a lift would be speculative. **Revisit trigger:** a second
  by-value erased dispatch site is proposed (e.g. `Handler::new_async` under
  X-29/`E0603`, or any new runtime API moving values into user closures) —
  it must add its registry entry, extend the matrix, and update ADR-0050's
  registry table in the same PR, with a new scoping ADR if sema/HIR mode
  inference is wanted. Ordinary closure parameters keep `ParamMode::Borrow`
  (a default, not a fence). Runtime stale/rejected-dispatch drop glue
  remains responsible when the adapter is not invoked, and the
  handler-environment lifetime remains independent. This closes only the
  successful generated-Handler event-value leak; P0.3 one-shot State closure
  cleanup was verified separately in Phase 10.5d (ADR-0036) and Phase
  13A-impl-3 (ADR-0049). Ordinary closure parameter ownership and general
  partial-move, reassignment, and argument-ownership work remain separate
  and gated.

See [Runtime API](../runtime/RUNTIME_API.md) for the operation contract and
`reports/PHASE_09_9B1E_IMPL_B_REPORT.md` for test evidence and limitations.

## Non-Copy `State::update` (Phase 10.5h / 9B.1g)

The generated-C backend permits non-Copy `State::update` payloads when the
existing recursive State enum and interior-mutability gates pass. The operation
continues to run its closure synchronously against the existing slot pointer;
there is no clone, slot transfer, payload memcpy, runtime ABI change, or Rust
host-mirror change.

For reassignment inside the update closure, the only relied-on behavior is the
bounded Phase 10.5f / ADR-0038 normal-execution Drop-before-write contract:
evaluate the RHS once, destroy an initialized old target immediately before
the write, and install the replacement for a whole safe `MutRef<T>` pointee or
a supported static `Field` path. The O0/O2 generated-C ASan/UBSan/LSan matrix
covers whole `String` replacement and a static-field replacement in an owned
struct, checks exact old and final drops and replacement usability, and runs
through `nx_ui_run` shutdown with leak detection enabled. See
[ADR-0040](../decisions/ADR-0040-noncopy-state-update.md) and
`reports/PHASE_10_5H_REPORT.md` for the frozen boundary and test reconciliation.

Current limits:

- Non-Copy Option/Result/user-enum updates, including nested enum payloads,
  remain rejected with the recursive State-operation E0920 diagnostic.
- Interior-mutable State payloads remain rejected by the existing structural
  E0920 policy.
- Dynamic indices, enum/interior-mutability projections, raw/shared/owning
  pointer projections, moved or uninitialized targets, and other unsupported
  ADR-0038 assignment shapes remain fail-closed. This is not universal
  non-Copy assignment or State ownership support.
- `State::get` remains permanently Copy-only. `set`, `replace`, `with`, and
  `get_clone` keep their independent bounds and payload gates; no other State
  API was broadened. Panic/abort cleanup remains exempt per
  `MEMORY_MODEL.md` §4.

## Instance task scopes and `ui::spawn` (Phase 09 9B.5)

The C ABI now has instance-scoped spawn, executor turns, cancel-on-unmount,
bounded root-exit drain, and retired state slots (see
[Runtime API](../runtime/RUNTIME_API.md), "Instance task scopes"). The
following limits apply:

- **Generated code spawn: resolved in 9B.5b.** `ui::spawn` in a component body
  now emits `nx_ui_spawn` (see the 9B.5b section below). The C-ABI tests in
  `runtime/nexa-ui/tests/` remain as the lower-level contract.
- **Async lowering covers only the 9B.5b subset (see below).** Async handlers
  (`Handler::new_async`) and async blocks are still rejected with E0801.
- **No first-class async-state syntax (OQ-UI-20 stays OPEN).** Async values
  use an ordinary app enum in `State<T>`. Nothing in the language enforces
  `Loading` / `Ready` / `Error` shape.
- **No error boundaries.** Errors are values rendered by ordinary `match` or
  `if` (§10). Panics still abort (panic = abort).
- **Single-threaded executor only.** Tasks run on the UI thread. There is no
  worker offload (`spawn_blocking`). Send classification (X-29 / E0603) is a
  Core prerequisite and is not implemented. Futures are `!Send` by convention.
- **Rust mirror has no spawn API.** `runtime/nexa-ui/src/lib.rs` does not yet
  implement `ui::spawn`, task scopes, or the drain path. Parity is covered by
  the C tests only.
- **Bounded drain aborts the process.** A task that ignores cancellation for
  more than `NX_UI_SHUTDOWN_DRAIN_TURNS` (50) turns panics at root exit. There
  is no per-task timeout, and nothing can be recovered.
- **No task de-duplication.** Each spawn creates a new task. The §7.4.5
  generation-counter idiom is the recommended guard, and it is the app's job.
- **Doctest gap in this environment.** The provisioned toolchain
  (`arena-rust-toolchain` 1.97.0) omits `rustdoc` by design. The 28 doctest
  targets therefore cannot execute here, and `cargo test --workspace` exits
  nonzero. The non-doctest suite is unaffected.

## Async fn lowering and `ui::spawn` emission (Phase 09 9B.5b)

Implemented in 9B.5b (see `reports/PHASE_09_9B5B_REPORT.md` and ADR-0022). The
subset the async state sample needs is lowered to C. The rest of async stays
rejected with E0801.

- **Supported.** `async fn` items with Copy or `take` (owned) parameters,
  `.await` on an async fn, and `ui::spawn(future)` inside a component's `on
  mount` or hook/handler bodies. Each spawn runs on the instance's task scope.
- **`Handler::new_async` is not available (runtime/profile limitation, not a
  9B.5b blocker).** The `move |e| async move { … }` handler form needs the
  `nxr-async` runtime profile, which is not in the codegen profile set.
  Diagnostic: E0801 "`Handler::new_async` requires `nxr-async`". Async handler
  lifetime per OQ-UI-7 is therefore implemented only through `ui::spawn` in
  hooks; the handler route stays open until `nxr-async` is provided.
- **Async blocks are not lowered.** `async move { … }` as a value (outside an
  `async fn` or a handler) is still E0801 (`nxr-async`).
- **Borrow parameters of an async fn must be Copy or `take`.** A non-Copy or
  mutable `borrow` parameter of an async fn is rejected in codegen with E0920
  (unlowerable construct). Caller-owned storage cannot outlive the frame.
- **`Future<T>` cannot be named in source (sema E0101).** An async fn is called
  and awaited, but cannot be stored in a typed parameter or field.
- **Cancellation drops the frame only through the scope's drain.** A cancelled
  task is polled once with `cancelled = true`, which returns READY at once, and
  its drop glue frees the frame and the initialized locals. Verified under
  ASan+LSan: a task cancelled before its first poll (root exit before the first
  tick, 9B.6b test `async_root_exit_before_first_poll_cancels_task_and_drops_slots`)
  and a task cancelled while suspended at an await (C-level test
  `suspended_frame_cancel_drops_awaited_child_once_under_asan_lsan`). The second
  case uses a hand-built pending child, because no Nexa-source await can pend.
  An end-to-end suspended cancel is not available until a Nexa-level pending
  future exists (see 9B.6b).
- **Node-holding `take` pin walk (documented limitation, not changed in 9B.5b).**
  A `take` type that holds node handles beyond a direct `Vec<ui::Node>` is not
  pinned. The 9B.6a-pin section above describes the open shapes. Async tasks
  do not change this.
- **The `ui::spawn` ctx capture depends on the HIR exception.** `ui::spawn` in
  a component body lowers to `ui::__spawn(__ctx, f)` (ADR-0022). Only
  `ui::spawn` is rewritten. Any other frozen-stage change needs its own record.

## `nxr_async::sleep` suspension (Phase 13C-pending-future impl-1, 2026-12-29)

Implemented in impl-1 (see `reports/PHASE_13_13C_PENDING_FUTURE_IMPL_1_REPORT.md`
and ADR-0055; design `PHASE_13_13C_PENDING_FUTURE_DESIGN.md`).

- **`nxr_async::sleep(d).await` suspends across turns** under the `nxr-ui` /
  `nxr-async` profiles. The builtin lowers to a timer await child (MIR
  `RuntimeOp::Timer`; generated C runtime-private frame via
  `nx_ui_timer_frame_create`; poll returns PENDING until the monotonic
  deadline, then READY; `sleep(0)` is READY on the current turn; firing is
  quantized to pump turns, never before the deadline; cancellation polls the
  child with `cancelled = true` (READY at once) and the frame drops exactly
  once — verified under ASan+LSan end to end and at the C ABI). The timer path
  has **no reactor dependency**. The `nxr-core` profile still rejects
  `sleep` with E0801. `Handler::new_async`, async blocks, and every other
  gate are unchanged from 9B.6b.
- **OQ-UI-20 stays OPEN (deferral ratified, 2026-12-29).** First-class
  async-state syntax, an implicit async initializer, or a `Future<T>` state
  payload contract was **not** added. Enum-backed `State<T>` with
  `Loading` / `Ready(T)` / `Failed(E)` and scoped `ui::spawn` remains the
  specified, only supported async-state pattern (STATE_MODEL §9). Re-opening
  requires a future commission with (a) MVP sample evidence that the enum
  pattern fails a real requirement, (b) a concrete Compact/Pro semantics +
  grammar proposal via freeze-lift ADRs (STATE_MODEL §9, UI_LANGUAGE §2/§3),
  and (c) cancellation/error/`ui::run` semantics specified.
- The 9B.6b "**No Nexa-level pending future**" bullet above is superseded
  *for the timer path only*; its C-level suspended-cancel evidence and its
  first-poll/cancellation facts remain accurate for every other await shape.
  Any other use of "every Nexa-source `await` completes on its first poll"
  in older documents refers to the pre-impl-1 state and is superseded for
  `sleep` only.

## Async state end-to-end and the `State<T>` read fix (Phase 09 9B.6b)

Verified in 9B.6b (see `reports/PHASE_09_9B6B_REPORT.md`): the Nexa-source
async state sample under ASan+LSan covers loading→ready, loading→error with
the Retry path, state consistency across a sequence of completions, unmount
and remount, and root exit before the first poll. Each sample has a Compact
and Pro twin with identical traces (STATE_MODEL §12, §17).

- **No Nexa-level pending future (gap, documented; not added in 9B.6b).**
  Every Nexa-source `await` completes on its first poll, because the language
  has no builtin that returns PENDING. A suspended frame, and so the cancel of
  an in-flight `await`, exists only in C. The C-level test
  `suspended_frame_cancel_drops_awaited_child_once_under_asan_lsan` checks the
  three facts directly: a cancelled poll returns READY without polling the
  child, and the child drops once. An end-to-end suspended cancel waits on a
  Nexa-level pending future. Adding one needs a builtin, and sema is frozen,
  so it is a separate decision (not made here).
- **`Future<T>` is not nameable in source (sema E0101).** Unchanged from 9B.5b.
- **Task-turn order decides what "before the first poll" means.** Each input
  tick runs event dispatch, then one task turn, then schedule execute, and the
  instance is removed at schedule execute. A `ui::spawn` in `on mount` is
  therefore polled on the first tick after mount, before any event-driven
  removal can commit. The body runs, and its write lands in a slot that is
  then retired. A task is cancelled before its first poll only when
  `nx_ui_run` exits before any tick, which the root-exit e2e test covers.
- **`Handler::new_async` stays gated behind `nxr-async` (unchanged).** The
  `move |e| async move { … }` handler form still raises E0801. Its soundness
  for `!Send` captures depends on Core Send classification (STATE_MODEL §18,
  X-29), which is BLOCKED. OQ-UI-7 is served only by `ui::spawn` in hooks and
  handlers. OQ-UI-20 and OQ-UI-21 stay OPEN.
- **Node-holding `take` pin walk (unchanged; documented limitation).** The
  9B.6a-pin section above describes it. Async tasks do not change it.
- **`State<T>` read through a borrow argument (fixed in 9B.6b, MIR-only).** A
  `State::get`, `get_clone`, or `replace` result passed to a `borrow` parameter
  used to read at the pointer size, and the runtime panicked with "ui state read
  with mismatched size". The defect predates 9B.6b: it reproduces at base
  `742196b` with a synchronous `show(round.get())`. The fix changes the MIR
  operand type to the payload `T`. It is a semantic change in MIR, covered by
  the regression test `state_get_as_borrow_argument_reads_payload_value`.

## Core enum match ownership (P0.1, ADR-0034)

P0.1 is implemented and verified for the tested Core enum-match ownership
shapes. The temporary C-emitter declaration gate for non-Copy user enums has
been removed. Ordinary non-State matches may now construct, inspect, consume,
and clean up non-Copy `Option<T>`, `Result<T, E>`, and user-enum payloads
without the old blanket declaration diagnostic.

Verified behavior:

- In a borrowed match, non-Copy payload bindings are scoped shared or mutable
  views according to the scrutinee's mode; Copy payloads remain copied. A
  borrowed payload cannot be materialized as an owned value or returned as an
  owned value (E0201).
- An owned, drop-needing match retains one owner through pattern tests and
  guards. Guard-visible bindings are borrowed until the guard succeeds. On a
  selected arm, moved bindings transfer ownership and wildcard/unbound/partial
  remainders are dropped once; failed guards preserve the scrutinee for later
  arms.
- MIR verification tracks statically selected enum payload paths and active
  variants without changing the frozen HIR/MIR schemas. It rejects moves from
  borrowed enum payloads, payload projections without a matching discriminant
  proof, inconsistent path moves at branch joins, parent drops after a
  projected move, and dynamic-index enum payload moves that are not tracked.
- Sanitizer regressions cover borrowed and owned `Option<String>` and
  `Result<String, I32>`, user enums with `String`, `Vec`, Copy and custom-Drop
  fields, nested struct and generic enum payloads, guard success/failure, and
  wildcard/partial cleanup. Generated C is run at O0 and O2 under ASan/UBSan
  with LSan enabled; the custom `Probe::drop` counter asserts exactly six drops
  in both matrices.
- **Phase 13A (13A-impl-1, ADR-0047, 2026-12-27) extended this evidence**
  with nested and remainder shapes, without changing any gate or the
  bounded contract: nested enum-in-enum owned matches whose remainders carry
  a custom-`Drop` `Probe` (binding arm, inner wildcard arm and outer wildcard
  arm; `Option<Result<Probe, I32>>`), a combined `Result<Option<Probe>>`
  two-level owned match dropping each level's remainder exactly once, a
  custom-`Drop` field inside a wildcard remainder of a nested enum
  (`Option<Result<HolderD, I32>>` with `HolderD { probe: Probe, .. }`, plus the
  `Option<HolderD>` top-level wildcard), a nested guard whose failure edge
  preserves the owned scrutinee (success and failure arms both bind `p` and
  drop it exactly once, `Option<Option<Probe>>`), and a borrowed match whose
  payload-derived views are used inside the arm with the scrutinee reusable
  by a later match. All added fixtures run at O0 and O2 under ASan/UBSan with
  LSan enabled and assert exact `Probe::drop` counts; the pre-existing matrix
  and its `DDDDDD` assertion are unchanged. See
  `reports/PHASE_13_13A_IMPL_1_REPORT.md`.

The verified boundary is deliberately narrower than a general move/drop-flag
system. The new path proof covers statically selected enum-pattern projections;
non-enum partial moves, general dynamic-index/dereference overlap, and
reinitialization after a partial move remain outside this P0.1 proof. The MIR
lowerer diagnoses unsupported partial moves from a value with user-defined
`Drop` rather than synthesizing conditional field drop glue. Do not infer that
all aggregate moves, assignments, or projections are now universally safe.

The separate State-operation fences remain in place: non-Copy enum and
interior-mutability payloads are still rejected by the relevant State `set`,
`replace`, `with`, `get_clone`, and `update` policies (including their existing
E0920 diagnostics). General non-Copy `.clone()` support is also still separate.
P0.1 does not address the owned-event temporary leak (P0.2), general
partial-move/reassignment work (P1), or Clone/State feature expansion (P2).
P0.3 one-shot State closure cleanup is separately verified in Phase 10.5d
(ADR-0036).

Regression evidence is in `compiler/nexa-codegen-c/tests/enum_match_ownership.rs`,
`compiler/nexa-codegen-c/tests/enum_payload_workaround.rs`, and the six
ownership-path verifier tests in `compiler/nexa-mir/src/verify.rs`. See
`reports/PHASE_10_5B_REPORT.md` for baseline/aggregate results, exact sanitizer
commands, the retained State gates, and limitations.

## Reactive composition: composed children (Phase 09 9B.6a-fix, 9B.6a-spec, 9B.6a-pin)

Fixed in 9B.6a-fix (see `reports/PHASE_09_9B6A_FIX_REPORT.md`): a composed
child whose properties are scalars (by value or `borrow`), `borrow str` literals,
or `take Handler<E>` is registered with the scheduler at each parent call. Its own
state writes re-render only that child, a clean sibling and a clean parent are
not rendered, and the child keeps its state across parent renders. A `borrow`
scalar or `Copy` value is read through runtime-owned storage that the parent
refreshes on each render, so no pointer into the parent's render frame is used
for these shapes.

Resolved in 9B.6a-spec (see `reports/PHASE_09_9B6A_SPEC_REPORT.md` and
ADR-0021; normative text in UI_LANGUAGE §4.2, §4.3, §8.5, §9.6, V-13 and
STATE_MODEL §5.4):

- **Q1 — `borrow` across element sites.** A non-Copy `borrow` argument, a
  forwarded `borrow` property, and a `str` view that is not a string literal are
  rejected with **E0412** at the element call. The check runs in the
  generated-C backend. The sema element-site check is the target and is a
  follow-up, because sema is frozen for this step. A `Copy` value and a literal
  `str` are stored by value and re-render alone. Consequence: forwarding a
  non-Copy `borrow` to a child is rejected, and the outer component must take the
  value.
- **Q3 — empty pager.** The V-13 guard is corrected in both forms to
  `page_count > 0 && page >= page_count`. At count 0 the Pager renders `No pages`
  and performs no write. A test keeps the previous wording to pin the §8.5
  diagnostic.

Resolved in 9B.6a-pin (see `reports/PHASE_09_9B6A_PIN_REPORT.md`):

- **Q2 — non-Copy `take` properties and `children` on a child-only render.** A
  composed child that takes a `Vec<ui::Node>` (or `children`) keeps its node
  handles in its env. Each handle is pinned at registration, and the pins are
  released when the env is dropped. The detached-node sweep skips pinned nodes,
  and parent re-delivery releases the old pins after the parent's commit. A child
  -only render keeps its children. Other owned `take` values (for example `String`)
  are cloned per render and dropped by the env.

Still open:

- **Node-holding `take` shapes keep the direct call.** A `take` type that holds
  a node handle other than a direct `Vec<ui::Node>`, such as a struct with a
  `Vec<ui::Node>` field or an `Option<ui::Node>`, is not registered. Its child
  has no env. A write in that child re-renders through the parent, the
  pre-9B.6a-fix behaviour, so §5.1 is not met for that shape. No runaway, leak,
  or use-after-free was observed in the probe. Extending the pin to these types
  needs a generated walk of their node fields. That is not in 9B.6a-pin.
- **Moving a `String` into a builtin `str` prop leaks (pre-existing).** The
  moved `String` is not freed at the root level either. The test
  `composed_take_string_child_only_and_redelivery_keep_value` reads the value
  without moving it. The owner is a later phase (9C/9D), not 9B.6a.
- **Literal recognition is a MIR-level analysis.** A `str` is a literal only when
  every definition is a string constant, through `Use` copies. A parameter, a call
  result, or a local with several definitions is not. The check does not use
  sema's knowledge of static lifetimes.
- **Hook follow-up renders are applied at the next input tick.** `nx_ui_run`
  performs one schedule tick per pump-served input; a write from an `on update`
  hook is drained at the next input or when the pump ends. The pump API has no
  input-free tick (OQ-UI-21 stays OPEN), so the follow-up render of a hook write
  is delayed until the next input.
- **Generated code does not abort-recover child props.** Component renders abort
  on panic (ADR-0005); the runtime's failed-render path is exercised only by
  harness closures.

## Phase 09 9E (text pipeline, graphics primitives, accessibility)

Implemented 2026-12-19; see `reports/PHASE_09_9E_IMPL_REPORT.md` for the
full decision ledger (D-1..D-21). What is deliberately **not** claimed:

- **Cross-platform text parity (NFR-LAY-01/01b) is unverified.** The
  geometry-bit-identical claim requires the Android parity runner and a
  cross-host comparison run; none has been executed. (An Android CI
  environment exists since OQ-3 resolved 2026-12-19 — API 35 emulator + owner
  device — but the parity *runner* is still unbuilt, so T-PAR-TXT stays
  deferred.) The claim's *inputs* are pinned instead: vendored
  rustybuzz 0.20.1 + unicode-bidi 0.3.18 + unicode-linebreak 0.1.5 and the
  10-face Noto subset stack, all with recorded sha256s
  (`vendor/text-shaper/README.md`, `vendor/fonts/README.md`).
- **No platform font stacks.** The MVP 4 stack is the bundled Noto set only;
  hosts must not substitute system fonts for measured text (they would break
  the parity claim). U+2212 (minus sign) is unmapped in the stack; emoji/CJK
  faces are absent (OQ-TXT-03, TXT-R-08 typed errors).
  **Surface behaviour verified 2026-12-26 (Phase 12G, per plan §5.6 item 5):**
  what an uncovered codepoint *does* depends on which surface you are looking
  at, and the earlier "yields a labelled placeholder glyph" wording was too
  broad. `nexa preview` / `nexa screenshot` (9C measure → 9E shaping → 10C SVG)
  reject the text with a typed `UnsupportedCharacter` and write a visible
  `[structural-error]` document (exit 1) — **no placeholder glyph is drawn** for
  U+2212, CJK or emoji. The 9D display list *does* carry
  `Command::TextPlaceholder` (with `TextShapeError::placeholder_label`), but it
  is emitted when a text node has **no shaped binding**, which is a different
  condition. The TUI frame writes the string verbatim — logical order, no
  shaping, so RTL text is *not* reordered there — while the SVG path applies
  bidi and emits RTL runs in visual order. Evidence:
  `benchmarks/workloads/i18n/*.nx`,
  `docs/release/evidence/text_shaper_probe.json` and
  `reports/PHASE_12_12G_REPORT.md` §9. Nothing here resolves OQ-TXT-03/04/05;
  NFR-I18N-01 and cross-host parity (NFR-LAY-01) remain unverified.
- **Line-break tables are shipped pre-generated** (Unicode 15.0.0,
  conformance-verified) because crates.io is unreachable in the build
  environment; the upstream generator was patched std-only
  (`vendor/text-shaper/README.md`, patch 6). A final line without a trailing
  newline counts as its own line (impl decision D-4).
- **TextField `value` reaches semantics only when the host resolves it.** Per ADR-0051 (2026-12-26, 13C-textfield): the default Semantics IR build still reports `value: None` (nothing reads `State<String>` during scene build/paint — unchanged); hosts that resolve bound slots via `UiRuntime::resolved_text_values` and call `build_semantics_with_values` get `value: Some(s)`. `TextField` still cannot be disabled (OQ-A11Y-02, DECIDED not-MVP-4).
- **Focus restoration is not implemented.** Focus loss on unmount clears to
  none (OQ-A11Y-03 decision); no nearest-ancestor restoration exists.
- **No screen-reader verification.** Accessibility behaviours have never been
  observed under TalkBack or any screen reader (OQ-A11Y-05 open). The verify
  app computes the Semantics IR on-device (its diagnostics appear in the CI
  `NEXA_UI_OK` summary), but that is engine output, not a screen-reader
  session; platform mapping (9G) and Tier 2 verification remain open, and
  `ACCESSIBILITY.md` §12's non-claims stand. No WCAG/VPAT/conformance claim
  is made.
- **Theme values are placeholders.** The default palette is explicitly not a
  design deliverable (two disabled-text values adjusted for the §8 ≥3:1
  floor, impl decision D-10); custom brand themes cannot be loaded
  (OQ-GFX-02); the shipped high-contrast values are engine-authored to §8,
  not reviewed by a designer.
- **Images never decode and vector assets never load at runtime.** Every
  `Image` resolves to a token-filled placeholder with a diagnostic
  (OQ-GFX-03, GFX-R-08); vector assets are build-time raster sources only —
  no runtime path-parse-and-draw exists (Phase 10+).
- **No performance claims.** Shaping, semantics construction, and theme
  lookup costs are unmeasured; the bounded caches (text metrics, 1024
  entries) are correctness devices, not benchmarks.

## CI fmt gate scope (Hygiene Fix 2)

**Policy (2026-12-19):** the `cargo fmt --check` gate in CI (and the
CONTRIBUTING checklist) is scoped to **first-party, non-frozen crates only**
(25 crates — everything in `cargo metadata` except `vendor/**` and the frozen
front-end crates `nexa-parser`, `nexa-sema`, `nexa-hir`). Rationale:

- **Vendored sources are excluded** because they must stay byte-exact to
  their upstreams (provenance and patch accounting in
  `vendor/text-shaper/README.md`); reformatting them would break the
  upstream-diff story. This mirrors the docs link-check exclusion (audit
  F-05).
- **Frozen crates are excluded** because they are not rustfmt-clean by
  design: 33 files carry pre-existing drift (11 `nexa-parser`, 22
  `nexa-sema`), and the front-end freeze forbids formatting-only edits.
  When the freeze lifts, these crates should be formatted and re-included
  in the gate.

Consequences and honesty notes:

- `cargo fmt --all -- --check` still exits 1 on this repository (256 file
  diffs: 223 vendor + 33 frozen). That is expected and record-only; the
  scoped gate is what CI enforces. Contributors should use the scoped
  command (see `CONTRIBUTING.md`), not `--all`.
- The clippy gate is **not** scoped: `cargo clippy --workspace --all-targets
  -- -D warnings` runs over the whole workspace and is green (Hygiene Fix 2,
  ADR-0030). Any new clippy warning in a frozen crate is again `BLOCKED`
  under the normal freeze rule.

## Phase 09 closure — Android verification limitations (2026-12-19/20)

Phase 9 is closed **`PASSED_WITH_DOCUMENTED_LIMITATIONS`**. The Android
criterion is verified (CI runs 50591046306 / 50591050127 / 50591996320: debug
APK built from the 9G generators + SDK/NDK + Gradle, installed and launched on
an API 35 x86_64 emulator, `NEXA_UI_OK` on-device engine marker; plus an
owner-reported manual physical-device install — human verification, **not**
automated CI). The limitations that keep the status below plain `PASSED`, and
that any consumer of the Android deliverable must know:

- **No on-screen pixel host renderer until Phase 10.** The verify app runs the
  real engine and displays its result via a `TextView`; rasterizing the
  `Scene`/`DisplayList` onto a surface is Phase 10 scope. Nothing in this
  deliverable demonstrates pixel output of the Nexa scene.
- **Automated CI is emulator-only** (API 35 x86_64). There is no automated
  physical-device CI; the physical-device install is owner-reported manual
  verification and is always labelled as such in the reports.
- **No CI-observed arm64 execution evidence.** The emulator executes the
  x86_64 native library; `arm64-v8a` is built from the same source and its
  only execution evidence is the owner's manual install.
- **No TalkBack / screen-reader sessions** (see the 9E section above;
  OQ-A11Y-05 stays open).
- **No release signing / AAB / Play distribution.** Debug keystore only — no
  signing keys or secrets exist in the repository (standing rule).
- **Experiment 9A measurements were never executed** (JNI bridge overhead,
  stripped `.so` size + 16 KB ELF alignment, RTL shaping quality; NDK r30
  protocol in ADR-0014). The APK build used NDK r28. These are recorded as
  unmeasured, not claimed; they are a follow-up, not a Phase 9 gate.

**Resolved during closure (recorded for history, not current limitations):**
the two intermittent `nexa-http` flakes were each root-caused and fixed
test-side 2026-12-20 (assertions unchanged): `the_per_connection_request_cap_is_enforced`
(one `read(512)` per request vs the server's two-write responses) and
`concurrent_clients_are_all_served` (the test asserted the server-side
teardown counter before workers observed client EOFs). Verified 40/40 and
60/60 + 30/30 under the reproducing stresses plus 913/0/0 full suite. The
flaked CI run ids and full analyses stay in `docs/testing/TESTING.md` and
`reports/PHASE_09_CLOSURE_UPDATE_REPORT.md` §6.

## Phase 10 10B preview evaluator (TUI preview)

The bounded preview engine (`tools/nexa-preview`) stands in for codegen after
MIR (ADR-0032) and drives the real runtime with schedule-compute/execute —
never `ui::run` (PREVIEW_ARCHITECTURE §7). Known boundaries:

- **View-position `for`-loop children do not reach MIR (front-end gap).**
  `for` loops over ranges and `Vec` places lower fine in plain function
  bodies, but a `for` inside a `view` block fails MIR lowering with E0913 in
  the children desugaring (`use of moved local`), including the repo's own
  `v02_notes`/`v03_todo_list` HIR fixtures. This is a frozen front-end
  (parser/sema/HIR/MIR-lowering) limitation, outside 10B's additive-only MIR
  policy, so the preview does not work around it: tables/lists render through
  fixed/conditional children and `Vec<Node>` composition, and keyed contexts
  (`UiContextKeyed`/`UiKey*`) are evaluated whenever the MIR carries them.
- **Fixture codec is STATE_MODEL §16 JSON v1 only.** Values outside the codec
  report `NotFixtureable` (OQ-UI-23 stays OPEN); per-instance selectors and
  arbitrary-type codecs are not implemented.
- **Inspector transport is in-process/CLI-local** (OQ-UI-22 stays OPEN):
  `nexa.ui.state-inspector/v1` snapshots are produced per artifact; there is
  no remote/attached-debugger transport.
- **TUI v1 async, navigation, and animation are empty** in the subset
  manifest; hitting them yields `UnsupportedInPreview` + a placeholder rather
  than invented behavior. (13C-animations, 2026-12-26: additive DisplayList
  v2 transform/opacity commands landed under ADR-0052 — the subset manifest
  itself is unchanged; `render_frame_annotated` only appends a labelled
  `[transition: …]` footer when the caller opts in.)
- **Mock clock is a logical counter and mock randomness is a seeded LCG** by
  design (determinism §6); wall-clock and system entropy never enter outputs.
- **Event payload dialect** is the preview's v1 JSON record codec; typed event
  dialects beyond it remain OQ-PRV territory (OPEN).

## Phase 10 10C SVG preview pipeline (Workstream 3)

The SVG preview (`tools/nexa-preview/src/svg.rs`, `nexa preview … --device/
--theme/--bounds` → `preview.svg`) projects the same deterministic 9C layout,
9D scene/display list and 9E shaped text into deterministic SVG XML
(`docs/ui/SVG_PREVIEW.md` is the consumer contract). Documented limitations:

- **Text is a documented approximation, never pixel-perfect native.** Glyph
  outlines are not embedded; each 9E shaped run renders as viewer-font
  `<text>` at the shaped baselines/offsets with the role's nominal em size.
  Line breaks and geometry follow the 9C/9E deterministic pipeline exactly;
  glyph shapes do not. The provenance `simulated_aspects` records the
  approximation and the `SIMULATED PREVIEW · <mode>` badge is always present
  on preview outputs.
- **Native leaves render as placeholders.** `PresentNativeLeaf` (text-input
  slots) cannot host a platform view inside SVG; the exact engine frame is
  drawn as a labelled dashed slot (`native_slots` capability = false).
- **Custom viewport sizes do not adapt content** (`preserveAspectRatio=
  "none"`, 1:1 dp); no responsive adaptation is claimed — the same fixed
  layout at a different canvas size.
- **Built-in themes only** (`nexa-light`, `nexa-dark`, `nexa-high-contrast-
  light`, `nexa-high-contrast-dark`); custom brand themes remain OPEN under
  OQ-GFX-02 and unknown ids are rejected.
- **Structural failures** (invalid viewport/theme, 9C layout or 9D scene
  errors) produce a visible `[structural-error]` document; renderable
  failures (images, native slots, unshaped text) render as dashed
  placeholders rather than disappearing.
- **10B limitation preserved:** keyed `view for` remains unlowerable
  (E0913, frozen MIR-lowering gap) — the SVG pipeline does not work around
  it; lists render through the documented fixed-children route. Static
  nested `<g>` projections of v2 transition scopes are available since
  ADR-0052 (13C-animations); no animation playback is claimed.

## Phase 10 10D screenshot command (Workstream 4)

`nexa screenshot` produces deterministic **SVG** screenshots reusing the 10C
pipeline (`docs/ui/SVG_PREVIEW.md` §8). Documented limitations:

- **PNG output is not implemented and never faked.** Honest rasterization
  needs a font/pixel rasterizer: no such dependency exists in-tree (adding
  external rasterizers is out of scope) and hand-rolling one would implement
  the out-of-scope native host pixel renderer and fake text (9E runs carry
  positions, not outlines). Choosing a normative raster representation is
  the **OPEN question OQ-PRV-01** (PREVIEW_ARCHITECTURE §8), which stays
  open. `--format png` is rejected with an explicit message.
- **Output paths are bounded** to the invocation working directory
  (lexical + canonical; symlink escapes rejected) — the §7 W4 must-not
  "accept unbounded sizes/paths" rule. Sizes are bounded (`1..=8192dp`).
- Screenshots are **simulated vector previews, never pixel-perfect native
  screenshots**; the `SIMULATED PREVIEW` badge and provenance envelope are
  carried on every artifact.
- The same 10B limitation set applies (keyed `view for` E0913 unlowerable —
  respected, not worked around; mock/fixture/inspector OPEN items unchanged).

## Phase 11B read-only Agent API & Context-Efficient Operations

`nexa agent serve` and `compiler/nexa-agent` implement the Phase 11B read-only
JSON-RPC 2.0 stdio server (`docs/tooling/AGENT_API.md`). Documented limitations
and boundaries:

- **Read-only in 11B; write/refactor/patch operations remain deferred to 11C/11D.**
  All mutating methods (`edit/refactor`, `patch/preview`, `patch/apply`,
  `patch/rollback`) fail deterministically with `AGT_WRITES_DISABLED` (`-32003`)
  in default `read_only` mode and `AGT_UNSUPPORTED_CAPABILITY` (`-32011`) when
  `--allow-writes` is passed in 11B. `build/incremental` with `repair: "syntax"`
  also fails with `AGT_WRITES_DISABLED`.
- **Strictly stdio JSON-RPC 2.0; no TCP listener or Unix domain socket.**
  No network port is opened; shared warm LSP/Agent socket transport remains OPEN
  under `OQ-AGT-01`.
- **Frozen front end untouched; diagnostics & overlays consume public AST/sema
  APIs only.** `compiler/nexa-parser`, `compiler/nexa-sema`, and
  `compiler/nexa-hir` remain completely unmodified.
- **Preview requests remain read-only and deterministic.** `preview/request`
  reuses `nexa-preview` SVG sanitization and redacted `nexa.ui.state-inspector/v1`
  with mandatory `SIMULATED PREVIEW` / `STATIC ANALYSIS` badges; `OQ-UI-22`,
  `OQ-UI-23`, and `OQ-PRV-01..04` remain explicitly OPEN.
- **No git-revision diffing in `symbols/changed`.** In 11B, `symbols/changed`
  compares explicit `baseline_files` or an in-session `baseline_digest` cached in
  the bounded per-server `baseline_cache` (up to 32 snapshots); git-revision and
  `.nexa/agent-tx/` baseline resolution land in Phase 11C/11D.

## Phase 11C NACR Recovery Stages A–E (`compiler/nexa-recovery`, `compiler/nexa-build`, CLI)

Phase 11C implements the bounded safe subset of NACR across Stages A–E
(`docs/compiler/RECOVERY_ENGINE.md`, `ADR-0043`) without modifying frozen
`compiler/nexa-parser`, `compiler/nexa-sema`, or `compiler/nexa-hir`. Honest
documented limitations and open questions:

- **Frozen front end untouched (`OQ-REC-02` remains OPEN).** Stage A/B/C operate
  strictly over existing public APIs of `nexa-lexer`, `nexa-parser`, and
  `nexa-sema`. Intra-package `--keep-going` isolates at package/target boundaries
  and per-file parse boundaries (`isolate_source_files`); deeper per-module
  partial `SemanticModel` extraction inside frozen `nexa-sema` remains explicitly
  **OPEN** under `OQ-REC-02`.
- **VCS tracking and GC policy for `.nexa/agent-tx/` (`OQ-REC-01` remains OPEN).**
  `.nexa/partial/` is added to `.gitignore` and cleaned by `nexa clean`, while
  `.nexa/agent-tx/` snapshots and `audit.jsonl` are preserved on disk across
  `nexa clean`. Whether `.nexa/agent-tx/` should be git-ignored by default or
  optionally committed in team repositories, and snapshot retention/GC policy,
  remain explicitly **OPEN** under `OQ-REC-01`.
- **Bounded deterministic `T1` syntax ruleset.** `--repair=syntax` applies only
  unambiguous deterministic syntax fixes (`confidence >= 0.95`: unclosed
  delimiters/comments, Pro missing `;`, match-arm `=>`, list commas, non-NFC
  identifiers) and refuses to touch string literals or security-sensitive regions
  (`unsafe`, FFI, auth/authz/crypto/payments/persistence/concurrency). Unfixable
  errors always remain errors and exit non-zero; arbitrary grammar synthesis is
  not implemented or claimed.
- **No automated `T2` or `T3` semantic edits.** Stage B `T2` suggestions are
  strictly advisory and require explicit `--approve` / `--approval-token` via
  `nexa repair apply`; `T3` (auth/authz/crypto/payments/persistence/concurrency/
  `unsafe`/FFI/`E0401`–`E0421`/`E0501`–`E0503`/`E0601`–`E0603`/`E0920`) and
  `ADR-0034` semantic-editing debt items are hard-blocked (`blocked_t3` /
  `blocked_adr0034`).
- **No production partial builds.** `DEGRADED`, `PREVIEW_ONLY`, and `FAILED`
  never emit production artifacts, never write production `nexa-build::cas`,
  always set `release_eligible: false`, and exit non-zero on `nexa build`
  (`--allow-partial` is refused on `nexa build` with `E0850`).
- **Agent API mutating write-gating (`patch/preview`, `patch/apply`,
  `patch/rollback`, `build/incremental` syntax repair) remains deferred to 11D.**
  In 11C, `preview/request` `allow_partial: true` integrates Stage C/D component
  isolation, while `nexa agent serve` remains read-only by default (`11D` wires
  `.nexa/agent-tx/` and `BuildState` into write-gated Agent RPC methods).
- **Preserved OPEN questions:** `OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01..04`,
  `OQ-AGT-01`, `OQ-REC-01`, and `OQ-REC-02` remain explicitly **OPEN**.

## Phase 11D Semantic Editing & Write-Gated Agent API (`compiler/nexa-edit`, `compiler/nexa-agent`, `compiler/nexa`)

Phase 11D implements `compiler/nexa-edit` (all 7 semantic editing operations, lossless token-trivia overlay, ADR-0009/ADR-0034 gates, and `TxStore`-backed apply/rollback) and wires all 21 Agent API methods (including `edit/refactor`, `patch/preview`, `patch/apply`, `patch/rollback`, `symbols/changed(baseline_tx_id)`, and NACR `build/incremental(repair="suggest"|"syntax")`) behind `nexa agent serve --allow-writes`. Honest documented limitations and boundaries:

- **Frozen front end untouched (`nexa-parser`, `nexa-sema`, `nexa-hir`).** `nexa-edit` builds `LosslessSourceIndex` read-only over `nexa-lexer`, `nexa-parser`, and `nexa-sema` (`ADR-0042 §2`).
- **Whole-file `nexa fmt` still drops comments (`OQ-EDT-01` remains OPEN).** `compiler/nexa-format` is intentionally unmodified in 11D; `format_affected_region` in `nexa-edit` preserves 100% of comments and literals for localized formatting, while whole-file `nexa fmt` remains unchanged until `OQ-EDT-01` is resolved. **12B addendum (PD-10, 2026-12-25):** the CLI now *refuses* to whole-file-format any file containing comments (all modes, non-zero exit, file untouched) instead of silently deleting them; the internal AST printer is unchanged and comment-preserving whole-file formatting remains future work. `OQ-EDT-01` is mitigated at the CLI boundary, **not** resolved.
- **`extract_function` scope & ADR-0034 Core fences (`OQ-EDT-02` remains OPEN).** `extract_function` supports pure synchronous Copy / explicit-borrow slices in Compact and Pro surfaces. Slices touching `State<T>`, `Shared`, `Mutex`, `RefCell`, `LocalCell`, `Box`, ownership-sensitive modes or non-Copy types, `async fn`/`.await`, `defer`, `return`/`break`/`continue`/`?`, UI `component` (`state`/`view`), `extern` blocks, multi-return borrow origins (`E0411`), or `unsafe` fail closed with `AGT_CORE_WRITE_GATED` (`-32006`) or `AGT_TIER3_BLOCKED` (`-32008`).
- **Conservative `T1` vs `T2` tiering on declarations.** Adding a private (non-`pub`) declaration is `T1`; adding a `pub` declaration, renaming a symbol, or changing a type is `T2` and requires explicit `approved: true` or non-empty `approval_token` (`AGT_APPROVAL_REQUIRED`, `-32007`). `T3` edits (`extern "C"` / `#[repr(C)]` rename, `unsafe`, raw pointers, builtins, security-sensitive code) are always hard-blocked (`AGT_TIER3_BLOCKED`, `-32008`) even when an approval token is supplied.
- **Manual user-edit protection on rollback.** `patch/rollback` and `rollback_workspace_transaction` verify current file SHA-256 against the recorded post-image digest before restoring; any post-apply manual user edit causes fail-closed refusal (`AGT_PREIMAGE_MISMATCH`, `-32009`) with user edits preserved untouched.
- **Preserved OPEN questions:** `OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01..04`, `OQ-AGT-01..03`, `OQ-EDT-01..02`, and `OQ-REC-01..02` all remain explicitly **OPEN**.

## Phase 11E Package Manager (W5: `compiler/nexa-pkg`, additive `compiler/nexa-build`, CLI)

Phase 11E implements the W5 package manager (`docs/tooling/PACKAGE_MANAGER.md`,
`docs/tooling/REGISTRY_SECURITY.md`, `ADR-0015`, `ADR-0044`) without modifying
frozen `compiler/nexa-parser`, `compiler/nexa-sema`, or `compiler/nexa-hir`.
Honest documented boundaries:

- **No public registry service or remote publishing.** All registry resolution,
  fetch, update, vendor, and audit functionality operates strictly against local
  `file://` `nexa-index/v1` mirrors (and local path / pinned git commit metadata).
  No public registry is deployed, contacted, or claimed.
- **Pure-Rust deterministic `.nxpkg` archive format (`E0837`/`E0838`).**
  Archive packing and extraction use a self-contained `#![forbid(unsafe_code)]`
  POSIX ustar tar encoder/decoder and a pure-Rust zstd decoder supporting raw
  and RLE blocks (sufficient for deterministic zero-code-execution packages and
  adversarial conformance fixtures); full FSE/Huffman zstd decompression and
  external tar/zstd subprocesses are intentionally not implemented.
- **Local mirror signing & trust boundary.** `nexa-index/v1` supports
  deterministic local HMAC-SHA256 (`hmac-sha256-local-v1`) detached signatures,
  pinned key verification, rollback sequence protection (`E0840`), freeze/expiry
  validation, and `min-publish-age` cooldown (`E0841`). Remote Sigstore OIDC
  identity verification (`sigstore_issuer`) is parsed in config schema but not
  executed against external Fulcio/Rekor services (`OQ-REG-01`/`OQ-REG-02` remain
  explicitly **OPEN**).
- **Plugin audit scope.** `nexa audit --plugins` inspects local plugin
  directories read-only and reports honest `unverified-local-dev` status; full
  plugin installation, signature enforcement, and runtime sandboxing belong to
  Phase 11G (`PLUGIN_SECURITY.md`).
- **Preserved OPEN questions:** `OQ-PKG-02`, `OQ-REG-01`, and `OQ-REG-02`
  remain explicitly **OPEN** (`OQ-PKG-01` license review gate is completed in
  `docs/release/PUBGRUB_LICENSE_REVIEW_OQ_PKG_01.md`).

## Phase 11E Compatibility & Migration (W8: `nexa-adapter/src/compat.rs`, `nexa-pkg/src/{compat,migrate}.rs`)

Phase 11E implements Workstream 8 (`COMPATIBILITY_STRATEGY.md §6`) without
modifying frozen `compiler/nexa-parser`, `compiler/nexa-sema`, or `compiler/nexa-hir`.
Honest documented boundaries:

- **Read-only `#[deprecated]` scanning outside frozen `nexa-sema` (`OQ-CMP-01` OPEN).**
  `nexa compat check` and `nexa migrate` parse `.nx` files read-only via frozen
  `nexa-parser` and inspect `#[deprecated(...)]` attributes in `nexa-pkg` rather
  than adding a new lint pass inside frozen `nexa-sema`. Normal `nexa build` /
  `nexa check` invocations outside `nexa compat` do not yet emit `W0801` unless
  a future freeze-lift ADR resolves `OQ-CMP-01`.
- **SemVer range grammar (`OQ-CMP-02` OPEN).** Both `nexa-adapter/src/compat.rs`
  and `nexa-pkg/src/compat.rs` currently implement a pure-Rust SemVer 2.0
  comparator parser (`>=`, `>`, `<=`, `<`, `=`, `^`, `~`, `*`), while formal
  cross-spec grammar unification across `nexa.toml` and `adapter.toml` remains
  explicitly tracked as `OQ-CMP-02` (alongside `OQ-PKG-02`).
- **Automated migration scope (`nexa migrate --apply`).** Disk-mutating `--apply`
  is strictly limited to deterministic, byte-reversible, comment-preserving `T1`
  migrations (unambiguous `#[deprecated(..., replacement = "...")]` symbol
  renames and `nexa.lock` v1→v2 upgrades) applied atomically via `nexa-edit` and
  `.nexa/agent-tx/` (`nexa.nacr.audit/v1`). Heuristic `T2` migrations without a
  unique replacement remain advisory (`W0801`) and are never auto-applied. `T3`
  edits (`unsafe`, `extern`, FFI/ABI, auth/crypto/payments/persistence/concurrency)
  and retained `ADR-0034` Core ownership fences (`State<...>`, UI `component`) are
  hard-blocked (`E0848`) even when `--approve` is passed. Whole-file Compact↔Pro
  reformatting over commented files remains excluded until `OQ-EDT-01` is resolved.
- **Adapter & target verification honesty.** Only `c-abi` and
  `x86_64-unknown-linux-gnu` carry `verified` tier in this repository.
  `python-embedded` (`experimental`), `android-jni`/`flutter`/`kotlin-jvm`/`react-native`/`wasm-plugin-host`
  (`designed`), and non-host target triples (`aarch64-unknown-linux-gnu` `experimental`;
  Windows/macOS/Android `planned`) are never reported as verified-compatible or
  listed in `targets_verified`.
- **Preserved OPEN questions:** `OQ-CMP-01`, `OQ-CMP-02`, `OQ-PKG-02`, `OQ-REG-01`,
  and `OQ-REG-02` remain explicitly **OPEN**.

## Phase 11G Plugin Security (W9) & Local Registry Conformance (W6)

Phase 11G implements the optional `compiler/nexa-plugin` crate, additive
`[[build_extensions]]` manifest parsing and fail-closed `E0846` build guard,
`nexa plugin list|info|verify|trust|revoke` (behind `--features plugins`,
failing closed with `E0846 PLG_PLUGIN_FEATURE_DISABLED` in default builds),
`nexa audit --plugins --json` (all builds), and the W6 local registry protocol
conformance harness (`compiler/nexa-pkg/src/conformance.rs`) without modifying
frozen `compiler/nexa-parser`, `compiler/nexa-sema`, or `compiler/nexa-hir` and
without touching `runtime/nexa-runtime-core/Cargo.toml`. Honest documented
limitations and residual risks (`ADR-0046`, `WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`):

- **Wasmtime / WASI 0.3 engine is not vendored offline (`E0846 PLG_ENGINE_UNAVAILABLE`).**
  Offline builds have zero external crates.io dependencies in `nexa-plugin` and
  zero Wasmtime dependency in `nxr-core`, `nexa-build`, or default `nexa`.
  `WasmtimeWasi03Engine` fails closed with `E0846` rather than fabricating WASI
  0.3 execution; real Core Wasm 1.0 execution in tests uses the pure-Rust
  `#![forbid(unsafe_code)]` `ReferenceCoreWasmSandbox` behind the exact same
  `CapabilityBroker` and 7-limit `InvocationBudget`. `adapters/wasm-plugin-host/adapter.toml`
  therefore stays `verification = "designed"`.
- **No OS-level secondary sandboxing (`OQ-PLG-02` remains OPEN).** Linux
  Landlock / `seccomp-bpf` / non-root container defense-in-depth around Wasmtime
  is not yet implemented; Wasm linear memory + capability broker remain the
  active boundary.
- **Residual security risks remain explicitly documented (`PLUGIN_SECURITY.md §3.2`).**
  Sandboxing alone does not eliminate: (1) logic/business-logic bugs inside
  granted inputs/outputs or diagnostic confusion, (2) host-side bugs in the
  capability broker or Wasm host itself, (3) wall-clock / fuel exhaustion
  denial-of-service within configured ceilings, (4) supply-chain compromise of
  a legitimately signed publisher key, (5) time-of-check-to-time-of-use (TOCTOU)
  or filesystem race windows outside canonical path checks, and (6) OS/CPU
  microarchitectural or kernel-level bugs below the user-space boundary.
- **No public registry service (`REGISTRY_SECURITY.md §13`).** W6 conformance
  exercises local `file://` fixtures and strictly loopback `127.0.0.1:0` HTTP
  mock harnesses inside tests; no public registry is deployed or contacted.
- **Preserved OPEN questions:** `OQ-PLG-02`, `OQ-REG-02`, and all prior Phase
  11B–11F OPEN questions (`OQ-UI-22..23`, `OQ-PRV-01..04`, `OQ-AGT-01..03`,
  `OQ-REC-01..02`, `OQ-EDT-01..02`, `OQ-PKG-02`, `OQ-REG-01`, `OQ-CMP-01..02`)
  remain explicitly **OPEN** (`OQ-PLG-01` offline feasibility/licensing review is
  completed in `docs/release/WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`).

## Phase 11H closure audit and re-audit (2026-12-24)

The initial 11H audit was audit-only. A subsequent, separately authorized
re-audit made only the narrow `needless_bool` fix in
`compiler/nexa-build/src/manifest.rs` and did not resolve an OQ or start Phase
12. The current primary status is
**`PASSED_WITH_DOCUMENTED_LIMITATIONS`** under Contract §15; plain `PASSED` is
not selected because the limitations below remain explicit, bounded, assigned,
and downstream release/dependency gates.

- Post-fix fresh Rust 1.97.0 `--lib --tests` verification passed **1,228 / 0
  across 123 suites**. Post-fix Rust 1.100.1 verification passed **1,232 / 0
  across 156 required `nexa*` suites including doctests**, and **1,298 / 0
  across 159 suites including vendored doctests**. These match the required
  baselines; there is no fresh count delta.
- **Former CI blocker resolved.** The original `cddf8dd` audit jobs `160080687858`
  and `160080676195`, and the initial `c3be097` report runs `51790232624` and
  `51790228651`, failed `Clippy -D warnings` at
  `compiler/nexa-build/src/manifest.rs:1565` with `clippy::needless_bool`; their
  later test, doctest, and CLI-smoke steps were skipped. Focused commit
  `c34305126c217156320b5514c991344d0867e8aa` replaced the boolean-literal guard
  with the equivalent boolean expression, with no semantic change. Post-fix push
  run `51791965508` and pull-request run `51791971199` both completed **SUCCESS**
  at `c343051`; OQ-1 jobs `160115167569` and `160115185379` passed Rust 1.100.1
  Clippy, tests, doctests, and CLI smoke. Android manual jobs remained skipped.
  Local Rust 1.100.1 Clippy was not provisioned; CI is the observed authority.
- The six residual risks in `docs/tooling/PLUGIN_SECURITY.md` §3.2 remain in
  force: (1) host capability-broker bugs, (2) compiler/build output poisoning,
  (3) supply-chain compromise of the plugin or its signing key, (4) side
  channels and resource amplification, (5) underlying Wasmtime/host-OS
  vulnerabilities, and (6) confused-deputy/privilege escalation through
  Agent/LSP. Sandboxing alone does not eliminate them.
- Wasmtime/WASI 0.3 execution is not vendored offline. `WasmtimeWasi03Engine`
  fails closed with `E0846 PLG_ENGINE_UNAVAILABLE`,
  `wasmtime_runtime_available: false`, and `wasi03_component_execution: false`;
  the pure-Rust Core Wasm reference sandbox is not a substitute for that engine.
  `adapters/wasm-plugin-host/adapter.toml` remains `verification = "designed"`.
- No public Nexa registry was created, deployed, contacted, or authorized.
  Conformance uses only `file://` mirrors and ephemeral `127.0.0.1:0` loopback
  mocks. Default `nexa build` remains `--repair=off`; partial builds never
  release or poison production CAS.
- Preserved OPEN items include `OQ-UI-16`, `OQ-UI-21`, `OQ-UI-22`, `OQ-UI-23`,
  `OQ-PRV-01..04`, the inherited LAY/RND/TXT/GFX/NAV/ANI families (including
  `OQ-NAV-01..06` and `OQ-ANI-01..04`), `OQ-PLG-02`, `OQ-REG-01/02`,
  `OQ-CMP-01/02`, `OQ-PKG-02`, `OQ-EDT-01/02`, `OQ-AGT-01..03`,
  `OQ-REC-01/02`, `OQ-LSP-01/02`, and `OQ-ALLOC-01`. `OQ-PKG-01` has a formal
  clean-room license review record, while older tables still label it OPEN;
  `OQ-PLG-01` has a feasibility/packaging review record, but engine execution
  remains unavailable. `OQ-UI-16` also has conflicting older documentation;
  `OQ-ALLOC-01` lacks an authoritative register entry. The re-audit did not
  adjudicate any of these conflicts or gaps. See
  `reports/PHASE_11_REPORT.md` §15 for the full preservation register.
- Retained Core-debt gates, the 10.5 limitations, deferred D2 DAP and P2
  heap/UI profilers (`E0847`), whole-file comment-preserving formatting, and
  the native-renderer/preview limitations remain unchanged. The 11E report's
  missing final full-workspace counts, 11F historical count discrepancy, stale
  implementation-status banners, and Cargo lockfile format churn are recorded
  as release-evidence/hygiene follow-up items, not silently repaired here.
  Frozen parser/sema/HIR paths, the runtime-core manifest, and the wasm-plugin-
  host adapter manifest remain unchanged by the focused fix.

The full seven-criteria evidence table, 11A–11H commit matrix, historical and
current CI ledgers, reproduction commands, and Phase 12 handoff gates are in
`reports/PHASE_11_REPORT.md`.
unsupported surfaces are enumerated in
  `docs/release/SUPPORTED_FEATURES.md` and
  `docs/release/COMPATIBILITY_MATRIX.md`. Out-of-scope items (native
  renderers beyond Android-emulator Canvas, public registry,
  Wasmtime/WASI execution, LLVM/Cranelift, physical-device claims) must
  never be described as supported.
- **Memory-safety claim scope (PD-2).** Only an ownership/borrowing
  checked safe-subset is claimed; fenced Core debts (P0.1 enum match,
  P0.2 owned events, P0.3 one-shot closures, P1.1 partial moves, retained
  `E0920` gates) are explicit non-claims. See
  `docs/specification/SECURITY_MODEL.md` §7.
- **Wasmtime / LLVM (PD-4/PD-5).** Wasmtime/WASI 0.3 execution remains
  unavailable (`E0846`); Backend-0 (C11) is the sole RC backend and the
  ROADMAP LLVM line is post-RC.
- **Whole-file `nexa fmt` (PD-10 / B-2).** CLI refuses commented input
  (see 11D addendum above); `OQ-EDT-01` remains OPEN.
- **`OQ-ALLOC-01` — authoritative register entry (created 12B).** Heap
  allocation profiling: `nexa profile heap` returns `E0847` (exit 1);
  no heap profiler is advertised as functional. Owner: runtime profiler.
  Next action: design an opt-in allocation hook with verification before
  any heap-profiling claim (Phase 12 feature gate remains). Status: OPEN
  (deferred); created here to satisfy the Phase 11 §15 register gap —
  no resolution is implied.
- **`OQ-UI-16` two-level note (reconciled wording, status OPEN).**
  ADR-0020 / `STATE_MODEL.md` §14 resolve the erased-closure
  representation at design level (Option C, generation-checked handles);
  the native Backend-0 closure ABI implementation remains open
  (`UI_LANGUAGE.md` §12). Citations must say which level they mean.
- **Historical evidence gaps (PD-8).** `reports/PHASE_10_5_REPORT.md` does
  not exist (closure evidence is the `PHASE_10_5{B..J}` reports +
  `CORE_DEBT_PLAN.md`); do not cite the missing file. The 11E exact final
  workspace test total is unrecoverable (no logs retained); the 11F
  1,178/112 → 1,205/117 delta stands as recorded. Two files share the
  number ADR-0035 — always cite full filenames.

## Phase 12D Addendum (2026-12-26): `OQ-PKG-02` resolved by PD-13

- **`OQ-PKG-02` is RESOLVED** (release owner, PD-13) —
  `docs/release/PHASE_12_DECISIONS.md` §PD-13. `nexa.lock` v2 locks **all**
  optional dependencies unconditionally (Cargo model), so the lockfile is
  invariant across feature selection; toggling `--features` must never change
  `nexa.lock` nor trip `--locked` drift (`E0816`). Target-specific `cfg(...)`
  gating is unchanged. This supersedes the "`OQ-PKG-02` … remains explicitly
  **OPEN**" wording in the Phase 11D/11E sections above, which stay as
  written because they record the Phase 11 state at the time.
  Implementation evidence (pre/post-fix tests) is in
  `reports/PHASE_12_12D_REPORT.md`.
- **Preserved boundaries (unchanged):** no public registry service
  (`OQ-REG-01`/`OQ-REG-02` stay OPEN), local `file://`/loopback fixtures
  only, no remote publishing. Resolving `OQ-PKG-02` does **not** widen the
  package-manager support claim.
- **`OQ-PKG-01`, `OQ-PLG-01`** status is unaffected by this addendum.

## Phase 12D Addendum (2026-12-26): parser recursion depth (F-12D-04)

- **Unbounded nesting depth in the frozen front end.** `compiler/nexa-parser`
  has no nesting-depth limit, so a crafted or machine-generated expression with
  a few hundred nested parentheses overflows the stack and **aborts** the
  process (`fatal runtime error: stack overflow`) instead of reporting a
  diagnostic. Measured on a debug build: aborts above ~128 levels of `(` on a
  2 MiB stack and above ~512 levels on an 8 MiB stack (≈1 KB of source). The
  JSON parser in the same tree bounds nesting at `MAX_DEPTH = 64`; the Nexa
  front end does not.
  Severity **Medium** (availability only: abort, no memory unsafety, no data
  corruption, and no Nexa service compiles untrusted source — PD-1 source-only).
  Fix requires a depth counter + diagnostic inside the **frozen** parser, i.e. a
  freeze-lift ADR under `PD-11`. Owner: **12E**. Evidence and the exact
  reproducer: `reports/PHASE_12_12D_REPORT.md` §7.4.
- **Not a supported attack surface, not a mitigation.** This entry records a
  known robustness gap; it is not a licence to feed `nexa` hostile input, and
  no claim that the front end is fuzz-hardened is made anywhere.
- **Owner decision (PD-14, 2026-12-26): severity stays Medium.** The release
  owner reviewed F-12D-04 in 12E and retained Medium: no memory unsafety, no
  data corruption, no soundness impact, and the front end stays frozen under
  PD-11. 12D keeps `PASSED_WITH_DOCUMENTED_LIMITATIONS`; 12E-2 remains
  BLOCKED.
  **The failure is an abort, not a diagnostic.** Re-measured in 12E on the
  1.97.0 debug build, `nexa check` on a 600-deep, 2,000-deep or 5,000-deep
  nested expression exits **134** (SIGABRT) with `fatal runtime error: stack
  overflow, aborting` and **no** diagnostic. Any statement that the front end
  "rejects deep nesting gracefully" is wrong for this build and has been
  withdrawn (`PHASE_12_DECISIONS.md` PD-14).
  **Escalation trigger:** reclassify to **High** and re-status 12D as
  `BLOCKED-PD-3` if an abort becomes reachable from non-crafted input (a
  formatter/build/LSP path re-parsing accepted source), if the failure turns
  into silent acceptance or a wrong result, if any soundness impact appears,
  or if it becomes a denial of service on a supported long-running surface.
  **Revisit when:** PD-11 is revisited, or any trigger above is observed.

## Phase 12H Addendum (2026-12-26): release-readiness limitations

- **Android emulator gate flakiness (`A-12G-07`).** The `android-9g.yml`
  API 35 `Canvas pixels + 9D input` job failed once in six 12G observations
  (`dcb8123`, run `51967486188`) on an injected-`Enter` focus race while the
  app's own layout/semantics/pixel assertions passed in the same job. The
  exact required change is recorded in `reports/PHASE_12_12G_REPORT.md`
  §7.4 (wait for `NEXA_UI_OK` + `dumpsys window` focus check before
  injecting `keyevent 66`, bounded retry; **never relax the
  `outcome=dispatched` assertion**). Not fixed; the job is **not** to be
  treated as device evidence regardless (PD-9). Input dispatch on real
  devices remains unverified everywhere.
- **`unsafe` inventory is enforced, but 16 crates are not lint-gated
  (`F-12D-03`).** (Updated in-place 2026-12-28, 13B-impl-1:) 37 crates
  scanned (79 `unsafe {` blocks, 1 `unsafe fn`, 4 `unsafe impl`,
  12 `extern "C"` items; 97 sites). 16 crates have no crate-level
  `forbid`/`deny(unsafe_code)`. All 16 currently contain **zero** `unsafe`
  sites, and CI's inventory gate fails on any unbaselined `unsafe`, so this
  is prospective risk only — recorded for the next cycle, not a current
  defect. `runtime/nexa-reactor` (Phase 13B) is the fourth audited carve-out
  and is explicitly lint-tracked as `allow` with its sites dispositioned
  (`UNSAFE_INVENTORY.md`), so it does not join the unlint-gated 16.
- **`unsafe`-heavy FFI crates are not fuzzed (`F-12D-06`).**
  `runtime/nexa-tls` and `runtime/nexa-db` are reviewed but not fuzzed;
  cargo-fuzz/nightly is unavailable in this environment. Evidence against
  memory errors today is review + ASan/UBSan-generated-C harnesses only.
- **`deny.toml` carries two bounded `unmaintained` ignores** (rustybuzz
  `RUSTSEC-2026-0206`, ttf-parser `RUSTSEC-2026-0192`), expiry **2027-12-25**,
  reviewed 2026-12-26 — no vulnerability attached, per-advisory-id scoping,
  vendored pins, upgrade path recorded (`harfrust`/`skrifa`). `cargo deny`
  itself fails after the expiry date; the re-review is forced, not optional.
- **Performance targets marked `not declarable`/`UNMEASURED` stay that way.**
  The Phase 12F measurements were taken on the labelled substitute profile
  `SB-2C4G` (PD-12); no `HW-DEV-LOW`, `HW-DEV-STD`, `HW-SRV-SMALL` or
  `HW-MOB-LOW` target is declared met. Row 6's 10k-LOC workload does not
  exist (in-tree total 1,416 lines); incremental `nexa build` shows no
  measurable speed-up (§5.3 row 7 of the 12F report); the repository has no
  `wrk`-style external HTTP load generator (12F §5.2, handoff H-5). See
  `docs/release/PERFORMANCE_REPORT.md` §3–§4.
- **Hardware-label correction (H-2, 12H).**
  `docs/specification/PERFORMANCE_TARGETS.md` §2 previously marked
  `HW-DEV-LOW` as "matches current sandbox … Yes"; corrected 2026-12-26 —
  the sandbox is `SB-2C4G`, never `HW-DEV-LOW`.
- **No standing CI secret-scan job (W11-G2); no benchmark trend gate
  (W11-G1); no dedicated named conformance job (W11-G3).** Recorded with
  dispositions in `reports/PHASE_12_12H_REPORT.md` §5.3; none of the three
  blocks a source-only RC verdict; all three are post-RC owner actions.
- **Independent (second-host) reproducible rebuild (R3) is not met** and is
  unverifiable in this environment; same-host two-build equality is the
  evidence that exists (see `docs/release/REPRODUCIBLE_BUILDS.md` §10).
- **Branch protection on `main` is unverifiable from this token (403/[])** —
  recorded, owner action required (`reports/PHASE_12_12H_REPORT.md` §5.2/§5.3
  W11-G4). No claim that required checks protect `main` is made.
- **A source-only RC is not a signed, published, or binary release (PD-1,
  PD-6).** No release artifact, checksum manifest of a *published* release,
  provenance attestation, or public registry entry exists or is claimed.
  The decision itself is recorded in `reports/PHASE_12_REPORT.md`.

## Phase 13A Closure Addendum (2026-12-26): `E0910` on user `impl Drop` in UI source files

- **New open finding (owner-recorded; do NOT fix in 13A closure).** A user
  `impl Drop for <Type>` declared inside a UI source file (one that contains
  a `pub component`) fails MIR verification with **`E0910` ("MIR function
  `drop` has no basic blocks")** — the generated `drop` shim reaches the MIR
  verifier without a body. The identical `impl Drop` in a plain (component-free)
  module compiles and is exercised by the Phase 10.5c ownership fixtures.
  No `.nx` file in-tree combines `pub component` with a user `impl Drop`
  (grep-verified 2026-12-26), so the combination was unexercised until the
  13A-impl-4 matrix work ran into it as a fixture-design blocker
  (`reports/PHASE_13_13A_IMPL_4_REPORT.md` §3.2). This is not an
  ownership-semantics defect of any 13A change; the 13A mechanism changes
  (registry, matrix) are orthogonal.
- **Severity / impact.** Robustness/ergonomics gap with no known soundness
  impact: valid programs that declare `impl Drop` in UI source files are
  rejected outright with an internal-flavored `E0910` instead of compiling or
  receiving a proper diagnostic. No memory-safety claim is affected; nothing
  ships in 13A relying on this combination.
- **Owner action (future fix session).** A future session must determine the
  correct behavior (most plausible: a proper sema/HIR diagnostic rejecting or
  supporting user `impl Drop` in UI source files, or a fix in HIR lowering of
  the drop shim for UI modules), verify with a fixture that combines
  `pub component` + `impl Drop` (the 13A-impl-4 fixture is a ready-made
  reproducer), and land it behind its own commission. Until then:
  **do not declare a user `impl Drop` in a UI source file**; the mixed
  Copy/non-Copy dispatch-site matrix in `native_tests.rs` uses a
  String-payload event instead.
- **Recorded per owner decision at the 13A closure (2026-12-26). Out of 13A
  scope; not fixed here; not claimed fixed.**

## Phase 13D impl-1 addendum (2026-12-30): unsafe inventory bookkeeping (PD-40/PD-41/PD-42)

- **Unsafe cap is 104/38 (PD-40, owner-ratified).** `runtime/nxr-web` exports 7 ABI symbols (`#[unsafe(no_mangle)] pub extern "C" fn nxr_web_*`) for the wasm pull boundary; the repository scanner counts FFI export definitions as `extern_c` sites, exactly as it counts the 5 JNI export symbols in `runtime/nexa-ui-android`. The 7 sites are baselined as FFI exports (`bounded`, `accepted`, PD-41). **Zero new unsafe operations** — no `unsafe` blocks/fns/impls in `nxr-web`, which keeps the PD-43 scoped exception (`#![deny(unsafe_code)]` + per-site `#[allow(unsafe_code)]` on the 7 FFI export sites — not `#![forbid(unsafe_code)]`); the workspace `unsafe_code = "forbid"` lint is unchanged.
- **OQ-INV-01 (DEFERRED, unresolved, non-blocking).** The scanner cannot distinguish FFI export definitions from `extern "C" {}` import declarations; both count as `extern_c` sites. Separating them (a distinct `ffi_export` kind) would reclassify existing baselined JNI records and move the cap below 97/37 — recorded as a potential future audit-tool improvement with its own ADR and commission; not done in 13D-impl-1 or impl-2; no gate is weakened meanwhile (`unsafe_inventory.py --check` enforces the baseline).
- **97/37 references in earlier Phase-13 documents are historical** (PD-36 wording, design §2.5/§6/§9, ADR-0058 clause 5, ADR-0059 clause 9) and are superseded by PD-40; see the dated errata in ADR-0058/ADR-0059 and the design doc. This addendum is additive; nothing was removed.


## Phase 13D impl-2 addendum (2026-12-30): web text subset (Latin/Greek/Cyrillic, LTR) — complex scripts are placeholders by contract

- **Web text is limited to the v0.1 supported subset** (ADR-0060 amendment): scripts Latin/Greek/Cyrillic, `ltr`, bidi level 0, and the closed codepoint list pinned in the painter tests (printable ASCII, Latin-1/Ext-A/Ext-B letters, Greek, Cyrillic, and U+2013/2014/2018/2019/201C/201D/2026). **Combining marks are not admitted in v0.1** (decomposed sequences render as placeholders; precomposed forms render). Arabic, Hebrew, Devanagari, Thai, BiDi/RTL paragraphs, emoji and CJK **render as a visible labelled placeholder** (reason `web-unsupported-script`) plus a counted diagnostic — never a substitute glyph, never tofu (RND-INV-11); OQ-TXT-03 unchanged.
- **Glyph positions are engine-computed; the painter never measures** (`measureText` is never called; any measurement fed to layout is a defect). Ligature clusters draw the full cluster string; face loading is per-artifact from the embedded faces with Web Crypto `SHA-256` verification; absent/unknown faces refuse the frame (10.5i posture).
- **No cross-engine drift guarantee is made** beyond "positions/advances are engine-computed": fonts rasterize with platform AA and may differ visually across browsers/OS; no pixel-parity claim exists (PD-38; pixel smoke asserts only deterministic placeholder/UA-token pixels, never glyph shapes).
- **Compact/Pro twin equivalence for the web fixtures is deferred to 13D-impl-3** (ADR-0058 clause 9, accepted): the wasm fixture path has no source-surface dimension; nothing is claimed for impl-2.

## Phase 13D impl-3 addendum (2026-12-30): web input path — DOM native leaves are overlays; four event kinds; no IME

- **Cap is 106/38 (PD-44, owner-ratified 2026-12-30).** `runtime/nxr-web` exports 9 ABI symbols (`#[unsafe(no_mangle)] pub extern "C" fn nxr_web_*`) for the wasm pull boundary — the 7 from PD-40/PD-41 plus `nxr_web_event_reserve` and `nxr_web_dispatch_event` (13D-impl-3 `dispatch_event` boundary). Both new sites are baselined as FFI exports (`bounded`, `accepted`, PD-44). **Zero new unsafe operations** — both sites are ABI export symbols with safe bodies; the workspace `unsafe_code = "forbid"` lint is unchanged; `runtime/nxr-web` keeps the PD-43 scoped exception; the scanner is unchanged.
- **The web input set is still the four UI-2027 kinds** (`Click`, `TextEdit`, `Submit`, `Focus`). Keyboard is limited to `Tab`/`Shift-Tab` (focus preorder from the derived focusable order), `Enter`/`Space` (dispatches `Click` at the engine rect centre of the focused node iff it has `on_click`), and that is all — **`Escape` is deliberately unmapped** (no back semantics on web). Viewport scrolling/gestures/hover/pointer-move remain unmodelled (OQ-RND-07); there is **no IME policy and no raw keydown text assembly** — `TextEdit` flows only from the native-leaf proxy.
- **DOM native leaves are host-owned overlays, not engine-painted pixels** (`native_slots: false` preserved in the capability table, by design). v0.1 supports exactly the `text_input` kind: an uncontrolled `<input>` absolutely positioned at the engine rect in integer px, never content-resized (the engine owns geometry; RND-R-11). Proxy establishment failure aborts the frame with a hard diagnostic (fail-closed); any other `slot_kind` renders a labelled placeholder plus a counted `native_slot_unsupported` diagnostic — never silently dropped.
- **The artifact carries no secrecy signal in v0.1.** The verify host hint `secret` (default false) renders `<input type="password">`; there is no engine/artifact change. Secret inputs are otherwise fully in scope for the proxy.
- **`now_ms` (rAF-floored) never feeds geometry.** The route-transition `AnimationClock` wiring is not part of impl-3; the committed v2 route-transition fixture pins `now_ms = 100` at build time. Scripted-clock determinism is asserted by replay goldens; no wall clock exists in the pipeline.
- **Event staging is bounded** (64 KiB thread-local buffer); oversize or empty events are refused with outcome code 6 — never a trap, never a partial read.
- **Compact/Pro twin equivalence for the web fixture set is discharged at the codegen layer** (committed v11 `Counter` pair, 13C practice; the wasm fixture path has no source-surface dimension). Nothing beyond STATE_MODEL §12 trace equality is claimed for the web fixtures.

## Phase 13D impl-4 addendum (2026-12-30): web renderer a11y projection — additive ARIA shadow layer; no SR verification; no parity

- **No screen-reader verification was performed** (no NVDA/VoiceOver/TalkBack session on any host); the web a11y projection is asserted **structurally only** — Leg A recording-DOM assertions and CI pixel-smoke structural markers; aural output is never observed, asserted, or claimed (PD-38 posture unchanged). OQ-A11Y-05 unchanged.
- **No accessibility parity** with Android/TalkBack or any platform a11y behaviour (design §5/§17); the projection is a host-side shadow of the engine Semantics IR (`docs/ui/WEB_RENDERER.md`, impl-4), additive and owned by the web track; NFR-A11Y-01 wording unchanged; `OQ-A11Y-*` untouched.
- **Live regions are not in v0.1** — `checked`/`expanded`/`busy` are always `null` in the artifact and no announce vocabulary exists or is invented (`aria-live`/`role="status"`/`role="alert"` are never emitted).
- **Headings always project `aria-level="1"`** (the v1 role vocabulary has no level concept; A11Y §3.2/§3.5).
- **The ARIA shadow layer is host-owned, not engine-painted** (`native_slots: false` preserved in the capability table); the canvas carries `aria-hidden="true"`; the hidden layer carries one element per semantic node (except `text_input`, see below) with `aria-hidden="false"` and visually-hidden styles — a parallel semantics surface, not a second UI.
- **`text_input` nodes are embodied by the DOM `<input>` proxy**, not by a layer element (the proxy is the host's textbox: implicit `role="textbox"`, synced `aria-label`/`aria-disabled`/`tabindex`); a visually-hidden duplicate textbox would be an unusable duplicate focus stop. The hidden layer omits `text_input` nodes; every other semantic node gets exactly one layer element.
- **Focus sync is round-trip, never a steal**: the artifact's `focused` node drives DOM `focus()` (on the proxy for `text_input`, else on the layer element); a DOM `blur` mirrors back as `Focus{focused:false}` only when the latest artifact still marks that node focused — synthetic blurs caused by the sync itself are ignored (the host updates its held artifact before applying DOM focus); focus restoration on unmount remains unimplemented (engine clears focus to none). Tab order equals the engine `focus_order` preorder via `tabindex = focus_order + 1` in the verify host (positive tabindex inside a closed widget; not a general-web pattern).

## Phase 13F impl-1 addendum (2026-12-31): desktop renderer first slice — Linux/X11 only; software framebuffer; a11y non-claim

- **Linux/X11 only (v0.1).** The desktop renderer targets Linux with X11 (MIT-SHM deferred; `XPutImage` present path). Wayland is a documented, gated follow-up and is **never** claimed; macOS and Windows are explicitly `planned`-only; nothing about them is implemented or verified. Window decorations are WM-owned (non-claim; the app draws no chrome). 24/32-bit TrueColor required (else startup error naming the depth; fail-closed).
- **Software rendering only; no GPU claim.** The framebuffer is a CPU `Vec<u8>`; there is no EGL/OpenGL/Vulkan/WebGL path in 13F and none is planned in v0.1. No performance, latency, or comparative figure exists (13H deferred).
- **Text is NOT implemented at 13F-impl-1.** (Resolved at 13F-impl-2 — see the impl-2 addendum below; this line records the impl-1 state.)
- **No AT-SPI/ATK projection (documented non-claim, owner-ratified F6).** Linux screen readers cannot see the window in v0.1; the CI smoke verifies only keyboard-operability *structural* paths (focus order/activation) via scripted input when impl-3 lands; no SR behavior, no announcement, no Orca/at-spi2 participation is claimed, tested, or implied. Restoration requires a separate commission + ADR.
- **The headless CI leg is Xvfb (display-less), Nexa CI only** (PD-47). The Xvfb leg is **never** allowed to run with `continue-on-error`; if it cannot provision, the 13F display gate is recorded UNMET (PASSED_WITH_DOCUMENTED_LIMITATIONS), not green.
- **The committed golden pins this build on this runner only** (FNV-1a of the RGBA dump); it is not evidence of pixel parity, cross-distro rendering, or text correctness of any kind.
- **Input path, resize handling beyond relayout, and pointer dispatch are impl-3** — nothing about keyboard/mouse/resize is claimed at impl-1.
- **Unsafe cap: 106 sites / 39 scanned crates** (PD-44 site cap unchanged, Δ0; `runtime/nexa-desktop` added to the scan with **0** sites — `UNSAFE_INVENTORY.md` regenerated; the "38" in PD-44 refers to the ratification-time crate set, which grew by one zero-site crate).
- **Native leaves:** v0.1 desktop paints labelled placeholders for `PresentNativeLeaf` (engine-owned fallback posture); no OS-native widget embedding exists in 13F v0.1.

## Phase 13F impl-2 addendum (2026-12-31): text slice — swash coverage for the closed subset; placeholder otherwise; still no parity claim

- **Text rasterization exists, bounded.** `DrawText` rasterizes engine-shaped runs via vendored swash 0.2.11 (outline coverage, `.hint(false)`, integer pen positions; no re-shaping, no substitution — TXT-R-03) for the **closed Latin/Greek/Cyrillic LTR subset only** (`Latn`/`Grek`/`Cyrl`, bidi level 0, base_dir Ltr, closed codepoint set). Everything else — Arabic, Hebrew, Devanagari, Thai, CJK, emoji, RTL/BiDi mixes — paints the visible labelled placeholder + `desktop-unsupported-script` diagnostic and the frame proceeds (RND-INV-11). No complex-script, BiDi, shaping-feature, or substitution claim of any kind.
- **No pixel or text-rasterization parity** vs Android/web/any host is claimed (ADR-0063): anti-aliasing coverage differs by rasterizer; only pen positions agree by construction.
- **Face identity is sha256-gated at startup** (ADR-0063 §5): drift in any of the ten bundled faces vs the committed `vendor/fonts/noto` record refuses the start. The gate is build-time-constant bytes (`include_bytes!`), so drift means the committed faces changed without updating the record.
- **Hinting posture:** `.hint(false)` (no grid fit, no hinting-program execution). No hinting/autohinting quality bar is claimed; `metrics_id` is unchanged (shaping is unchanged).
- **Golden regenerated** at impl-2 (FNV-1a64 `c23f0e9c79cdf1ee`); it pins this build on this runner only — not parity evidence of any kind.
- **Marker changed** (`placeholders=5 → 2`; text ink now present): `NEXA_DESKTOP_OK nodes=6 dl_cmds=7 text_cmds=4 placeholders=2 focus_cmds=1 sema_diags=0`.

## Phase 13F impl-4 addendum (2026-12-31): desktop renderer closure — normative doc, parity claims split (construction vs measurement), a11y non-claim restated

- **No AT-SPI/ATK projection (documented non-claim, owner-ratified F6).** Linux screen readers cannot see the window in v0.1; keyboard operability is **smoke-observed only** (headless dispatch tests + the scripted CI scenario); no SR behavior, no announcement, no Orca/at-spi2 participation is claimed, tested, or implied. Restoration requires a separate commission + ADR.
- **No accessibility parity** with Android/TalkBack or the web/ARIA projection (design §9/§14); the desktop host owns no a11y surface at all in v0.1; NFR-A11Y-01 wording unchanged; `OQ-A11Y-*` untouched.
- **No pixel or text-rasterization parity** vs Android/web/any host (ADR-0063 §8; design §14): anti-aliasing coverage differs by rasterizer; only pen positions agree by construction.
- **Layout-geometry identity vs other hosts is a construction claim, not a measurement** — no shared Android↔desktop artifact corpus was commissioned (design F14 deferred; identical to the 13D/D5/D6 handling). The committed golden (`c23f0e9c79cdf1ee`) pins this build's bytes on the CI runner only; cross-distro/cross-WM rendering is not claimed.
- **MIT-SHM remains deferred** (core `XPutImage` only; PD-45 item 3); Wayland is a documented, gated follow-up and is **never** claimed; macOS and Windows are `planned`-only; window decorations are WM-owned (the app draws no chrome).
- **Input v0.1 is core-protocol only** — no XInput2 raw events, no XIM/IME/compose, no clipboard (`PRIMARY`/`CLIPBOARD`), no wheel/scroll dispatch (OQ-RND-07), no hover dispatch; `Escape` unmapped; TextField editing is engine-owned, LTR only, with no selection/clipboard/IME.
- **Native leaves**: v0.1 paints labelled placeholders for `PresentNativeLeaf`; **no OS-native widget embedding exists** (the engine-owned `TextField` is the only native-leaf posture; three mechanisms across hosts, one semantic contract, zero pixel equality). No performance or frame-time figure exists (13H deferred).
- **The 13F sub-phase is closed at impl-4; Phase 13 is not closed.** `docs/ui/DESKTOP_RENDERER.md` (impl-4) is normative for the crate; the closure audit is `reports/PHASE_13_13F_REPORT.md`. 13G/13H/13I/13J remain uncommissioned; 13E remains BLOCKED-resource (PD-9) and 13C impl-3/impl-4 remain deferred (PD-31); PR #49 is owner-only; `v0.1.0-rc.1` unmoved.
