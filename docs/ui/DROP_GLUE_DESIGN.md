# UI State Non-Copy `set` Drop-Glue Design (9B.1e-design)

**Status:** design only. This document proposes no implementation, tests, or ABI changes. It does not change the normative language contract in `STATE_MODEL.md`.

## Scope and evidence

This design addresses only the drop capability needed before a later implementation of `State::set` for non-`Copy` payloads. It does not design non-`Copy` `update`, `get_clone`, or `get`; it does not enable enum payloads; and it does not resolve OQ-UI-18 or OQ-UI-16.

The normative contract is `docs/ui/STATE_MODEL.md` §§2–3. In particular, §2.1 says the component instance owns the slot value and that the value is destroyed at instance teardown; §2.2 makes no `Copy` or `Clone` bound on `State<T>`; §3.2 says `set(v)` moves `v` into the slot, drops the previous value, and dirties the owner even when equal; §3.3 rules out equality short-circuiting. §3 does **not** define the relative timing of the old-value drop and the new-value store.

Relevant implementation evidence:

- `compiler/nexa-sema/src/ownership.rs:30–68` classifies `Copy`; primitives and references are Copy, while nominal structs/enums use their declared `derive_copy` flag. This predicate is not a drop predicate.
- `compiler/nexa-mir/src/ir.rs:252–335` has a separate `MirTypeArena::needs_drop` structural walk. It recognizes owned types and aggregates, and includes a noteworthy `Mutex<T>` caveat described in Q1.
- `compiler/nexa-codegen-c/src/emit.rs:846–894, 1278–1395` already emits static, per-MIR-type `nx_drop_<id>(T *)` helpers for MIR types classified as needing drop. Those helpers cover strings, containers, aggregates, custom `Drop`, and active enum variants. This is ordinary Core cleanup support, not state-slot cleanup.
- `compiler/nexa-codegen-c/src/emit.rs:2043–2096` currently rejects non-Copy `UiStateSet`; Copy `set` writes through `nx_ui_state_write`. `UiStateReplace` reads the old bytes into a separate result temporary and then performs a raw write, deliberately transferring the old ownership instead of dropping it.
- `compiler/nexa-mir/src/ir.rs` defines `RuntimeOp::UiStateSet` with no extra fields; the payload type is available from its value operand. The op's shape need not change for the recommended design.
- `runtime/nexa-ui/nxr_ui.c:36–46, 197–277` stores `ctx`, ordinal, byte buffer, size, a `fresh` bit, and `with_depth`/`updating` guards. `nx_ui_state_write` is a size-checked `memcpy`, with no drop. `nx_ui_state_is_fresh` consumes `fresh` before the generated initializer writes the first value.
- `runtime/nexa-ui/nxr_ui.h:109–130` declares the current slot/read/write ABI. The existing write signature is `nx_ui_state_write(uint64_t state, const void *value, size_t size)`.
- `docs/specification/MEMORY_MODEL.md` §4 says initialized locals drop once, fields drop in declaration order, and destructors are non-failing/non-unwinding; panic abort provides no rollback guarantee.

The checked-in 9B.1d workaround report's actual headings differ from the subsection descriptions in the session request: its §10 is “What Was NOT Done,” and its §6 is “Step 2 — Fix.” Those actual sections were read. The Option/Result boundary is also stated in its §§1, 4, 5, 7, and 11 and in `STATE_MODEL.md` §3.3: structurally non-Copy enum State payloads remain gated with E0920; no enum gate is removed here.

## Q1. Which payload types need a drop function?

### Rule

A payload `T` needs a drop function exactly when destroying a live `T` must run runtime cleanup for `T` itself or for one of its owned subvalues. This is structural and monomorphization-specific. It is **not** equivalent to `!Copy`: a type may be non-Copy but have no destructor work, and a type may need a drop function regardless of whether a nominal Copy flag was set elsewhere.

For the ordinary payloads in scope, use the MIR `needs_drop(T)` result to select drop glue, not `!is_copy(T)`. `is_copy` controls the current `set` restriction; it is a separate property. The existing C helper generator already follows this distinction by collecting types through `needs_drop`.

