# Nexa UI Reactive State Model (9B.0)

**Status:** design specification, written for Phase 09 9B.0 (2026-12-18). **Specified, not implemented.** This document does not imply that reactive scheduling, dependency tracking, async state, event dispatch, `ui::run`, or the inspector exists in the runtime. It is subordinate to Core-2027 and accepted ADRs; `UI_LANGUAGE.md` defines syntax and the existing observable UI rules. Where this specification cannot be reconciled with those authorities or available Core contracts, it records an OPEN question rather than inventing behavior.

Normative **MUST / MUST NOT / SHOULD / MAY** are requirements for future implementations. Runtime references below describe current implementation evidence only. Current runtime is construction/inspection-only: C stores raw state bytes, and registers handler/hook thunks without dispatch/invocation; see Part 6 report §§5–7, 11–14.

## 1. Scope and non-goals

This specifies the semantic contract for state slots declared by `state`, state operations, render dependencies, invalidation and scheduling, existing event/hook semantics, async work and value-level errors, plus the future runner/inspection/preview contracts needed to prevent 9B from conflicting with later work. It extends `UI_LANGUAGE.md` §6–§9; its syntax remains in that language document.

In scope: ownership, state consistency, render-time dependency collection, frame batching and deterministic test-driving contracts. Deferred: concrete data structures/algorithms, widget layout, renderers, platform event-source details, the exact host frame clock, backend closure ABI, and any runtime/codegen/parser/sema/test implementation. Layout and rendering remain 9C/9D; host integration remains 9G; preview products remain Phase 10.

**Non-goals:** no parallel UI IR or ownership model; no implicit cloning; no automatic equality requirement on all `T`; no implicit state serialization or arbitrary agent writes; no error-boundary/catchable-panic semantics; no new syntax unless justified by existing grammar. Compact and Pro continue to lower to the same Core/HIR model (ADR-0002).

**Authority note.** `UI_LANGUAGE.md` §6 already fixes: per-instance slots, one-time initialization, handles `Copy`, `get` requiring `Copy`, `get_clone` requiring `Clone`, `set`/`update`/`replace`, immediate state visibility, next-frame render coalescing, unconditional dirty marking, and render purity. These are retained. If this document cannot resolve a stated gap without changing that contract, the gap is explicitly OPEN.

## 2. State ownership

### 2.1 Identity, owner, and lifetime

A declaration `state name: T = init` reserves one statically known slot in each component instance. The canonical slot identity is `(runtime arena, component instance identity, slot ordinal)`; instance identity is the full context path of `(slot,key)` frames from `UI_LANGUAGE.md` §4.6 / §9.3. The source name is diagnostic/inspector metadata, not identity. The `σ_root` convention is the one fixed in `UI_LANGUAGE.md` §9.3.4 and `PHASE_09_PART5_CLEANUP_REPORT.md` §4.

The component instance owns the slot and its current `T`; a `State<T>` is a copyable, non-owning capability to address that slot. Copying/passing a handle does **not** copy or transfer the value or change its owner. Passing it to a child creates shared access to the same slot; it does not make the child the owner. The owner slot is initialized once on instance creation, preserved for a stable identity, and destroyed on instance teardown according to Core reverse-drop order. A keyed identity change creates a new owner; a disappeared identity is unmounted. No implicit state transfer occurs between identities. Explicitly moving `T` out through an operation is not currently specified (see §3); operations never silently transfer the slot itself.

Handles are `Copy` because they represent a small identity/capability rather than the owned payload; the existing HIR/MIR lowering and §9.3.6 require repeated handle use and closure capture without consuming the binding. A handle remains `!Send` and `!Sync` and is valid only while its instance storage remains live. Existing UI_LANGUAGE §6.2 specifies use-after-destroy as a runtime panic; the detached-task drain window in §7.4.2 permits accepted writes with no visible effect until storage is finally dropped.

### 2.2 Permitted state payloads

`T` MUST be an owned, storable, sized, `'static` Core type; references/views are rejected with existing E1018 (examples X-22 and §11.1). A state declaration has no implicit `Clone`, `Copy`, `Eq`, `Send`, or `Sync` bound. Each operation imposes only its stated bound. In particular, `State<T>` being `Copy` says nothing about `T` being `Copy`.

**[RESOLVED OQ-UI-18] Interior mutability:** Interior-mutable types are not state-sound and MUST NOT be `State<T>` payloads, including when structurally contained in another payload. `Mutex`, `RefCell`, `LocalCell` and future cells, locks, unsafe cells and atomics fall under this rule. As a conservative additional restriction, `Shared`, `LocalShared`, and `Weak` handles are also rejected, even for a non-interior-mutable element. The generated-C backend rejects identified forbidden payloads with E0920 at the slot or State operation. This is a known-builtin and structural check, not a proof of arbitrary opaque/foreign mutation behavior; future interior-mutable primitives must be classified when introduced. See §19.

### 2.3 Read ownership and costs

`get()` returns a value copy and is available only for `T: Copy`; it does not return an alias to slot memory. `get_clone()` returns an owned deep value by calling Core `Clone` and requires `T: Clone`; it MUST NOT be implemented as a bytewise alias/copy for non-`Copy` values. `with()` lends a synchronous shared borrow and returns only an `R` that does not borrow from `T` (Core escape rule E0411). The value remains owned by the slot in every case. Cost: `get` is a `Copy` cost; `get_clone` has the type's `Clone` cost and may allocate; `with` avoids cloning but the closure is synchronous and non-escaping. No operation returns a raw reference that outlives its call.

Valid:
```nx
state n: I32 = 0
let snapshot: I32 = n.get()              // Copy
state title: String = String::from("Nexa")
let owned: String = title.get_clone()    // String: Clone; owns its copy
let bytes = title.with(|s| s.len_bytes())
```
Invalid:
```nx
state title: String = String::from("Nexa")
let bad: String = title.get()            // invalid: String is not Copy; use get_clone/with
state view: borrow str = "borrowed"     // E1018: view/reference payload cannot be stored
```

## 3. State operations

### 3.1 Contract signatures

The following are the abstract Nexa signatures; exact builtin registration / ABI is implementation detail and must preserve them:

```text
State<T>::get(borrow self) -> T                 where T: Copy
State<T>::get_clone(borrow self) -> T           where T: Clone
State<T>::with<R>(borrow self, f: |borrow T| -> R) -> R
                                                   where R does not borrow from T
State<T>::set(borrow self, take value: T) -> ()
State<T>::replace(borrow self, take value: T) -> T
State<T>::update(borrow self, f: |mut T| -> ()) -> ()
```

These match `UI_LANGUAGE.md` §6.2. `with` and `update` take compiler-known synchronous, non-escaping callables as described in §9.5; they do not establish general user-function `Fn` parameters. No `set_if_changed`, `take`, `modify_async`, or fallible variant is specified. Such additions require a future additive language/library decision.

While a `with` closure is active, nested `get` and `with` on the same slot are permitted; `set`, `replace`, and `update` on that slot MUST panic at runtime.

### 3.2 Effects, result and invalidation

