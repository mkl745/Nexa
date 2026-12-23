# Core Ownership and Memory-Safety Debt Plan

- **Status:** Proposed plan; design only. No fix or test was added by Phase 10.5a.
- **Date:** 2026-12-19
- **Owner:** Compiler Core (sema / HIR / MIR / verifier / C backend) with UI runtime owners for event ABI.
- **Related:** `reports/PHASE_10_REPORT.md` §§15, 17, 20; `reports/PROJECT_AUDIT.md` §4.4; `docs/release/KNOWN_LIMITATIONS.md`; `docs/compiler/OWNERSHIP_IMPLEMENTATION.md`; ADR-0004; ADR-0034.
- **Purpose:** Order the inherited ownership debts and specify the minimum architectural and verification gates before removing their current safety fences.

> This plan is not an implementation authorization and does not lift the front-end freeze. In particular, any sema/HIR/MIR ownership change needs explicit approval for the affected frozen stages. Phase 10.5a produced documentation only.

## 1. Decision in brief

Resolve the memory-safety and leak defects before enabling semantic editing or agent write operations. The fixes share an ownership-flow problem and must be designed across stages; they are not local C-emitter suppressions.

1. **Enum match ownership:** fix the non-Copy borrowed-match double-free and owned wildcard/partial-match leaks, including builtin `Option<T>` and `Result<T, E>`.
2. **Owned event transfer:** make a drop-needing event passed to a generated closure have one clear owner on successful dispatch, stale dispatch, and every closure exit.
3. **One-shot UI closure cleanup:** give owned captures in State initializer/`with`/`update` closures one cleanup owner, including when a slot is already initialized and the initializer body is skipped.
4. **10.5e / P1.1 — Partial moves and remainder cleanup:** track moved projections and conditionally destroy only the still-owned parts of an aggregate.
5. **10.5f / P1.2 — Owned reassignment:** destroy an initialized old value before writing a replacement through a mutable reference or supported projection; retain guards until that behavior is proven.
6. **Feature gaps after safety, in separate sessions:** **Phase 10.5g / P2 — ordinary `.clone()`** for the bounded owned shapes listed in §2 (String, Vec, structs, tuples, and arrays). Defer the remaining **State API constraints** to the next session. Do not bundle the two items or treat either as solved by the safety work.

The enum and successful owned-event defects are the highest-risk inherited items in the Phase 10 handoff. The State one-shot closure issue is an additional code-path finding from this design trace: it has not been validated as a new sanitizer reproduction, but owned `move` captures are accepted and the currently inspected path has no post-call cleanup. Close this with the event/closure ownership work before write capabilities. Partial-move and reassignment work follows because it requires reliable path-level move state. These fixes share an ownership-flow problem and are not local C-emitter suppressions. The native Android pixel renderer is an independent workstream; it does not gate read-only Phase 11 surfaces and is not a prerequisite for Core ownership work.

## 2. Evidence-backed debt inventory