| Payload | Drop-glue decision for `set` | Evidence / boundary |
|---|---|---|
| `i32`, `Bool`, `f32` and other scalar primitives | No drop function. | Primitive values have no owned runtime resource; MIR `needs_drop` returns false. They are also Copy. |
| `String` | Drop required. | Existing helper calls `nx_string_drop`. The old string must be destroyed on an overwriting `set`. |
| `Vec<U>` | Drop required even when `U` is Copy. | The vector buffer must be freed; the helper additionally drops each element when `needs_drop(U)` is true. |
| `MyStruct { a: i32, b: String }` | Drop required. | Structural propagation through the field; a generated helper drops the String field (and any user `Drop` implementation according to existing Core glue). |
| `MyStruct { a: i32, b: f32 }` | No structural drop required, provided it has no custom `Drop` and no hidden owning fields. | `needs_drop` recurses through fields. It may still be nominally non-Copy if it lacks the Copy derive; that does not create drop work. |
| A user type with a custom `Drop` implementation | Drop required even if all fields are scalar. | `AdtDef::drop_fn` makes `needs_drop` true; the existing helper calls that function and then emits field cleanup. |
| Enums | The existing type helper can drop the active variant's fields, but non-Copy enum State payloads remain out of scope and rejected. | `emit_drop_helper` emits a tag switch. The 9B.1d Core enum ownership defect and the E0920 state gate remain; the existence of general enum cleanup is not approval to enable it for State. |
| `Option<U>`, `Result<U,E>` | Out of scope when non-Copy; continue rejecting through the existing E0920 boundary. | They use enum representations and share the Core enum issue. This design neither removes nor broadens that gate. |
| Generic wrapper such as `MyBox<T>` | Decide after monomorphization. If its instantiated representation owns `T` or has its own `Drop`, it needs glue; a drop-free instantiation does not merely because the generic source mentions `T`. | MIR types and their `needs_drop` walk are monomorphized. The wrapper's actual definition and custom `Drop` still matter. |
| Reference `&T` | No drop function; a borrow is Copy/non-owning. | References are not permitted as State payloads under `STATE_MODEL.md` §2.2 (E1018), so this is a classification fact, not an enabled State case. |
| `State<U>` handle | No drop function. | The handle is a Copy, non-owning capability; the component slot, not the handle, owns `U` (`STATE_MODEL.md` §2.1). |
| `Box<U>`, `Shared<U>`, `LockGuard<U>` | Existing MIR classifies these as needing drop. | The codegen helpers free/release/unlock their owned runtime representation and recursively drop inner values as appropriate. |

### Q1 open classification caveat

`MirTypeArena::needs_drop` currently handles `Mutex<T>` by returning only `needs_drop(T)` (`compiler/nexa-mir/src/ir.rs:316`). The emitted `Mutex` drop helper, however, frees the allocated mutex header whenever present (`compiler/nexa-codegen-c/src/emit.rs:1322–1334`), and `MutexNew` allocates that header (`emit.rs:1842–1848`). On the evidence available, a `Mutex<i32>` appears to own a resource even though the current predicate can classify it as not needing drop, which also means its helper may not be collected. **OPEN:** Should `Mutex<T>` need drop independently of `T`, and are Mutex/interior-mutability payloads in the supported State boundary? Resolve the intended Core ownership/classification and State payload policy before claiming support. This document does not resolve OQ-UI-18 or propose a sema change.

## Q2. Where should the drop function come from?

### Alternatives