- `get`/`get_clone` read the current value and add the slot to the active render's read set when called during render. Reads do not dirty anything.
- `with` runs its closure synchronously against a shared borrow. It does not mutate or schedule the receiver. The closure may capture other bindings; it MUST NOT escape or return a borrow into `T`.
- `set(v)` moves the owned `v` into the slot, drops the previous value, returns `()`, and marks the slot's owning instance dirty even if the values compare equal. It requires neither `Clone` nor `Copy` nor `Eq`.
- `replace(v)` swaps in `v`, returns the old owned `T`, and marks the owner dirty, even if equal. It requires neither `Clone` nor `Copy` nor `Eq`.
- `update(f)` gives `f` exclusive mutable access to the current value synchronously, returns `()`, and marks the owner dirty once after normal completion. `f` may mutate in place; there is no implicit clone/copy of `T`. A panic follows ADR-0005 (abort); no rollback guarantee is made. It MUST NOT reenter `set`/`update`/`replace` for that same slot while its mutable access is active; current §6.2 specifies a runtime panic for such reentrancy. Updates to other slots are allowed.
  While an `update` closure holds exclusive mutable access, any `get`, `get_clone`, `with`, `set`, `replace`, or `update` operation targeting the same slot MUST panic at runtime. Operations targeting other slots remain permitted.
- A write becomes visible to a subsequent `get`/`with` immediately, before the next render; only tree work is deferred. Several writes do not create several renders in one frame.

There is no ordinary recoverable error return from these methods. Invalid/stale handles, type/size mismatches, forbidden reentrancy, or write-during-render are programmer/runtime contract violations and panic/abort under ADR-0005 unless a later diagnostic contract narrows the case. Allocation failure follows Core/runtime policy; no UI-specific recovery is promised.

**Valid:**
```nx
state n: I32 = 1
n.set(2)
let after: I32 = n.get()                 // 2 immediately
n.update(|v| *v += 3)
let old: I32 = n.replace(9)              // old = 5; current = 9
```
**Invalid:**
```nx
state text: String = String::from("a")
let x: String = text.get()                // type error: T: Copy required
text.with(|v| text.set(v.clone()))         // invalid reentrant same-slot access
```

### 3.3 Same-value writes and payload soundness

There is deliberately **no equality short-cut**: no `T: Eq`/`PartialEq` requirement exists, equality may be expensive or semantically surprising, and `UI_LANGUAGE.md` §6.2 explicitly says every write marks dirty. `set(old.clone())` therefore marks dirty. A future explicit `set_if_changed` may use a declared equality bound but is not implicit semantics.

The C implementation's `nx_ui_state_read/write` are size-checked `memcpy` calls (`runtime/nexa-ui/nxr_ui.c` ~193–250). Before 9B.1d, that representation could not implement non-`Copy` ownership, deep cloning, drops, or mutation closures soundly. 9B.1d constrains `replace` to an old-ownership transfer and `with` to a synchronous borrow for supported non-enum shapes, with a structural non-Copy enum rejection gate. At that historical stage it did not implement deep cloning, displaced-value drops, non-`Copy` set/update, or get_clone; later implementation updates below record the narrower capabilities subsequently added.

**Implementation status (through 9B.1c, historical).** `update` uses an inline mutable adapter and per-slot exclusive guard for `Copy` payloads. At that stage `State::replace` and `State::with` were implemented for `Copy` payloads only. Nested `get`/`with` reads were allowed; `set`/`replace`/`update` on the same slot while the adapter was active panicked, while other slots remained writable. The result could not contain a view/borrow.

**Implementation update (9B.1d).** Generated C now supports `replace`/`with` for Copy payloads and the tested non-Copy non-enum shapes `String`, `Vec<I32>`, and owned structs containing owned fields. `replace` reads the old value into a distinct temporary before writing the new value, transferring the old ownership to the result rather than cloning it. `with` retains its typed synchronous `const T *` adapter and result-view rejection. A recursive State-operation gate rejects every structurally contained nominally non-Copy enum, including Option/Result and nested Vec/struct cases, with E0920. **Implementation update (9B.1e-impl-b).** Generated C now also supports non-Copy `set` for the tested non-enum shapes `String`, `Vec<I32>`, and owned structs containing owned fields. Drop-bearing slots register a per-MIR-type erased drop callback; a drop-aware write destroys the previous initialized value before storing the moved incoming value. Copy `set` remains on the legacy raw write path. Non-Copy Option/Result/user-enum payloads remain rejected by the existing recursive E0920 gate. At that historical stage, Mutex payloads were separately rejected by a recursive State-payload E0920 check while OQ-UI-18 remained open; 9B.1h-fix extends that check and resolves the question (see §19). Codegen rejects projected partial moves into both `set` and `replace` with E0920 to bound the pre-existing Core drop-flag defect. Slot teardown remains unimplemented, so current slot values are not finally destroyed and no leak-free State lifetime is claimed. `get` remains Copy-only; `update` remains Copy-only pending 9B.1g; at this historical stage `get_clone` remained unwired. The Rust runtime mirror is unchanged. Sanitizer coverage uses leak checking disabled because UI arenas retain process-lifetime allocations, and hook registration does not imply hook dispatch. See `docs/runtime/RUNTIME_API.md` and `docs/release/KNOWN_LIMITATIONS.md` for the exact current boundary.

**Implementation update (9B.1f-impl-b).** `State::get_clone` now has a `UiStateGetClone` MIR operation and generated-C lowering. Copy payloads use the existing size-checked read and value assignment; supported owned non-Copy payloads read into a non-dropped shallow staging temporary and call `nx_clone_<MirTyId>` to produce an independent owned result. The result follows ordinary Core cleanup, while the slot remains owned by the component. Tested payloads include `I32`, `Bool`, `F32`, `String`, `Vec<I32>`, and owned structs containing owned fields; repeated clones and slot replacement are covered under ASan/UBSan. Non-Copy Option/Result/user enums and Mutex remain E0920-gated, and unsupported clone shapes are rejected rather than byte-aliased. Same-slot get_clone during active update/drop panics through the existing read guard. **OPEN-CLONE-1 is documented limitation A3:** struct glue is field-wise and does not honor a user-written `impl Clone`; ordinary `.clone()` remains E0801 and slot teardown remains 9B.4. The normative signatures and ownership semantics above are unchanged; see `docs/release/KNOWN_LIMITATIONS.md` for the deviation and exact boundary.

**Implementation update (Phase 10.5h / 9B.1g; 2026-12-19).** The generated-C backend now permits non-Copy `State::update` payloads when the existing recursive non-Copy enum and interior-mutability checks pass. The inline adapter continues to mutate the slot in place; it adds no payload clone, transfer, or memcpy. Reassignments are bounded to the committed Phase 10.5f / ADR-0038 old-value Drop-before-write behavior for the whole pointee of one safe `MutRef<T>` dereference and supported static `Field` paths. Generated-C ASan/UBSan/LSan tests at O0 and O2 cover whole `String` replacement and static-field replacement in an owned struct, check RHS-once order, exact old/final drops, replacement reads, and leak-free `nx_ui_run` shutdown. Non-Copy enum updates and interior-mutable payloads remain E0920-rejected; `get` remains Copy-only, and all other State API boundaries are unchanged. No runtime ABI or Rust host-mirror change was made. Unsupported/moved/uninitialized reassignment targets remain fail-closed; panic/abort cleanup is exempt per `MEMORY_MODEL.md` §4.

**Valid:**
```nx
state count: I32 = 4
count.set(4)                              // still invalidates; same value is not special
```
**Invalid:**
```nx
// An implementation MUST NOT optimize this to a no-op merely because T happens to compare equal.
state payload: T = initial
payload.set(replacement)
```

## 4. Dependency tracking