| Priority | Debt | Current mechanism and evidence | Existing fence / limitation |
|---|---|---|---|
| **P0.1** | Non-Copy enum match double-free; owned wildcard/partial-match leaks | `lower_match` strips `Ref`/`MutRef` from the scrutinee before binding. Pattern lowering binds projected fields with move-like reads; `read_place` marks a source moved only when the place is a whole local. MIR verification tracks initialization per local, not projected paths. C drop glue then has no path-level ownership state. `PHASE_09_9B1D_CLEANUP_REPORT.md` and `PHASE_09_9B1D_OPTION_RESULT_PROBE.md` record ASan reproductions for borrowed `Option<String>` / `Result<String, I32>` shapes and LSan leaks for owned wildcard/partial matches. | State-operation enum gates are not a general match fix. A codegen workaround for user enums does not cover the builtin `Option`/`Result` repros. Keep all applicable gates until the full match matrix passes. |
| **P0.2** | Owned event temporary leak on generated closure dispatch | `Handler::call` selects `nx_ui_handler_call_with_drop` for a drop-needing event. In `nxui_handler_call_impl`, the drop callback is used for a stale handle, but not after a successful callback. The erased adapter passes the event value into the generated closure function; `lower_closure_body` does not currently add owned closure parameters to its scope cleanup. `PHASE_09_9B2_IMPL_B_REPORT.md` records an ASan leak from the successful generated-closure path. | Handler environment retention/drop is a separate path and has passing coverage; it does not prove event-value cleanup. Keep the leak finding open until successful and stale paths each have exactly one owner/drop. |
| **P0.3** | Consumed one-shot UI closure environments are not visibly cleaned up | `lower_ui_operand` materializes each UI argument with `alloc_temp` and then `read_place`; a non-Copy closure becomes a moved operand, but this temporary is not registered in a scope frame. `UiStateSlot` calls the initializer only when fresh, while `UiStateWith`/`UiStateUpdate` invoke their adapters inline. Their codegen uses the closure environment by address and emits no closure-environment drop after the call (including the not-fresh initializer path). `STATE_MODEL.md` §3.2 permits captured values, and `state_noncopy_runtime.rs::with_captures_and_owned_result_are_sanitized` exercises a moved `String` capture; however, that harness explicitly disables leak detection because UI arenas are process-lifetime allocations. This is a code-path ownership finding, not a newly observed LSan result. | Reproduce with a focused generated-C test that isolates the closure capture from process-lifetime UI arena allocations; add exact-drop counters and run LSan. Keep the current behavior/gates unchanged until one-shot closure success, skipped initialization, whole captured-value moves, and normal/early-return behavior have one cleanup owner. Panic/abort cleanup is exempt per `MEMORY_MODEL.md` §4. Do not confuse this with `Handler::new`/hook registration, where the runtime intentionally assumes persistent ownership of the copied closure environment and holds a registered drop callback. |
| **P1.1** | Partial moves leave aggregate drop state inaccurate | The MIR `FlowState` has `InitState` per local. `step_operand` marks a move only for a whole local; `step_write_place` updates initialization only for a whole-local write. A moved field can therefore coexist with a root drop flag that still says the full aggregate is initialized. `PHASE_09_9B1E_IMPL_A_REPORT.md` §4.6 records a `Holder { name: String }` partial-move double-free. | Codegen rejects projected partial-move operands to `State::set/replace` with E0920. That narrow guard does not solve ordinary partial moves or establish a complete drop-flag model. |
| **P1.2** | Reassignment through a mutable reference overwrites an owned value | Sema accepts the `*mut String = String::from(...)` shape. MIR lowers a projected/deref assignment without an old-pointee drop; ordinary `HirExprKind::Assign` currently inserts the old-value drop only for an already-initialized whole local. `PHASE_09_9B1F_IMPL_B_REPORT.md` §12 records the probe and why removing the non-Copy `State::update` guard alone is unsound. | `State::update` remains Copy-only. Direct-local assignment and projected/deref reassignment are not the same case; do not claim every direct local reassignment is defective or universally fixed. |
| **P2 / 10.5g** | Ordinary `.clone()` is not wired for owned values | Sema recognizes several Clone-capable shapes, but MIR lowers ordinary `.clone()` only for `Shared` and the UI `Handler` special case; `String`, `Vec`, and ordinary derived structs reach E0801. Phase 10.5g is limited to ordinary `.clone()` for owned `String`, supported `Vec<T>`, structs, tuples, and arrays whose child types have existing sound clone glue. | Reuse the existing field-wise `nx_clone_<MirTyId>` glue; do not add custom-`impl Clone` dispatch or alter `State::get_clone`/OPEN-CLONE-1. Non-Copy enums, Box, Mutex, LockGuard, closures, and other unsupported glue shapes remain gated. Shared/Handler retain their existing special clone behavior. `State::get_clone` has generated deep-clone glue for a bounded set of payloads, but that does not implement ordinary `.clone()`; sema's existing bound/method behavior is unchanged. |
| **P2 / next session** | State API support is intentionally non-universal | `get` is Copy-only; `update` is Copy-only; non-Copy `set`/`replace`/`with` and `get_clone` work only for documented non-enum shapes. The codegen retains E0920 checks for enum/interior-mutability/partial-move cases. This work is deferred until after Phase 10.5g. | Keep each gate until the corresponding operation has independent ownership and sanitizer coverage. The non-Copy `State::update`/9B.1g restriction and the State enum/interior-mutability gates remain unchanged. A successful `String`/`Vec`/struct test is not a proof for all `T`. |
| **Separate** | Pending Nexa-level futures, `Handler::new_async`, node-holding `take` shapes, E0412 enforced in codegen | These are separately documented runtime/profile or feature-boundary items in `KNOWN_LIMITATIONS.md` and the Phase 9 reports. | Do not bundle them into the memory-safety fixes or use this plan to imply they are resolved. |

## 3. Required shared ownership model

The implementation must make ownership explicit from the typed pattern through emitted cleanup. At minimum, the design must distinguish:

- **Owned/consuming binding** — transfers the selected value out of its source path and makes the binding its unique owner.
- **Shared-borrow binding** — observes a non-Copy payload without creating another owner; its origin remains tied to the scrutinee.
- **Mutable-borrow binding** — exclusive access through the scrutinee's mutable origin, subject to the existing borrow rules.
- **Copy binding** — duplicates only a MIR/sema `Copy` payload.

### 3.1 Sema and HIR