| Choice | Complexity and function location | ABI / slot representation | Soundness and future use |
|---|---|---|---|
| **A — per-type helper, one callback per slot** | Reuses existing `nx_drop_<id>` generation. A small adapter may be needed because the helper currently has a typed `T *` signature while a generic C ABI callback is naturally `void *`. Helpers are static functions in the generated C translation unit; each slot stores a pointer to its helper. | Add one nullable `drop_fn` field to the slot record and an additive registration/write API. Keep the old function signatures. | Runtime can centralize initialized-state checking, access guards, old-value destruction, and overwrite. A slot's callback is fixed at registration and can be checked when the slot is reacquired. Existing replace must keep a raw, non-dropping write path because it transfers the old value to its result. The same per-type helper could later support teardown, but does not define teardown policy. |
| **B — direct drop at each codegen `set` site** | Codegen can call the existing static typed helper directly. Each `set` site emits an initialized query, a read into a temporary, drop, then the existing raw write. There is no runtime drop callback. | Still needs an initialized-state bit and a new `nx_ui_state_is_initialized` query (or equivalent); the slot bytes are not exposed to codegen. So this is not literally ABI-free, although it avoids a callback parameter/field. | The type is known statically at the site, but the runtime cannot validate a mismatched dropper or reuse the operation for teardown. More code is emitted per site. Drop happens outside a runtime-owned replacement operation, making a same-slot reentrancy guard harder to enforce. `replace` would need to remain on a separate no-drop path. |
| **C — per-type helpers in a general per-slot vtable** | Similar codegen cost to A, plus a vtable type and initialization/validation rules. Vtable data or pointers also live for the generated translation unit's lifetime. | The slot stores a pointer to a table (for example, drop/clone operations) rather than one callback. This changes more runtime representation and ABI surface. | It anticipates future operations, but there is no agreed clone/update contract yet. A table alone does not solve Clone semantics, Core reassignment, or slot teardown. It adds complexity before those designs exist. |

### Recommendation: Option A, minimal form

Use the existing static per-type drop helper and register **one drop-function pointer per slot** for `needs_drop(T)` payloads. This is Option A's minimal form, **not** a general-purpose type vtable. Generate a `void *` adapter if needed rather than changing the existing typed `nx_drop_<id>` helper ABI. Keep all callback code static in the generated C translation unit; store only the function pointer in the corresponding slot record.

This fits the existing drop-helper infrastructure and gives the runtime a single place to enforce initialization and access checks. It also lets codegen distinguish “ordinary raw write” from “set that drops the displaced value.” A full vtable should be considered only in a separately approved clone/other-type-operations design.

Accepted trade-offs: each slot with drop glue carries one pointer; the state record gains explicit initialization tracking; runtime/header APIs gain additive entry points; and the drop callback must be registered consistently for the lifetime of the slot. These are preferable to scattering lifetime logic at every codegen site. The recommendation does not itself settle State teardown or custom-Drop reentrancy semantics (see OPEN questions).

## Q3. When is the drop function called?

### Old/new ordering

`STATE_MODEL.md` §3.2 says `set(v)` moves `v` into the slot and drops the previous value, but does not specify the relative order of those two events. **OPEN:** Must the old value's destructor run before the new value is written, or may the implementation first move the old value elsewhere and then drop it after the new value is installed?

**Implementation recommendation, pending that decision:** evaluate/materialize the incoming owned `v` first; while the runtime still owns the old slot value, drop only the old slot value; then copy/move the already-owned new representation into the slot and mark it initialized. The callback must never be applied to the incoming value. This avoids overwriting old bytes before their destructor can see them and does not drop the new value before installation. Treat this as a proposed lowering, not as a normative order until the open question is resolved.

### Fresh/uninitialized slot

No drop runs when there is no previous initialized `T`. The first generated state initializer is not an overwrite. The runtime's existing `fresh` bit is insufficient for this purpose: `nx_ui_state_is_fresh` clears it before the initializer's `nx_ui_state_write`. The drop path therefore needs a distinct `initialized` bit. A successful initial/raw write sets that bit; a drop-aware set calls the old dropper only when it was already true.

### Equal or same-value write

The old value is dropped on every successful overwrite of an initialized drop-bearing slot, even when the old and new values compare equal. There is no equality check or no-op path (`STATE_MODEL.md` §§3.2–3.3); no `Eq` bound is introduced. For an owned type, “same value” here means equal contents in a distinct incoming owned value, not two live owners of one allocation.

### `with`

`with` is an immutable shared borrow and does not reassign or drop the slot value. A `set` attempted on the same slot while `with` is active remains a runtime contract violation. The drop-aware write must run the existing `with_depth`/`updating` checks **before** calling any destructor, so a rejected write cannot drop the borrowed value.