### 4.1 Dynamic read sets

Dependency tracking is **runtime, during render**, not compile-time static analysis. A static read set cannot precisely represent branches, loops, match arms, and runtime helper calls; dynamic tracking follows the path actually evaluated. The runtime MUST maintain a current per-component-instance read set of `StateId`s, with `StateId = (arena, instance path, ordinal)` as in §2.1. Tracking is per slot, not per field: `with`/`get` observes the whole slot; field-level dependency granularity is not specified.

On entering render of instance `C`, create an empty temporary `ReadSet(C)`. Every `get`, `get_clone`, and `with` of a slot during that render records the slot. On successful render/commit, replace the previous set with the new set (remove stale reverse edges, add current edges). On failed/aborted render, no partial set is committed. A dependency read only in a branch is present exactly when that branch executed in the last successful render; a subsequent render that skips the branch removes that edge. Hooks, handlers, and tasks are not render dependency collection contexts; their reads do not add render edges.

The graph is bidirectional and logically equivalent to:

```text
Map<ComponentInstanceId, Set<StateId>>   reads
Map<StateId, Set<ComponentInstanceId>>   readers
```

The reverse map is an index, not a second source of truth. On instance unmount, remove its read set and reverse edges; on slot destruction remove all references to it. The graph must never retain a dead component or slot.

### 4.2 Invalidation relationship and async

A state write always dirties the **owner** instance, as the existing language contract says. A committed reader set also lets runtime/inspector identify components observing a slot and lets scheduler target work where the reader is not already reached by ordinary parent-driven reconciliation. For the current UI model, a dirty parent re-renders its descendants (including children receiving new props or shared state handles), and a write to a parent-owned handle therefore reaches its child readers through that re-render. State sharing is only possible through values/props/handlers reachable in the component tree; a global cross-tree state API is not specified. If future APIs permit non-descendant sharing, direct-reader invalidation semantics must be decided before adding them.

A task suspended at `await` has **no active render read set**. It retains only captured handles/context under the task-scope rules. When it later writes, the ordinary owner-dirty rule applies; when the instance has detached, §7.4.2 governs no-visible-effect writes and drain. A task waiting does not itself constitute a render dependency and cannot keep an unmounted component in the committed tree.

**Valid:**
```nx
view {
    if enabled.get() { Text(text: message.get_clone()) }
}
// On this render: both slots are tracked if enabled is true; only enabled if false.
```
**Invalid:**
```nx
// Invalid tracker behavior: preserving `message` as a dependency forever after a successful
// render where the branch was not taken, or recording reads from an aborted partial render.
```

## 5. Re-render scheduling

### 5.1 Dirty set, frame, batching