- Preserve the scrutinee's original ownership/reference mode and origin through `check_match`; do not make the decision using only an auto-dereferenced type.
- Record the recursive binding mode for nested tuple, struct, and enum patterns. HIR patterns currently carry binding local and mutability but not this ownership mode; add an explicit mode or an equivalent typed representation when implementation is authorized.
- Keep inferred borrowed bindings distinct from explicit owned annotations. The 9B.1d report shows that the two cases currently become identical in HIR, so MIR must not guess based on spans or syntax shape.
- Make the mode visible to ordinary call argument coercion, field storage, return-borrow checks, and nested patterns. Invalid transfer from a borrowed payload must be rejected, not merely made leak-free by codegen.

### 3.2 MIR and verifier

- Model initialization/moves by a **move path** (root local plus projections), not only by root local. A move of one field must not mark unrelated siblings moved; a drop must not revisit a moved field.
- Track active enum variant and the remaining initialized fields at each branch. Define the join behavior for branches and conservative overlap for dynamic indices/dereferences; unsupported shapes must be rejected until their move-path state is sound.
- Make assignment to a path reinitialize that path and update the drop state. A whole-value reinitialization may restore the aggregate only when all required subpaths are valid.
- Teach the MIR verifier to validate projected use-after-move, projected reinitialization, conditional drop, and branch joins using the same place semantics as lowering. A local-only verifier must not be treated as an ownership proof.
- Preserve explicit cleanup actions in MIR. Codegen should consume those actions and flags rather than infer semantic ownership from a C struct copy.

### 3.3 Match guards and drop order

- Pattern tests and guards must not irreversibly move payloads before a guarded arm is accepted. Evaluate guard-visible values as borrows (or an equivalent non-consuming view), then commit owned bindings only on the success edge.
- On guard failure, drop only arm-local temporaries and preserve the original owned scrutinee for the next arm. On a selected owned arm, transfer bound paths and drop every unbound remainder exactly once.
- For borrowed matches, never drop the borrowed payload through the binding. For an owned wildcard, explicitly destroy the unmatched payload when the owning scrutinee leaves scope.

### 3.4 Assignment and event ownership

- Evaluate assignment RHS exactly once in language order. Before overwriting an initialized owned target, destroy its previous value exactly once, then install the new owner and update its path flags. This includes the confirmed `*mut T` / State-update shape; define any narrower unsupported projection boundary explicitly.
- For a successful `Handler::call`, define the event's ownership transfer into the closure parameter. The generated closure body must clean up an unused owned parameter or transfer it onward if moved. The runtime's stale-handle path retains its responsibility to drop the event because the closure is not called. Do not add a second success-path runtime drop while the callee also owns the value.
- Keep handler closure-environment cleanup distinct from event-parameter cleanup; they have separate lifetimes and independent drop callbacks.
- Treat `UiStateSlot` initializer and `State::with`/`State::update` closures as **one-shot owned values**. After execution their moved capture environment must be dropped exactly once; if a State slot already exists and the initializer is skipped, its uninvoked closure environment must still be dropped. This differs from `Handler::new` and hook registration, where the runtime intentionally retains a closure environment and its drop callback.

## 4. Implementation order and stop conditions

| Step | Work | Exit gate |
|---|---|---|
| **0 — authorize and baseline** | Obtain explicit approval for any frozen sema/HIR/MIR edits; record the exact allowed files. Reconfirm the dirty/clean baseline by content, capture current test results, and retain the existing E0920 gates. | No source edit begins without the relevant freeze authorization and a recorded baseline. |
| **1 — enum pattern ownership** | Carry explicit ownership/origin through sema/HIR; lower borrowed payloads as borrows; lower owned remainder/partial cleanup and guarded-arm cleanup; extend verifier move paths. | Borrowed and owned semantics are distinct in MIR; the enum matrix below passes ASan/UBSan/LSan; unsupported shapes remain diagnosed. |
| **2 — event value transfer** | Give the event one owner through the temporary, erased adapter, and closure parameter; generate parameter cleanup/transfer on all normal closure exits. | Successful ignored/observed/consumed event cases are leak-free; stale/rejected dispatch drops once; no double-free when the closure moves the event onward. |
| **3 — one-shot UI closure cleanup** | Register/drop owned closure environments consumed by `UiStateSlot`, `State::with`, and `State::update`; cover invoked and skipped initialization, captures moved within the body, and normal and early returns only; panic/abort exempt per `MEMORY_MODEL.md` §4. | Focused generated-C tests with exact-drop counters and LSan prove one release for each one-shot capture and no drop for persistent Handler/hook captures before their runtime owner releases them. |
| **4 — partial move and reassignment** | Complete move-path and drop-flag dataflow; handle field moves, reinitialization, old-value destruction, branch joins, and dynamic-index boundaries. | The aggregate and reassignment matrix passes sanitizers and verifier negatives; `State::update` remains fenced until then. |
| **5 — feature gates as separate decisions** | Revisit `.clone()`, `get_clone` bounds, State API shapes, and the remaining non-Copy State gates against explicit contracts. | Remove or narrow a gate only for a tested, documented type family; do not infer universal support from a single aggregate shape. |