## Q4. How should the runtime know the type?

For the recommended Option A, it should know the one operation needed to destroy the slot's payload, not a general type vtable. A candidate additive API shape (names illustrative; no ABI is approved or changed in this design) is:

```c
typedef void (*nx_ui_drop_fn)(void *value);

uint64_t nx_ui_state_slot_with_drop(uint64_t ctx, uint64_t ordinal,
                                    size_t size, nx_ui_drop_fn drop_fn);
void nx_ui_state_write_drop(uint64_t state, const void *value, size_t size);
```

`nx_ui_state_slot` remains available and represents a slot with no registered drop callback. `nx_ui_state_slot_with_drop` stores a non-null callback for a drop-bearing payload. On an existing `(ctx, ordinal)` record, the runtime should verify the size and registered callback agree with the original registration; a mismatch must fail before using the slot. Generated adapters should be unique to the monomorphized MIR payload type so the callback identity also guards against a same-sized, different-dropper collision.

The slot record would need at least:

- `drop_fn` (nullable, fixed for the slot);
- `initialized` (separate from `fresh`); and
- if the reentrancy policy requires it, a `dropping`/replacement guard while user-defined cleanup runs.

The ordinary `nx_ui_state_write` remains the raw, non-dropping write. It is still needed for the first initializer and for `replace`, whose old ownership is returned to the caller. It must set `initialized = true` after a successful copy. `nx_ui_state_write_drop` is the set-specific operation: after validating handle, size, registration, and reentrancy guards, it drops the old value if initialized, writes the incoming value, and marks the slot initialized. This split prevents adding drop-on-write behavior from double-dropping the old value returned by the existing `UiStateReplace` read-then-write sequence.

For a `needs_drop(T)` slot, codegen registers the callback when it emits `UiStateSlot` and emits `nx_ui_state_write_drop` for `UiStateSet`. For Copy/no-drop types it retains the legacy slot/write path. If a future implementation permits non-Copy but drop-free payloads, their `set` needs move/ownership transfer but no drop callback; they may continue using the raw write once that transfer is proven.

This is additive: do not change the existing `nx_ui_state_slot(ctx, ordinal, size)` or `nx_ui_state_write(state, value, size)` signatures. Existing Copy callers remain source/ABI-compatible. The emitted runtime is currently embedded in generated C, but preserving these signatures also avoids needlessly breaking direct runtime users.

## Q5. What happens to the existing `nx_ui_state_write` ABI?

Today `nx_ui_state_write` checks the handle, access state, size, and active `with` borrow, then `memcpy`s bytes. It performs no drop. The Copy-only guard on `UiStateSet` is what currently prevents a non-Copy owner from being silently byte-copied into a state slot.

**Recommendation:** do not alter that signature or silently change its meaning. Add `nx_ui_state_write_drop` (or an equivalently explicit additive function) for the `UiStateSet` codegen path when `needs_drop(T)` is true. Keep `nx_ui_state_write` for Copy writes, initial state construction, and the current `UiStateReplace` transfer path. Keep `UiStateReplace`'s separate enum gate and read-then-raw-write ownership behavior. This avoids breaking existing callers and makes the “drop old” action explicit at the only operation that requires it.

No MIR op shape change is needed by this design: `UiStateSet` already carries the state handle and value operand, and codegen can recover the payload type. Whether the `State<T>` value operand is always emitted as a move with correct source cleanup suppression must still be verified by the implementation tests; see Q6 and the open questions.

## Q6. Soundness concerns