A successful `set`, `replace`, or `update` marks the owning instance dirty. Reads, handler calls without writes, derived `let` changes, and task completion without a write do not. A dirty instance is inserted at most once into the pending dirty set; repeated writes coalesce. The pending set is drained at the next host **frame tick** (the runtime's next scheduled UI commit opportunity), matching `UI_LANGUAGE.md` §6.1. “Frame” is a logical host tick, not a wall-clock duration; the platform determines tick delivery. Several writes between ticks produce one render of a component. A write during a render is forbidden (UI_LANGUAGE §6.6), and a hook write schedules the next tick, not recursive synchronous rendering.

The queue may be a single deduplicated set or an equivalent per-tree queue; ordering is normative, representation is not. A scheduled component is removed from the pending set when its render attempt begins; writes after that point enqueue it for a later tick, with a per-frame render cap/open loop detection as described in §5.4. State updates themselves are immediate and are not transactionally rolled back at frame boundaries.

### 5.2 Parent/child ordering and pruning

Reconcile a dirty component and its affected descendants in deterministic tree order: parent render/commit before descendants receive the resulting props; lifecycle ordering remains the explicit child-first ordering in `UI_LANGUAGE.md` §8.1 (hooks run only after the relevant commit). If a parent re-render recreates a child at the same `(parent, slot, key)` identity, the child retains state and receives a render after the parent in the **same logical frame**; a new identity mounts; a removed identity unmounts. No cross-frame delay is permitted merely because a dependency chain has multiple parent/child levels.

Subtree pruning is allowed only when neither a subtree root nor any descendant is dirty and the parent reconciliation has not otherwise required that subtree to be rebuilt. A dirty ancestor causes its children to be visited/re-rendered under current `UI_LANGUAGE.md` §6.4 (“a child whose parent re-rendered is always re-rendered”); implementations may avoid pure work only if observable semantics, fresh handler replacement, and prop delivery remain identical. This qualifies the broad “no dirty descendants” pruning rule: a clean subtree of a clean parent is pruned, but a child under a dirty parent is not silently skipped based on unproven prop equality.

### 5.3 Loop and termination

The conceptual loop is: initial root render and commit → input/event dispatch → immediate state writes → dirty marking → next frame's render/commit → lifecycle hooks → repeat. Initial rendering is started by the root runner/host, not by a state write. Event dispatch is serialized with render/hook/task segments per `UI_LANGUAGE.md` §7.5/§7.4.3. The loop ends on root unmount, explicit runtime shutdown, or host/program termination. The exact `ui::run` blocking/shutdown contract is OPEN in §13.

An implementation must detect runaway hook-driven self-invalidation; UI_LANGUAGE §8.5 requires detection after N consecutive update-only frames (recommended N=50, currently provisional), with panic/diagnostic naming the component rather than silent throttling. A general event-driven application may run indefinitely until shutdown; no arbitrary total-frame limit is specified.

**Valid:** two `set`s to one slot before a frame tick, then one render; a parent and its preserved child reconcile in parent-before-child order in one tick.
**Invalid:** enqueue the same component twice for the same pending tick; render a chain over multiple ticks solely because it is a dependency chain; drop the final update because a write happened while processing an earlier dirty item.

### 5.4 Composed props and child-owned storage (normative; 9B.6a-spec)

This subsection resolves the composed-prop questions Q1–Q3 raised by 9B.6a-fix. It is normative for the scheduler and for generated composition.

1. **Borrowed scalars and Copy values.** A `borrow` property of a child that is passed at an element site is stored in the child instance's runtime-owned storage by value, and each parent render refreshes it. The child's render and its hooks read the stored value, never the caller's frame (UI_LANGUAGE §4.2, §8.2, §8.3).
2. **Borrowed `str` views.** A `borrow str` property may receive only a string literal (static bytes) or a local whose every definition is a literal, passed at an element site. Its `nx_str` value is then stored by value. Any other view is rejected with E0412 at the element call: a view of a caller temporary or local, a forwarded `borrow` property, or a non-Copy borrowed value.
3. **Non-Copy `take` values and children (normative; implemented in 9B.6a-pin).** A non-Copy `take` property or `children` vector is moved into child-instance storage at parent delivery. The storage is retained across child-only renders and replaced by the next parent delivery. It is dropped when the instance unmounts, after its task scope drains (UI_LANGUAGE §4.3, §8.1). Node handles it holds are pinned until released. A child-only render of a composed component with such a value keeps its children and does not report the §5.3 runaway. Pins are `nx_ui_node_pin_many` at registration and `nx_ui_node_unpin` on the env drop (RUNTIME_API). Shapes that the generated code does not register (a `take` type that holds a node handle other than a direct `Vec<ui::Node>`, such as a struct with a `Vec<ui::Node>` field) keep the direct call and are not covered by this item.
4. **Termination of hook writes.** A hook write that clamps state from a collection must be guarded so that it is false when no valid write is needed (UI_LANGUAGE §8.5). An empty collection performs no write, and the state keeps its value until the collection is non-empty.

The scheduler rules of §§5.1–5.3 and §11 are unchanged. Composed children are registered (9B.6a-fix), so a child-only write renders only that child, and a clean sibling receives zero renders. Item 3 is implemented for the composed `take` shapes that the generated code registers. Its gap is listed in KNOWN_LIMITATIONS.

## 6. Derived values

A plain `let` initialized from state is already a derived *calculation*: it runs each time its containing render executes, in source order, and is not itself a slot, state handle, dependency node, or independently invalidatable value. It is correct but may repeat work. Existing examples use this meaning (`UI_LANGUAGE.md` §6.5).

A memoized derived/signal is **not specified**: OQ-UI-3 asks whether `Derived<T>` is a library value or a `derived` member form. No syntax is selected here because §2/§3 component-member grammar admits `state`, `let`, hooks, and `view`, while no accepted decision authorizes a new member production. No `derived x = expr;`, `computed(|| ...)`, or other spelling may be implemented from this document. If later approved, it must specify evaluation timing (eager on dependency invalidation versus lazy on read), cache lifetime, dynamic dependency edges, cycle handling, and equality/invalidation; it must remain equivalent across Compact/Pro.

**Compact/Pro pair (ordinary per-render calculation):**
```nx
// Compact
let doubled = count.get() * 2
// Pro
let doubled: I32 = count.get() * 2;
```
```nx
// Compact
let label = title.with(|s| s.len_bytes())
// Pro
let label: Usize = title.with(|s: borrow String| s.len_bytes());
```
These are plain bindings, not memoized-derived syntax.

Valid: a Compact/Pro `let` reads state and is recalculated during render.
Invalid: claiming that `let` preserves a cache between renders, or accepting an undeclared `derived` member as though grammar already existed. OQ-UI-19 records the syntax/memoization decision.

## 7. Event handling invocation

### 7.1 Dispatch contract

Surface syntax remains a normal component property of `ui::Handler<E>` / `Option<ui::Handler<E>>`; there is no special parser event attribute. The committed element node holds its property name and handler identity. The runtime's dispatch index is logically `(committed element instance identity, event kind/property) -> Handler<E>`. An input source identifies the target element and event, the runtime resolves the handler from the **last committed tree**, creates/owns the event payload, and invokes the handler on the UI executor. This enables invocation of what Part 6 currently only stores.

A handler created by render n remains active until render n+1 commits; at commit the new handler replaces it, matching `UI_LANGUAGE.md` §7.5. Handler sync code is serialized with render/hooks/task segments. Async handlers synchronously produce their future and the runtime spawns it on that instance's task scope (`UI_LANGUAGE.md` §7.4). A `()` return has no effect by itself; a `Future<()>` completion has no effect by itself; only state writes or other explicitly specified runtime effects can cause rendering. Event propagation/bubbling is **not supported**: event goes to exactly the emitting element handler. Multiple handlers for one same event property are not allowed as duplicate properties (E1012); an optional handler means zero or one, not a list. No handler ordering ambiguity remains.

An event delivered to a detached/unmounted instance is discarded; its handler must not be called after removal from the committed tree. Handler errors are not return values; panic abort semantics remain ADR-0005. For async failures, see §9/§13. `Handler<E>` closure representation is resolved by ADR-0020 (§14/§14.1); implementation is the 9B.2-impl handoff.

**Pre-dispatch write for `TextEdit` (ADR-0051, 2026-12-26).** For
`NormalizedInput::TextEdit`, the dispatch layer writes the full new text into
the committed target's bound `State<String>` slot *before* invoking the
handler (write-then-dispatch; mirroring `State::set`: reentrant same-slot
writes panic, the owning component is dirty-marked). If the write fails
(unknown/destroyed/non-`String` handle), the input is dropped with
`DispatchOutcome::ValueNotWritten` and the handler is **not** invoked —
fail-closed, never a silent partial write. Unbound or `Str`-typed `value`
dispatches unchanged. The semantics value reaches the Semantics IR only via
the explicit resolution map (`build_semantics_with_values`); the default
build remains `value: None`. See `docs/decisions/ADR-0051-textfield-value-sync.md`.

**Compact/Pro pair 1:**
```nx
// Compact
Button(label: "add", on_click: move |_| count.set(count.get() + 1))
// Pro
Button(label: "add", on_click: move |e: ui::ClickEvent| count.set(count.get() + 1));
```
**Compact/Pro pair 2:**
```nx
// Compact
TextField(value: name, on_submit: move |_| submit(name.get_clone()))
// Pro
TextField(value: name, on_submit: move |e: ui::SubmitEvent| submit(name.get_clone()));
```
Invalid: a Pro or Compact event property containing two callbacks for the same event (E1012); a runtime dispatching an event to a stale handler after a new committed render replaced it.

## 8. Lifecycle hooks invocation

Timing is inherited from `UI_LANGUAGE.md` §8.1 and is normative: mount runs after the first commit of the component and **whole subtree**, children first and siblings in source order; update runs after each later commit and after children hooks; unmount begins after identity disappears, requests task cancellation first, then runs parent before children, and storage drops only after task drain. Hooks do not run concurrently with a render, handler, or one another. Hook closure registrations are refreshed on render as described in §9.3.1; `on mount` runs once, not on each registration refresh.

Hooks may read/write state, invoke handlers, and call `ui::spawn` from the component's context. Existing cleanup is RAII (stored guards dropped with slots) rather than returned cleanup closures (`UI_LANGUAGE.md` §8.4, OQ-UI-13). Runtime owns task cancellation/drain; hook author chooses work and resource guards but is not responsible for forcibly cancelling task machinery. A `ui::spawn` task belongs to the component instance scope, is cancelled at unmount, and drains before state slots drop. Hook closure borrow-property exemption is confirmed: hooks are exempt from handler view-capture checks, including direct reads of `borrow` properties, as Part 4 report §6 / UI_LANGUAGE §§2.8, 8.2 document.

A hook write schedules another frame. A mount write therefore causes a post-mount update render; an update write causes another update cycle. Conditional write guards are required for convergence. The existing §8.5 loop detector remains provisional at N=50 until runtime experience sets a stable bound.

**Compact/Pro pair 1:**
```nx
// Compact
on mount { ready.set(true) }
// Pro
on mount { ready.set(true); }
```
**Compact/Pro pair 2:**
```nx
// Compact
on unmount { log("closed") }
// Pro
on unmount { log("closed"); }
```
Invalid: registering two `on update` hooks in one component (E1016); awaiting directly in a synchronous hook (E0601; spawn an async block instead).

## 9. Async state

There is no distinct async-state declaration grammar in UI_LANGUAGE §2/§3. Async work is an ordinary `State<T>` slot whose `T` may be an application enum encoding values such as `Loading`, `Ready(T)`, and `Failed(E)`, plus `ui::spawn` or an async handler updating that slot. A `Future<T>` is not itself a state payload contract, and no implicit async initializer is defined. This follows existing §7.4.4: failures are values and the future output is `()`; task errors should be mapped into state by user code.

State re-renders render whatever enum branch is current. Loading/ready/error are not built-in tags and there is no automatic placeholder. If the owning instance unmounts while a task waits, instance task cancellation is requested; cancellation is cooperative at await points, detached writes have no visible effect, tasks drain before slot destruction (`UI_LANGUAGE.md` §7.4.2). The graph records no dependency merely because a task awaits; later state writes use ordinary invalidation (§4).

**Compact/Pro pair 1 — explicit loading state:**
```nx
// Compact
state remote: Remote = Remote::Loading
// Pro
state remote: Remote = Remote::Loading;
```
**Compact/Pro pair 2 — async work in hook:**
```nx
// Compact
on mount { ui::spawn(load_user(id, remote)) }
// Pro
on mount { ui::spawn(load_user(id, remote)); }
```
Invalid:
```nx
// No grammar or semantics currently authorize this syntax:
async state user: User = fetch_user(id)
```
Do not invent an async-state special form or assume task cancellation means immediate destruction. OQ-UI-20 tracks whether a first-class async-state abstraction is warranted; it is not required for ordinary enum-backed state.

## 10. Error states

An “error state” in UI-2027 is an **application value in ordinary state**, typically an enum variant, not a component lifecycle/failure mode. Components do not return `Result`; `?` in render is invalid (E0201), and panic aborts per ADR-0005. Async operation errors are matched and stored as a value, then rendered with ordinary `match`/`if`. The component that starts the operation is responsible for mapping its error; no parent catches child failures. Error boundaries/fallback-on-panic are not specified and cannot be implemented as recoverable semantics under panic=abort without a Core/ADR change (existing OQ-UI-6 remains open; do not resolve it here).

**Compact/Pro pair 1 — error enum slot:**
```nx
// Compact
state result: Remote = Remote::Loading
// Pro
state result: Remote = Remote::Loading;
```
**Compact/Pro pair 2 — render error value:**
```nx
// Compact
match result.get_clone() { Remote::Failed(e) => Text(text: e), _ => Text(text: "working") }
// Pro
match result.get_clone() { Remote::Failed(e) => Text(text: e); _ => Text(text: "working"); };
```
Invalid:
```nx
component Screen() { view { Text(text: fetch()? ) } } // E0201: render returns Node, not Result/Option
```
No syntax or diagnostic code for `error state` is added; the existing state enum and Core error/value semantics suffice. Value-level modeling does not guarantee protection from panic or task cancellation.

## 11. Prevention of unnecessary updates

The formal eligibility rules are:

1. A slot write (`set`, `replace`, `update`) marks its owner dirty unconditionally, including equal values. Read-only access never marks dirty.
2. One instance appears at most once in the pending dirty set per frame; any number of writes coalesce. The value still changes at each write in program order.
3. A dirty parent reconciles descendants under §5.2; a clean parent with no dirty descendant can skip its subtree. New/removed keyed identities mount/unmount as §4.6 directs.
4. A component that has no dirty ancestor, no dirty slot of its own, no required prop/identity reconciliation, and no dirty descendant is **not** scheduled. A component under a dirty parent is rendered in accordance with §6.4 even if a value compares equal; arbitrary child memoization is not part of this contract.
5. No equality comparator is performed by default; `Eq` is not inferred and equal `set` is still an invalidation. This is intentional, not an unimplemented optimization.
6. A render count in tests means one invocation of a component body for one stable `ComponentInstanceId`; mounts count as initial render, commits alone do not count as extra renders, and a parent-induced child render counts. Retries after an internal failed render require explicit test classification; no retry policy is specified because runtime error handling is open.

These are practical bounds, not a promise of minimal work across all platform/layout systems. A scheduler may combine dirty causes but MUST preserve immediate values, handler replacement on commit, and lifecycle order.

Valid: two writes then one frame produces one owner render; a clean unrelated subtree receives zero render calls. Composed props follow §5.4: a literal `borrow str` or a `Copy` `borrow` child re-renders alone on its own write.
Invalid: count two renders for two writes to one slot before one tick; skip a child render solely because old/new props compare equal when the parent commit requires that child to update.

## 12. State consistency testing

“State consistency” means at least:

- after successful `set(v)`, a subsequent read in the same serialized callback and in the next render observes `v`;
- after `update(f)`, a subsequent read observes the in-place result `f(old)`; `replace(v)` returns the exact old owned value and subsequent read returns `v`;
- `get` is available iff `Copy`; `get_clone` yields independent owned data under `Clone`; borrowed `with` cannot escape and does not mutate;
- each instance/ordinal has one initializer evaluation; keyed identity preserves its slot and changed identity initializes fresh;
- a write dirties exactly the owner initially, deduplicates queueing, and reaches descendants via deterministic reconciliation; conditional read edges are replaced after commit;
- no write occurs during render; reentrant same-slot mutation is rejected; unmount/cancellation/drain obey lifetime rules.

Required 9B test categories, assigned to relevant implementation sub-milestones (not written in this session): 9B.1 operations/ownership/deep-copy/drop/reentrancy; 9B.2 dependency sets, branch switching, cleanup, event dispatch; 9B.3 dirty deduplication/batching/order/pruning/render counts; 9B.4 derived-value decision if accepted, hook order and loop guard; 9B.5 async executor, send-boundary E0603, cancellation/stale completion/errors; 9B.6 runner/shutdown/fixture and end-to-end consistency. Every Compact/Pro pair must have equivalent observable traces.

Tests MUST be deterministic: use a manual frame-step driver and controllable/mock event source; use barriers/manual futures or explicit executor polls, not wall-clock sleeps or timing thresholds. A bounded render loop is appropriate: test drives one tick, inspects counts/values, and asserts no unexpected pending work; infinite-loop tests assert the deterministic loop-guard diagnostic. Fixture clocks/sequences are logical counters, not timestamps from wall time.

**Valid test-driving model:** mount → inspect state → dispatch one mocked click → assert immediate value → advance one frame → assert exactly one owner render.
**Invalid test:** sleep 16 ms and assume the host rendered exactly once; test only rendered pixels while ignoring state/dependency behavior.

## 13. `ui::run` and `ui::spawn`

### 13.1 `ui::spawn`

Existing UI_LANGUAGE §7.4.1 specifies `ui::spawn(future: Future<()>) -> ()`, callable only with component context in hooks and handler bodies, lowered to `ui::__spawn(__ctx, future)`. It is forbidden in render-time member `let`/initializer/property evaluation (E1016) and outside a component task scope (E0602). Its future is a child of the component instance task scope under the application root scope; task segments run on the UI executor, are serialized, and cancellation/drain follow §7.4.2 and ADR-0011. It returns no handle in the current specified shape. UI-language §7.4 notes handle/cancellation conveniences as follow-up, not assumed here.

A failure must be handled as a value by the async function and stored in state; `Future<()>` has no error result policy yet. Unhandled panic aborts as ADR-0005. Do not detach tasks or capture `!Send` state handles in `spawn_blocking`; worker capture has E0603 (see §18). `ui::spawn` works from lifecycle hooks and event handler body/future context, not from component render.

Compact/Pro pair 1 and pair 2 are shown in §9; no separate syntax exists. Valid: `on mount { ui::spawn(work()) }`. Invalid: `let started = ui::spawn(work())` at component render scope (E1016).

### 13.2 `ui::run` — [OPEN]

The only current specification is provisional `ui::run(App)` in `UI_LANGUAGE.md` §9.3.9 / §9.5: a compiler-known library entry point accepting a root component with no required properties. No language keyword is warranted; intended convention is an ordinary library function/builtin, but its exact type and effects cannot be fixed before host integration. Unresolved: does it block until root unmount/shutdown or return a handle; whether there is one root or multiple; who owns the application task scope; how initial render, host frame/event loop, root unmount, program exit, and shutdown are represented; whether the return type is `()` or a runtime handle; and how preview uses the same contract. These choices interact with platform dispatcher and Phase 10 preview. OQ-UI-21 tracks resolution by 9B.6 + 9G/Phase 10 host contract; no invented callable signature is given.

Valid existing provisional usage:
```nx
fn main() -> () { ui::run(App) }
```
Invalid to claim from this specification: `ui::run` is already implemented, necessarily blocks, or necessarily supports exactly one root. This example only reflects the provisional intended shape.

**Provisional per 9B.4 (re-run); OQ-UI-21 stays OPEN — revisit in 9G/Phase 10.** With explicit session authorization, the 9B.4 re-run implemented a documented provisional host contract in the C runtime (`nx_ui_run`) and its safe-Rust mirror (`UiRuntime::run`), without settling OQ-UI-21: it **blocks** and returns `i32` (0 clean, nonzero error; no handle); **one root per call** (multiple roots deferred); the runner **owns the application task scope** (ADR-0011 — spawned tasks would cancel on return; none exist before 9B.5); internally it performs the initial render, frame loop, event dispatch (`nx_ui_event_dispatch`, §7.1), and schedule execution (9B.3c-2), with **shutdown = program exit / host termination** via the host event pump returning end-of-input (no signal API); and **preview (Phase 10) uses schedule-compute/execute directly, not `ui::run`**. This note records the provisional shape only; it is not a resolution of OQ-UI-21 and does not fix the final type for 9G/Phase 10.

## 14. Erased closures / OQ-UI-16

**Status: RESOLVED by ADR-0020 (Accepted).** OQ-UI-16 asked which erased escaping-closure representation can safely support generated-C invocation while satisfying creation, repeated invocation, replacement, drop, non-`Copy` captures, and UI-executor-local `!Send` captures. The decision is **Option C: a generation-checked handle table with per-entry retain/release**. Design-a supplies Rust-host `Box`/`Rc` evidence; design-b supplies the primary C-generated ownership-ABI and safety evidence. See `docs/decisions/ADR-0020-erased-escaping-closures.md` for the alternatives, measurements, limitations, and revisit criteria.

The current C thunk is not a callable ownership representation: its `env` points to a render-function stack local, and its raw closure function pointer has a per-closure typed signature. OQ-UI-16 is resolved at the design level only; the runtime, generated-C ABI, and codegen changes are explicitly deferred to 9B.2-impl. This resolution does not change X-29 or any other open question.

### 14.1 `Handler<E>` representation (normative; 9B.2-impl contract)

`Handler<E>` is a non-`Copy`, cloneable source-language owner represented in generated C by a `uint64_t` handle encoding the pair `(idx, gen)`. The corresponding C shape is `typedef struct { uint32_t idx; uint32_t gen; } nx_ui_href;` (8 bytes); pack/unpack is centralized in the runtime so generated code treats the value as an opaque integer. A handle is not an owning C pointer. Each logical owner has one table reference; copying the integer bits does **not** clone ownership. `Handler::clone` must call retain, and move/drop paths must transfer/release exactly one reference. The table is confined to the UI executor and each live entry owns `{call, env, drop_fn, env_size, generation, refs, live}`. The raw closure function pointer must never be invoked under a guessed signature.

The runtime/codegen boundary for 9B.2-impl is:

```c
typedef void (*nx_ui_erased_call)(void *env, void *event_ptr,
                                  size_t event_size);
typedef void (*nx_ui_erased_drop)(void *env);

uint64_t nx_ui_handler_new(nx_ui_erased_call call,
                           nx_ui_erased_drop drop_fn,
                           const void *env, size_t env_size);
void nx_ui_handler_retain(uint64_t handle);
void nx_ui_handler_call(uint64_t handle, void *event_ptr,
                        size_t event_size);
void nx_ui_handler_replace(uint64_t old_handle, uint64_t new_handle);
void nx_ui_handler_drop(uint64_t handle);
```

These signatures describe the required ABI contract; implementation may use an equivalent internal spelling while preserving the handle and ownership semantics. At `Handler::new`, codegen emits a per-closure call adapter and field-wise drop glue. `nx_ui_handler_new` copies/moves the closure environment into heap-owned storage (`malloc` plus copy in the measured design), records the adapter/drop glue and size, creates a live table entry with one reference for the returned owner, and returns its packed handle. The source temporary is moved-from and must not later drop the moved captures. A capture-less environment may use a null drop function. Table growth may be amortized; a no-allocation/bounded profile must separately specify and provision its capacity.

`nx_ui_handler_retain` increments the live entry's non-atomic reference count for a clone. `nx_ui_handler_call` decodes the handle, checks that the slot is live and its generation matches, takes a temporary retain across the adapter invocation, then releases it. The adapter erases the closure-specific signature to `(env, event_ptr, event_size)` and invokes the closure with `E` by value. On successful generated-Handler dispatch, the event becomes owned by the callback's event parameter: existing MIR scope/drop-flag cleanup destroys an unmoved drop-needing event once on normal closure exit, while a move onward transfers ownership and suppresses a second source drop. The runtime does not drop the event after a successful callback. If the handle is stale or rejected before invocation, the runtime remains responsible for using the type-specific drop path once before panicking and aborting (ADR-0005). The temporary retain is mandatory: it keeps the environment alive if dispatch reentrantly replaces the handler; handler-environment ownership and event cleanup are independent. `event_size` is ABI metadata; it does not replace type-specific event ownership/drop glue. The owned-transfer decision is defined **per dispatch site in the compiler's dispatch-site registry** (13A-impl-4 / ADR-0050): the registry maps a dispatch-site callee to its closure-argument position and contains exactly one entry today — the generated `Handler::new` constructor (its first callback argument). Ordinary source-level closure parameters are never registry entries and keep `ParamMode::Borrow`. Owned transfer (successful dispatch; the callback's scope/drop-flag cleanup owns the event) and stale/rejected dispatch (the runtime destroys the payload via the drop callback before aborting; the adapter is never invoked) are two alternative, mutually exclusive paths — never both for the same event.

