# Phase 09 9B.1h-fix — Interior-Mutable State Payloads

## 1. Executive summary

Part A adds a recursive C-codegen State payload gate and preserves builtin nominal identity and generic arguments in MIR. It closes the demonstrated `RefCell<I32>` hole and rejects existing sharing handles conservatively. Part B records the OQ-UI-18 rejection decision in STATE_MODEL and the known limitations. The original 9B.1h report is preserved unchanged as historical evidence; this separate report avoids rewriting its blocked-at-the-time findings.

## 2. Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS** — the identified source-available primitives and sharing handles are rejected, and OQ-UI-18 is resolved. Enforcement is a known-builtin/structural policy, not a universal proof about unknown opaque or foreign behavior; absent and unimportable primitives are not source-tested.

## 3. Toolchain and baseline

The specified wheels were downloaded/provisioned and extracted; `rustc 1.97.0 (2d8144b78 2026-07-07)`, `cargo 1.97.0 (c980f4866 2026-06-30)`. Starting `cargo build --offline -p nexa` passed and `cargo test --workspace --lib --tests` passed **702/0**, 63 suites. The prerequisite report exists. Existing unused `W1002` warning persists.

## 4. Enumeration and pre-fix findings

| Type | sema/MIR representation | Pre-fix State behavior | Current evidence |
|---|---|---|---|
| `Mutex<T>` | `DEF_MUTEX` 7; `MirTy::Mutex` | E0920 from a separate recursive 9B.1e slot policy, not the enum or Copy gate | slot plus each operation tested |
| `RefCell<T>` | `DEF_REF_CELL` 25; nominal `MirTy::Adt` | passed C emission for state slot (9B.1h report §4) | slot plus each operation tested |
| `LocalCell<T>` | `DEF_LOCAL_CELL` 26 registered in builtin defs, nominal ADT if lowered | no specific gate; source import `std::sync::LocalCell` currently fails E0104/E0101, so cannot establish an executable source case without frozen frontend changes | predicate covers builtin DefId; not source-tested |
| `Shared<T>` | `DEF_SHARED` 4; `MirTy::Shared` | not rejected solely for Shared; old walk only searched its contents for Mutex | slot plus each operation tested |
| `LocalShared<T>` | `DEF_LOCAL_SHARED` 5; nominal ADT | no dedicated rejection; not independently probed before fix | slot plus each operation tested |
| `Weak<T>` | `DEF_WEAK` 6; nominal ADT | no dedicated rejection; not independently probed before fix | slot plus each operation tested |
| `Cell`, `RwLock`, `UnsafeCell`, `AtomicI32` and other atomics | no such builtin nominal types found in sema | not applicable; not testable as builtins | future implementations require explicit classification before claiming enforcement |

`Shared`, `LocalShared`, and `Weak` are sharing/aliasing handles, not themselves equivalent to cells; rejecting all of them, including `Shared<I32>`, is a deliberate conservative policy requested for State. Numeric `MirTyId` values are arena-local, not stable type identifiers. Atomics appear in the design/specification, not the current builtin registry. Arbitrary future primitives and foreign/opaque mutation behavior cannot be proven sound by a finite builtin list; classification must be extended as the language grows.

## 5. Gate and tests

- `AdtDef` retains original `DefId` and monomorphized generic arguments in MIR, so the backend identifies builtin cells and opaque sharing handles by identity rather than a spoofable name and can traverse generic arguments even when fields are opaque or absent. No parser, sema, or HIR changes.
- `state_payload_contains_interior_mutability` follows ADT fields, variants and type arguments, arrays, vectors, boxes, tuples, ranges, futures and closure environments with a recursion guard. It treats Mutex, Shared, builtin RefCell/LocalCell, LocalShared and Weak as rejected. Existing enum checks and Copy guards are unchanged.
- The check runs for `UiStateSlot` and get/get_clone/set/replace/with/update; operation checks matter for functions receiving an existing `State<T>` rather than declaring a slot. A final retained-MIR-State-handle scan also catches unused State-typed signatures. It reports E0920 once per distinct rejected payload type per compilation: `interior-mutable type cannot be a State payload; mutation would bypass state tracking (OQ-UI-18); T = ...`.
- `state_interior_gate.rs`: eight tests cover five source-available types across six operations (including get), slot rejection, nested Vec/ADT/Option/tuple/array and opaque HashMap generic arguments, State parameters without local slots, unused handle signatures, diagnostic deduplication, and a user-defined `RefCell` name that must not be mistaken for the builtin. LocalCell and absent requested types are not claimed as tested through source.
- Existing `state_enum_gate` and `get_clone_wiring` suites pass; two Mutex assertions were updated only for the new diagnostic wording. Existing runtime tests cover allowed Copy and String/Vec/struct operations; existing tests retain Option/UserEnum rejection and get/update Copy boundaries. Full suite after changes: **710 passed / 0 failed**, 64 suites. V-01 native end-to-end and semantic tests passed individually. `cargo build --offline -p nexa` passed.
- Limits: unsafe/foreign or newly introduced mutation primitives cannot automatically be discovered from opaque semantics; generic arguments are conservatively traversed even when phantom. Diagnosing once per payload type may suppress additional locations of the same type.

## 6. Resolution

`STATE_MODEL.md` §2.2 now normatively prohibits interior-mutable State payloads and conservatively rejects `Shared`, `LocalShared`, and `Weak`. §19 resolves OQ-UI-18: unmediated interior mutation can bypass State writes, future dependency tracking, and scheduling; universally intercepting mutation would require a substantial design. `get_clone` is correctly described as a read, not a write. Revisit on tracked/change-detection support or a concrete demand such as `State<Mutex<T>>`. The current E0920 enforcement boundary, absent builtins, inaccessible LocalCell, and opaque/foreign limitations are explicit in the model and `KNOWN_LIMITATIONS.md`.

Commits: `53e1fd0` added the predicate, MIR metadata, regressions and this report; `72702b3` added the retained State-handle backstop and its test; the final documentation commit updates STATE_MODEL, KNOWN_LIMITATIONS and this report (its own hash is available from `git log`). The requested separate code and test commits were combined so the first code commit itself includes tests and the required report section. The additional backstop closes the unused-handle-signature case. No other OQ was resolved.

## 7. Out of scope and handoff

No non-Copy update, handler invocation, slot teardown, other OQ resolution, or Core debt fix. 9B.1g remains blocked on Core/MIR reassignment. 9B.2 was not started; OQ-UI-16 still needs an ADR for erased escaping closures and handler dispatch. Re-provision toolchain and verify state by file content in a fresh session.