| Concern | Required protection in the recommended design | Status / caveat |
|---|---|---|
| 1. Old value dropped once on set and then again at slot/instance teardown | The slot's `initialized` state is cleared before dropping the old value and restored only after the new value is installed. A later teardown drops only the current initialized value, once, then clears the bit. The overwritten value is no longer slot-owned after the set transition. | The current C UI arena has no instance/slot teardown path and retains records for process lifetime. `STATE_MODEL.md` §2.1 nevertheless specifies destruction at instance teardown. The exact teardown boundary/order and whether 9B.1e implements it are OPEN; do not claim leak-free State lifetime from overwrite glue alone. |
| 2. Drop on a fresh/uninitialized slot | Use a distinct `initialized` bit, not `fresh`; a first initializer/raw write sets it without dropping. `write_drop` is a no-op with respect to old-value destruction while it is false. | Mechanism is clear; `fresh` is already consumed before the initializer write. |
| 3. Wrong drop function for a slot | Bind the callback once when the slot is created from the payload's monomorphized MIR type; check callback identity and size when the same slot key is reacquired; do not accept a different registered callback. Codegen chooses it from `needs_drop(T)`, not from an unrelated source-level name or nominal Copy flag. | Exact callback identity is reliable only if generated adapters are unique per type and live as long as the slot. A same-sized non-drop type has no dropper to mismatch; general type identity beyond drop glue is not addressed here. |
| 4. New value dropped before it is stored | The runtime callback is invoked on the old slot bytes only. After it returns, the already-materialized incoming representation is copied into the slot; the new value is not passed to `drop_fn`. MIR's `Move`/local cleanup behavior must leave the slot as the sole owner after the call. | The current set codegen path is Copy-only. The lowerer tracks moves and cleanup, but the implementation must add non-Copy State-set regressions proving a moved source is not later dropped as a second owner. |
| 5. `set` reentered from a `with` closure | The drop-aware path checks `with_depth` and `updating` before calling `drop_fn`, preserving today's runtime rejection behavior. A rejected set must not increment a destructor counter. `with` itself never causes a drop. | This is already specified by `STATE_MODEL.md` §3 and enforced by the current write guard. |
| 6. A custom destructor reenters the same slot while `set` is dropping its old value | A runtime “drop in progress” guard is a plausible way to prevent reads/writes from observing or replacing the slot while its old value is being destroyed. Other slots need not be conflated with the same-slot guard. | **OPEN:** `STATE_MODEL.md` specifies same-slot reentrancy during `with`/`update`, but not access initiated by a payload's `Drop`. Decide whether that access panics/aborts or has another permitted behavior before implementing a callback that can execute user code. Do not infer a language rule here. |

The raw `replace` path is a special ownership transfer, not an overwrite that should use `write_drop`: it reads old `T` into a distinct result and raw-writes the new `T`. Applying the slot dropper to that write would destroy the result value and double-drop it later.

## Q7. Required tests for 9B.1e-impl (not added here)

Use both generated-C State tests and a small runtime-level ABI test if needed. `String`/`Vec` deallocation alone is not a deterministic counter, so a test-only type whose `Drop` increments an observable counter (or an equivalent audited test hook) should accompany sanitizer checks. Do not use a same-slot State write from `Drop` to implement the counter; that would conflate the reentrancy question with the basic overwrite test.

1. **`State<String>` overwrite:** initialize with one owned string, `set` a different string, verify the old value is destroyed once and the new string remains usable.
2. **`State<Vec<I32>>` overwrite:** verify the displaced buffer is released once; run under ASan/UBSan for double-free/use-after-free. Include a tracked wrapper if a deterministic destructor count is required.
3. **Struct with an owned String field:** overwrite `State<MyStruct>` and verify the struct's custom counter (if present) and its String field cleanup each occur once.
4. **Copy control:** `State<I32>` set remains correct and a Drop counter remains zero.
5. **Fresh initialization:** create a fresh slot and perform its first initializer write; no drop is called on zeroed/uninitialized bytes. A runtime-level test can exercise `write_drop` against an uninitialized record directly.
6. **Equal-content set:** set an equal-content but independently owned value; the old destructor still runs once and the new value becomes current. No equality-based shortcut is allowed.
7. **Repeated overwrites:** after N successful `set`s on an initialized drop-bearing slot, exactly N old values have been dropped; each displaced allocation is released once, and the current value has not yet been counted as displaced.
8. **Incoming owner transfer:** a non-Copy temporary/local moved into State is not dropped at the source's later lexical cleanup; its resources remain owned by the slot until the next overwrite (or the separately specified teardown).
9. **Replace regression:** `replace` still returns the old owner and does not run the slot dropper for it; cleanup of that returned owner follows normal Core local-drop rules. This catches accidental drop-on-all-writes behavior.
10. **With/reentrancy:** `with` alone does not increment the count; same-slot `set` inside `with` is rejected before any drop callback runs.
11. **Registration mismatch:** a reused `(ctx, ordinal)` with a different size or drop callback fails before either callback runs; a same-size/different-drop-type case is especially important.
12. **Enum boundary:** non-Copy enum/Option/Result State payloads remain rejected by the existing E0920 gate; no new drop-helper path bypasses it.
13. **Exactly-once lifecycle:** when a runtime teardown API is available, assert one final drop for the current slot value and no second drop for values already displaced. Until then, keep leak detection limitations explicit; current arena retention means overwrite tests alone do not prove teardown correctness.