`nx_ui_handler_replace(old_handle, new_handle)` transfers one already-owned reference for `new_handle` into the committed slot and releases exactly the old committed reference. Outstanding retained clones of the old handler remain valid. When a release makes an entry's `refs` reach zero, the runtime runs its drop glue exactly once, frees the environment, marks the entry dead, and increments its generation before reuse. Thus generation advances on final release/reclamation, not merely because one committed reference was replaced. `nx_ui_handler_drop` releases one owner under the same rule. A `uint32_t` generation must not wrap: retire a slot or widen the generation before reuse would permit an old handle to become valid again. Calls through a stale handle are detected and panic+abort, not undefined behavior.

Non-`Copy` owned captures are moved into the entry and dropped exactly once at final release. `!Send` captures are supported only on the UI executor; this ABI does not make handlers transferable to workers. The refcount is non-atomic under UI-executor confinement. X-29 / Core Send classification and worker-boundary E0603 completeness remain BLOCKED and are unchanged (see §18). Async handlers continue to use the separate scoped-task path in §7.1.

**Valid:** every cloned or moved `Handler<E>` has a balanced table reference; dispatch goes through the generation-checked handle and emitted adapter; replacement cannot free an environment while an invocation or retained clone still owns it.
**Invalid:** storing `&stack_local` as an escaping environment, invoking a raw per-closure function pointer through an invented signature, copying handle bits as though that retained ownership, or transferring the UI-local handler across a worker boundary.