Steps 1–4 may share implementation primitives, but each debt keeps its own evidence and exit decision. A passing compiler test alone does not close a C ownership bug; a passing sanitizer sample alone does not establish general soundness.

## 5. Required regression and verification matrix

| Area | Positive cases | Negative / lifecycle cases |
|---|---|---|
| Enum match | Borrowed inferred binding observes `Option<String>` and `Result<String, I32>`; owned consuming match; nested enum/tuple/struct payloads; Copy payloads | Explicit owned binding from a borrow is rejected; moving/returning/storing a borrowed payload is rejected; owned wildcard and partial pattern drop remainders; guarded-arm failure preserves scrutinee; nested paths drop once |
| Partial moves | Move one field, use an unrelated field, drop remaining fields; reinitialize a moved path; whole-value replacement | Reuse a moved path is rejected; branch joins do not overstate initialization; unsupported dynamic/index projections fail closed; no container drop after a field was already moved |
| Reassignment | Replace an owned local and a `*mut String`; assign a supported field path; verify the new value remains usable | Old target is destroyed exactly once; a moved/uninitialized target is not double-dropped; `State::update` is still rejected for non-Copy payload until the same behavior is proven |
| Event dispatch | Handler receives Copy and drop-needing event; closure ignores, reads, moves, or forwards event | Successful dispatch has no leak; stale/rejected handle drops the event once; moved event is not also dropped by the caller; closure environment drops independently |
| One-shot UI closures | State initializer, `with`, and `update` with no capture, borrowed capture, and moved drop-needing capture; initialized and fresh slots; normal and early returns only; panic/abort exempt per `MEMORY_MODEL.md` §4 | Invoked and skipped initializer paths drop owned captures exactly once; capture moved into a result/state/other owner is not double-dropped; no leak on normal and early returns only; panic/abort exempt per `MEMORY_MODEL.md` §4; persistent Handler/hook environment remains runtime-owned. |
| State / Clone fences | Existing Copy `get`/`update`; documented non-Copy `set`/`replace`/`with`/`get_clone` shapes | E0920 remains for enum, partial-move, interior-mutability, and unsupported clone shapes until their own tests pass; ordinary `.clone()` E0801 remains truthful until wired |

For all ownership-positive C backend cases, compile the generated program with ASan and UBSan and run with leak detection enabled where the test does not intentionally retain a process-lifetime UI arena. Verify exact drops with observable counters as well as sanitizer output. Run the targeted compiler suites and the complete workspace suite on the approved implementation branch; record skipped environments and doctest/toolchain limitations explicitly. These are future implementation gates, not test results from this design report.

## 6. Phase ordering and non-goals

- Phase 10 report §20 recommends the enum double-free and owned-event leak first, then partial-move/reassignment, before **Phase 11 semantic editing and agent writes**. The read-only portions of Phase 11 are independent and may proceed elsewhere; this task does not start them.
- The native Android pixel renderer is an independent parallel workstream. It is necessary for MVP 4 pixel verification and UI-fidelity claims, not a prerequisite for read-only Phase 11.
- This plan does not implement any Core fix, lift a freeze, remove a diagnostic, change a runtime ABI, resolve pending-future or async-handler gaps, or claim Nexa has a general-purpose sound ownership checker.
- It does not make source-level `.clone()` work. That is a separate feature gap, and supported `State::get_clone` is not a substitute.

## 7. Open items for the implementation design review

1. Confirm the exact approved frozen-stage surface and the sequencing needed to preserve the existing borrow/move diagnostics.
2. Specify move-path overlap and conservative behavior for dynamic indices, dereferences, and custom `Drop` before accepting projected-move cases.
3. Confirm the closure-event ABI's successful-transfer invariant with an end-to-end generated-C test; keep stale-handle cleanup as a distinct path.
4. Add a focused reproducer for moved captures in `UiStateSlot`/`State::with`/`State::update`; existing UI sanitizer harnesses disable LSan for process-lifetime arenas, so isolate closure ownership rather than relaxing that suppression globally.
5. Define what sanitizer configuration is used for tests involving the process-lifetime UI arena so test suppressions cannot hide an event or enum leak.

## 8. Acceptance state

**Proposed; implementation not started.** This plan prioritizes the inherited work and gives it explicit architecture and verification gates. It does not close any item in `KNOWN_LIMITATIONS.md` and does not authorize Phase 11 writes.