Run the protected State test filter and the full workspace suite. Use ASan/UBSan for invalid ownership; LSan results are not meaningful while the UI arena intentionally retains allocations. Do not remove or weaken existing Copy/enum guards as a substitute for these tests.

## Q8. Handoff implications for 9B.1f and 9B.1g

### `get_clone` / 9B.1f

The chosen single drop callback is not Clone glue. `get_clone` needs a separate, type-correct deep-clone operation that returns a new owner; it must not byte-copy a non-Copy value. The existing per-type drop helper can later clean up the returned clone under normal local ownership, but it does not produce the clone. A future vtable could carry a clone function if a separately approved design finds that useful; this design does not add one or require a vtable now.

### Non-Copy `update` / 9B.1g

A whole-slot drop callback can destroy the displaced value for `set`, but it does not define Core assignment/partial-move cleanup inside `update(|v| ...)`. Reassigning `*v` may require Core reassignment semantics to drop the old pointee and prevent later cleanup from dropping it again. Exclusive-borrow guards and panic behavior also remain relevant. 9B.1g needs its own design; this document does not authorize non-Copy update.

## Open questions that gate implementation

1. **Set drop order:** Does the language require dropping the previous slot value before the new value is installed, or is another ordering permitted? `STATE_MODEL.md` §3.2 states both effects but not their order. Resolve in the normative State contract and add an ordering regression before treating the recommendation in Q3 as binding.
2. **State destruction:** What exact runtime event destroys an owner slot, in what component/reverse-drop order, and is teardown part of 9B.1e? §2.1 requires destruction; current `nxr_ui` has no teardown. Resolve the runtime lifecycle contract and test harness before claiming complete ownership soundness.
3. **Drop-time reentrancy:** What happens if user `Drop` code accesses the same State while its previous payload is being destroyed? Current State rules cover `with`/`update`, not this case. Resolve the allowed behavior; then decide whether the runtime needs a `dropping` guard.
4. **Type-classification audit:** Resolve the `Mutex<T>` `needs_drop`/allocated-header discrepancy in Q1 and explicitly bound other resource-owning or interior-mutability types. Do not use this to resolve OQ-UI-18 implicitly.
5. **Incoming move proof:** Verify that every allowed non-Copy `UiStateSet` operand transfers ownership into the slot and suppresses source cleanup. Current codegen is Copy-only and renders `Copy`/`Move` places as C expressions; the new implementation must prove ownership through MIR/codegen tests, not infer it from the memcpy.
6. **Runtime mirror scope:** The 9B.1d report notes that `runtime/nexa-ui/src/lib.rs` has a different API/bounds and was not updated. Decide explicitly whether the next implementation is generated-C-only or must also mirror semantics there; do not assume parity.

## Non-goals and invariants for the implementation session

- Keep `get` permanently Copy-only; no get-clone implementation is included.
- Keep `update` Copy-only pending 9B.1g's separate Core reassignment design.
- Keep the E0920 non-Copy enum/Option/Result gate.
- Do not change parser, sema, HIR lowering, or resolve OQ-UI-18/OQ-UI-16 as part of this capability.
- Do not change the existing `nx_ui_state_write` signature or let `replace` accidentally call a drop-on-write path.
- Do not claim State teardown, leak-freedom, or support for unreviewed resource-owning payloads merely because overwrite drops work.