## 15. Agent state inspector API

The logical API is a read-only, versioned structured snapshot independent of transport. Proposed JSON envelope (schema major fixed at `1`; additive fields only within v1):

```json
{
  "schema": "nexa.ui.state-inspector/v1",
  "sequence": 42,
  "tree_id": "opaque-session-id",
  "components": [{
    "instance_id": "opaque-stable-for-session-id",
    "component": "app::Counter",
    "parent_id": null,
    "states": [{
      "name": "count", "slot": 0, "type": "I32",
      "state_id": "opaque-state-id", "value": {"kind":"redacted"},
      "last_write_sequence": 41
    }],
    "reads_state_ids": ["opaque-state-id"]
  }],
  "dependencies": [{"state_id":"opaque-state-id", "reader_instance_ids":["opaque-instance-id"]}]
}
```

IDs are session-scoped opaque values (not memory addresses); ordering of components/state slots/dependency lists is deterministic (tree preorder / slot ordinal / stable ID sort). `sequence` is a monotonically increasing logical event/update counter, not wall-clock time. Type/name/owner/dependency information is available in dev/preview and explicitly enabled debug sessions. Values MUST be redacted by default: arbitrary user types may contain credentials or personal data and Core has no universal stable serializer. An opt-in, type-directed debug formatter may expose values only when the project/user enables it; no raw memory dump. Inspector is read-only: it cannot call `set`, execute handlers, or mutate application state. Any future edit command requires explicit user approval and an audit trail, following Master Prompt §27/§13 source preservation.

The wire shape is specified; the query transport (CLI, LSP request, Studio endpoint, or more than one) and authorization mechanism are OPEN OQ-UI-22 for Phase 10 Agent/Studio architecture. No transport or endpoint is claimed implemented here.

Valid: a read-only inspector returns current component/slot/type/dependency metadata, redacted value, and logical update sequence.
Invalid: serialize every `T` with debug formatting by default or accept an agent-issued state mutation without user approval.

## 16. Preview state fixtures

A **state fixture** is external, named, versioned preview input that supplies initial values to specific state slots before the first simulated render. It does not rewrite source, persist to the real application, or replace an initializer in production. Contract format: JSON document with schema `nexa.ui.state-fixture/v1`, keyed by fully qualified component type and state member name; repeating instances may be targeted by a stable preview instance path/key selector. Example:

```json
{
  "schema": "nexa.ui.state-fixture/v1",
  "component": "app::Counter",
  "states": {"count": 7}
}
```

Preview tooling validates fixture schema, component/slot existence, payload type and supported literal encoding; an invalid/unknown value is a preview diagnostic, not silently coerced. A fixture is applied only in explicit preview mode and takes precedence over the declared initializer for that preview instance; subsequent updates use the ordinary reactive state rules. Unsupported/unserializable `T` remains initializer-driven and is reported as not fixtureable. The fixture is not Nexa language syntax and cannot be embedded as a `state` declaration modifier.

Every preview surface must label the result **SIMULATED PREVIEW** and list fixture/mock inputs; it must not imply that native events, OS lifecycle, scheduling latency, network I/O, error boundaries, or rendering are real. Real runtime state executes component initializers and real host/event/task mechanisms; preview fixture state substitutes only initial values, and preview mocks external I/O. Phase 10 owns delivery and inspector integration (Master Prompt §26 and Workstream 11). Fixture serialization rules for arbitrary user-defined types and the exact per-instance selector are OPEN OQ-UI-23; v1 contract only promises JSON-compatible scalar/enum/record values supported by the preview codec.

Valid: fixture a numeric counter to 7 in preview while labeling it simulated.
Invalid: inject fixture values into a normal app run or claim mocked fetch/network completion is real execution.

## 17. Compact/Pro equivalence for reactive state

The semantic model is surface-neutral. Existing state member syntax remains `state name [: T] = expr`; Compact may infer `T`, Pro requires explicit `T`; state handle operations and hooks use Core expressions/blocks. `let` is ordinary per-render binding. Async/error states are values in ordinary `State<Enum>`; `ui::spawn` is a library call, not async-state syntax. Event properties use the existing closure rule H; Pro gives explicit closure parameter types and statement terminators. Hook syntax is identical except Core block terminators. No construct in this model is Compact-only or Pro-only semantically. Memoized `derived` syntax is not approved and therefore has no Compact or Pro spelling.

**State declaration pairs:**
```nx
// Compact
state count = 0
// Pro
state count: I32 = 0;
```
```nx
// Compact
state label: String = String::from("ready")
// Pro
state label: String = String::from("ready");
```
**State operation pairs:**
```nx
// Compact
count.set(count.get() + 1)
// Pro
count.set(count.get() + 1);
```
```nx
// Compact
items.update(|xs| xs.push(item.clone()))
// Pro
items.update(|xs: mut Vec<Item>| xs.push(item.clone()));
```
**Derived ordinary-let pairs:**
```nx
// Compact
let doubled = count.get() * 2
// Pro
let doubled: I32 = count.get() * 2;
```
```nx
// Compact
let empty = items.with(|xs| xs.is_empty())
// Pro
let empty: Bool = items.with(|xs: borrow Vec<Item>| xs.is_empty());
```
**Async/error value pairs:** see §9–§10 declarations; both surfaces use `state remote: Remote = Remote::Loading` and normal enum matching, with only `;`/types differences. **Handler pairs:** §7 provides two. **Hook pairs:** §8 provides two. These are at least two representative Compact/Pro equivalents for each currently valid reactive construct; because there is no accepted distinct derived/async/error syntax, no imaginary syntax pairs are offered.

Valid: both surface forms lower to identical state-slot ordinals, handle ops, closure capture semantics and render behavior.
Invalid: changing state initialization frequency, ownership, dispatch, or scheduling by surface; requiring `derived` only in Compact.

## 18. X-29 / E0603 interaction

The boundary is the Core worker-task boundary, not the fact a closure is called “async.” Instance UI tasks run on the UI executor and are intentionally `!Send`-capable under UI_LANGUAGE §7.4.3; capturing `State<T>`, `Handler<E>`, or `ui::Context` in a UI task is permitted. A worker/blocking task that must cross threads requires `Send` captures. If it captures a `State<T>` handle (or any other `!Send`/`!Sync` value), reject with existing E0603 per `ERROR_SEMANTICS.md` §3 / UI_LANGUAGE §7.4.3/X-29. The supported workaround is to move only Send input into the worker, compute an owned Send result there, await/join it in the UI task, then write state on the UI executor.

Example valid pattern:
```nx
on_click: move |_| async move {
    let computed = spawn_blocking(move || compute(send_input)).await
    result.set(computed)
}
```
Invalid:
```nx
on_click: move |_| async move {
    spawn_blocking(move || state.set(compute())).await // E0603: State handle crosses worker boundary
}
```

9B.1–9B.4 are **not** blocked on X-29 because basic operations, graph, scheduling and hooks need no worker capture. 9B.5 may implement UI-executor async tasks under the already specified rules, but its worker-offload/E0603 acceptance tests and any claim of complete async-handler support are **blocked on Core's Send classification/X-29 resolution**. It may proceed only with the documented workaround and existing E0603 path enforced; it must not invent an exemption or silently capture a handle into a worker. Record the prerequisite in 9B.5 plan.

Compact/Pro equivalent syntax is the same async closure rule from UI_LANGUAGE §7.4; Pro annotates handler event type. No UI diagnostic code is allocated: E0603 retains Core meaning.

## 19. Open questions

| ID | Exact question | Why open | What resolves it |
|---|---|---|---|
| OQ-UI-3 (existing) | Is memoized derived state a library `Derived<T>` or a `derived` component member, and what are its cache/invalidation semantics? | Existing document intentionally defers it; no cost evidence or approved syntax. | 9B profiling + language/ownership decision; update Compact/Pro syntax together. |
| OQ-UI-4 (existing) | Can stale State handles be rejected statically, or is runtime panic/weak handle the only feasible contract? | Core has no component-instance lifetime type. | 9B ownership prototype; otherwise retain §6.2 runtime panic. |
| OQ-UI-6 (existing) | Are error boundaries required, despite ADR-0005 panic=abort? | Requires product decision and possibly recoverable-panic model. | MVP 4 decision and ADR/Core error model; not resolved here. |
| OQ-UI-12 (existing) | Should `on update` receive previous props/state rather than shadow slots? | Snapshot ownership/Clone cost is unspecified. | 9B experience with existing comparison idiom. |
| OQ-UI-13 (existing) | Should mount hooks return cleanup closures in addition to RAII guards? | Duplicates unmount and escaping closure lifecycle. | 9B subscription API design; retain RAII until decided. |
| OQ-UI-16 (RESOLVED) | Which erased escaping closure representation supports generated C invocation safely? | C ABI, lifetime/drop, allocation, and call strategy required comparative evidence. | Resolved by ADR-0020: Option C, generation-checked handle table with per-entry retain/release; see §§14–14.1. |
| OQ-UI-18 (RESOLVED) | Are interior-mutable payloads permitted, and how are unmediated mutations tracked? | No: interior-mutable payloads are not state-sound; the State policy rejects them rather than attempting to track unmediated mutation. | See resolution below and the E0920 implementation boundary in §2.2. |
| OQ-UI-19 (new) | Is a memoized derived value syntax, a library type, or deferred indefinitely? | No approved member grammar; OQ-UI-3 remains open. | 9B benchmark/design decision and UI_LANGUAGE additive grammar amendment. |
| OQ-UI-20 (new) | Is first-class async state required beyond enum-backed `State<T>` plus scoped tasks? | Workstream requires async state but existing UI_LANGUAGE specifies async task/value patterns, not an async-state type or initializer. | MVP sample app/9B.5 proof; if needed specify cancellation, error, and Compact/Pro semantics. |
| OQ-UI-21 (new) | What is the exact `ui::run` type, blocking/handle behavior, root multiplicity, and shutdown contract? | §9.3.9 is provisional and platform/preview host contract does not exist. | 9B.6 with 9G and Phase 10 host contract; no guessed signature. |
| OQ-UI-22 (new) | Which transport exposes the logical state inspector, and how is user authorization represented? | Master Prompt asks agent APIs but does not select CLI/LSP/Studio endpoint. | Phase 10 agent/Studio API/security design; preserve versioned read-only schema. |
| OQ-UI-23 (new) | How are arbitrary state types encoded in fixtures and how are repeated/keyed instances targeted? | Stable source identity and generic serialization are not settled. | Phase 10 preview codec design; keep unsupported values initializer-driven. |
| Core X-29 | Is Core Send classification complete enough for E0603 on all closure capture types? | Phase 5/6 reports flag the classification as blocked; UI async worker captures depend on it. | Core Send classification and E0603 conformance tests before claiming 9B.5 worker-offload coverage. |

**OQ-UI-18 resolution.** Interior-mutable payloads are not state-sound and are rejected. State-mediated mutations use `set`, `replace`, and `update`; `get_clone` is an owned read, not a mutation. Mutation through a payload's own interior-mutable API can bypass State's write path and thus future dependency tracking (9B.3) and re-render scheduling. Intercepting every such mutation would require a substantial mutation-tracking design with no established near-term need; rejection is bounded and revisitable. The current generated-C check covers the known builtins and their structural occurrences as described in §2.2, not arbitrary hidden foreign behavior. Revisit if a future `Tracked<T>` or equivalent change-detection hook can mediate mutations, or if concrete user demand (for example `State<Mutex<T>>`) justifies a design.

**OQ-UI-20 deferral annotation (13C-pending-future impl-1, 2026-12-29).** The 13C-pending-future design (§6) ratified this row OPEN as *deferred, documented*: enum-backed `State<T>` with `Loading` / `Ready(T)` / `Failed(E)` plus scoped `ui::spawn` is the specified and only supported async-state pattern. impl-1 ships suspending `await` on the `nxr_async::sleep` timer path only (ADR-0055, 2026-12-29); it adds no `async state` declaration, no implicit async initializer, no `Future<T>` state payload contract, and makes `Future<T>` no more nameable than before. First-class async state is a future commission's decision, not this one. This row remains **OPEN** and is re-opened for resolution only by a future commission with (a) MVP sample evidence that the enum pattern fails a real requirement, (b) a concrete Compact/Pro semantics + grammar proposal via freeze-lift ADRs (STATE_MODEL §9, UI_LANGUAGE §2/§3), and (c) cancellation/error/`ui::run` semantics specified.

The 13 pre-existing OPEN OQs in `UI_LANGUAGE.md` §12 remain open; none is resolved by this document. OQ-UI-16 is resolved above by ADR-0020; OQ-UI-18 is resolved above; OQs 19–23 remain reactive/inspection/preview-specific questions and are unchanged. No diagnostic allocation is needed; existing E1018/E1016/E0602/E0603, E0920, and Core diagnostics cover stated invalid cases.

## 20. References

- `docs/ui/UI_LANGUAGE.md` §§2–3 (syntax/equivalence), §4.6 (identity), §6.1–6.7 (state/reactivity/error values), §7.3–7.5 (handlers/async dispatch), §8.1–8.5 (hooks/cleanup), §9.3.1–9.3.9 (lowering and provisional runner), §9.5 (callable builtins), §11 (diagnostics), §12 (open questions).
- `docs/NEXA_MASTER_PROMPTS.md` Phase 09 Workstream 2 (Reactive state), Phase 10 §§26–27 / Workstream 11 (preview and agent inspection).
- `docs/decisions/ADR-0002-dual-surface-syntax-model.md`, `ADR-0004-memory-and-ownership-model.md`, `ADR-0005-error-handling-model.md`, `ADR-0008-ui-rendering-strategy.md`, `ADR-0011-concurrency-model.md`.
- `reports/PHASE_09_PART1_REPORT.md`; `PHASE_09_PART4_REPORT.md` §6; `PHASE_09_PART5_REPORT.md`; `PHASE_09_PART5_CLEANUP_REPORT.md` §§4–5, 9–10; `PHASE_09_PART6_REPORT.md` §§5–8, 11–14.
- `compiler/nexa-sema/src/check/ui.rs` (state owned-type check, hook and handler checks); `runtime/nexa-ui/src/lib.rs` (Rust construction/state/handler mirror); `runtime/nexa-ui/nxr_ui.c` and `.h` (C ABI slot bytes and thunk storage); `runtime/nexa-ui/tests/` (construction-only smoke coverage).
