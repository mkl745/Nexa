# Nexa Phase 09 9B.1f-impl-b Report — get_clone Wiring

## 1. Executive Summary

Implemented and committed the complete requested get_clone wiring. `State::get_clone` now lowers to a typed `UiStateGetClone` MIR op; Copy payloads use the existing read/copy path, and supported owned non-Copy payloads use the impl-a `nx_clone_<MirTyId>` deep-clone glue with a non-dropped staging alias. Added 16 focused tests covering Copy fixes, deep independence, ASan/UBSan lifetimes, payload gates, reentrancy, A3 behavior, MIR shape, and hook-body execution. Final workspace result is **702 passed / 0 failed** (686 baseline + 16 new), with both V-01 tests passing.

OPEN-CLONE-1 is resolved using the brief's **A3 documented limitation**: structs clone field-wise and user-written `impl Clone` is not honored. Ordinary `.clone()`, non-Copy `get`/`update`, slot teardown, Core enum/partial-move fixes, and OQ-UI-18/OQ-UI-16 remain untouched. A read-only probe found that sound general 9B.1g non-Copy update is blocked on Core/MIR reassignment cleanup, not on a sema diagnostic.

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: passed before changes and again after implementation.
- `cargo test --workspace --lib --tests`: baseline **686 passed / 0 failed** across 62 test-result summaries; final **702 passed / 0 failed** across 63 summaries.
- Baseline verified (686/0): **yes**.
- Formatting: the new `get_clone_wiring.rs` test file is rustfmt-clean. Existing repository-wide rustfmt drift in legacy emitter/frontend regions was not rewritten.

## 4. Part A — OPEN-CLONE-1 Resolution

- Option chosen: **A3 — accept and document field-wise clone for structs**.
- Rationale: the current session brief explicitly permits A3 as the practical resolution. Codegen receives MIR, and `AdtDef` in `compiler/nexa-mir/src/ir.rs` contains layout, Copy, repr, and Drop information but no derive-Clone or impl-Clone identity; `MirProgram`/`MirFn` likewise expose no reliable trait-impl discriminator. HIR has a user-impl list used by other lowering, but that information is not present in the codegen input, and using it would require a new MIR metadata channel rather than the requested operation alone. This session takes the brief's A3 path instead of expanding that metadata/dispatch design or changing frozen frontend stages. No parser, sema, or HIR change was made.
- If requires frozen-stage changes: **No frozen-stage change was needed for A3. A1/A2 were not selected: the current MIR codegen input lacks the necessary impl identity, and adding a new metadata channel was outside this session's minimal wiring scope.**
- Documented limitation: for every supported struct payload, `State<T>::get_clone` uses the generated field-wise `nx_clone_<MirTyId>` glue. A user-written `impl Clone` is not called and its customized behavior is not honored; this is OPEN-CLONE-1 resolved as a documented limitation, not as full Core `Clone` dispatch. Ordinary `.clone()` remains separately unsupported (E0801), and no existing in-tree caller relies on custom Clone behavior through `get_clone`.
- Supporting evidence: impl-a report §4.8/§10 and direct inspection of `AdtDef`, `MirProgram`, and `MirFn`; the clone predicates and emitter already implement field-wise struct cloning.

## 5. Step 1 — UiStateGetClone MIR op

- Variant fields: `RuntimeOp::UiStateGetClone { slot: MirTyId, dest_type: MirTyId }`, placed next to `UiStateGet` in `compiler/nexa-mir/src/ir.rs`.
- Lowering arm location: `compiler/nexa-mir/src/lower.rs`, `lower_builtin_method`, immediately after the `State::get` arm. `State::get_clone` now emits the new op instead of falling through to `UnsupportedProfile`.
- Type invariants: `slot` is the monomorphized State payload `T`; `dest_type` is the cloned result type; lowering sets both from the method return type, so `dest_type == slot`. The call has one operand, the State handle, and its destination is `dest_type`. The slot's existence and runtime size remain runtime ABI checks.
- Verifier: `compiler/nexa-mir/src/verify.rs` has no per-`RuntimeOp` arms; its `Callee::Runtime(_)` arm explicitly delegates runtime-op type validation to construction/codegen. No verifier change was needed.
- Commit hash: `0aa5bd6` (`feat(mir): add UiStateGetClone RuntimeOp and lowering arm`). A temporary codegen compatibility arm preserved the old E0801 result in that intermediate commit so it remained buildable and the 686/0 baseline stayed green; Step 2 replaces it.

## 6. Step 2 — Codegen

- Copy path: `RuntimeOp::UiStateGetClone` checks the MIR type invariant, preserves the recursive enum/Mutex E0920 gates, and uses the existing `nx_ui_state_read(state, &tmp, sizeof(T))` size-checked memcpy ABI for Copy payloads. The staged value is assigned to the MIR destination; no `nx_clone_<id>` symbol is emitted or called for a Copy-only payload.
- Non-Copy path: for a supported type that needs glue, codegen reads the slot bytes into a C-only `_sc<N>` temporary and calls the existing `nx_clone_<MirTyId>(&_sc<N>, &(dst))`. The clone writes directly into the zero-initialized MIR destination, which becomes the sole owner of the deep copy. Resource-free non-Copy aggregates use the same trivial read/assignment path because no ownership-aliasing glue is needed.
- If new ABI function needed (`nx_ui_state_read_ptr`?): **no**. Inspection found no such function; the existing `nx_ui_state_read` ABI is sufficient, so `runtime/nexa-ui/nxr_ui.{c,h}` is unchanged.
- Temp drop suppression: `_sc<N>` is emitted only as a C block local, never as a MIR local and never registered with `nx_drop_*`. It is a shallow alias of the slot for non-Copy payloads and must not be destroyed. There is no second C result temporary; the clone initializes `dst` directly, avoiding an extra shallow owner.
- Reentrancy interaction: the read calls `nxui_check_access`, which rejects the same slot while `updating` or `dropping` (and the existing `with` rules remain unchanged). Clone glue itself is field-wise allocation/copy code and introduces no user Clone callback under the Part-A A3 resolution.
- Unsupported payloads: if glue is needed but `clone_supported` is false, codegen emits E0920 rather than referencing a missing `nx_clone_<id>` symbol. The protected 9B.1d enum gate is called at the operation and was not modified. Mutex policy remains at `UiStateSlot`; the get_clone arm stops on the same structural predicate without emitting a duplicate diagnostic (the Step-3 regression test locks this down).
- Commit hash: `74d7708` (`feat(codegen-c): emit get_clone for Copy and non-Copy T`). The two impl-a tests that explicitly asserted the old E0801 behavior were updated to the newly required success/emission expectations in this commit so the intermediate tree remains green.

## 7. Step 3 — Tests

New file: `compiler/nexa-codegen-c/tests/get_clone_wiring.rs` (**16 tests**, all pass). The two older impl-a tests revised in Step 2 remain in the suite with their new intended expectations.

- **MIR:** `mir_lowering_emits_typed_ui_state_get_clone` finds the new terminator, checks one State operand, and verifies `slot == dest_type == String`.
- **Copy (previously E0801, now works):** 3 sanitized end-to-end tests cover `I32`, `Bool`, and `F32`; each checks the read path and absence of a get_clone glue call. The updated impl-a Copy emission regression also passes.
- **Non-Copy deep copy:** sanitized component tests cover `String` (two independent clones plus slot replacement), `Vec<I32>` (two clones, element reads after replacement), and an owned struct containing `String` (clone remains valid after replacement). A separate C-level String harness checks `dst.ptr != slot.ptr`, distinct pointers across repeated clones, slot validity after freeing a result, clone validity after `set` drops the old slot value, and current-slot validity after clone destruction.
- **Deep-copy ASan/UBSan:** all component fixtures and the direct C harness compile with `-fsanitize=address,undefined` and run with halt-on-error. UI arena leak checking is disabled because slot teardown remains intentionally unimplemented; the direct harness explicitly drops its owned results and final value and never drops shallow staging aliases.
- **Non-Copy rejections:** 3 tests verify E0920 for `Option<String>`, a user enum with an owned payload, and `Mutex<I32>`. The Mutex test also requires exactly one diagnostic; a small Step-3 emitter refinement avoids reporting the same slot-policy rejection twice.
- **Copy guards unchanged:** one test loops over `String::get` and `String::update`, requiring their existing E0920 Copy diagnostics. The String/Vec/struct get_clone fixtures simultaneously exercise successful non-Copy `set`.
- **Reentrancy:** 2 tests pass — get_clone during active `update` panics with `reentrant ui state access during update`, and the same read/clone sequence from an active drop callback panics with `reentrant ui state access during drop`.
- **OPEN-CLONE-1 (A3):** `custom_impl_clone_uses_documented_field_wise_behavior` defines a custom `impl Clone` returning different data; get_clone observably returns the field-wise values instead, documenting the accepted limitation rather than silently claiming custom dispatch.
- **End-to-end hook:** `get_clone_in_hook_compiles_runs_and_preserves_slot_value` compiles a component with get_clone in `on mount`, runs the component, directly invokes the generated hook thunk in the test harness, and observes `hook-value=hook`. This is explicit test-only thunk invocation, **not** a claim that OQ-UI-16 runtime hook dispatch was implemented.
- **Regression:** full `cargo test --workspace --lib --tests` passed **702/0** across 63 summaries (686 baseline + 16 new). All pre-existing tests pass, with only the two obsolete E0801 assertions intentionally updated for the requested behavior change. `cargo test --workspace --lib --tests v01_toggle` passed both V-01 tests; no V-01 files were touched. A separate CLI probe confirmed ordinary `String.clone()` still fails with E0801.
- **Total new tests:** 16.
- **Total workspace (before → after):** 686 → 702 passed, 0 failed.
- **Commit hash:** `cd51b87` (`test(codegen): get_clone Copy, non-Copy, sanitizer, and reentrancy tests`).

## 8. Step 4 — Documentation

- `docs/runtime/RUNTIME_API.md` updated: **yes** — the operation table now records `UiStateGetClone`, a new clone ABI/ownership subsection documents both paths and staging-drop suppression, and the enum/reentrancy/test boundaries include get_clone.
- `docs/release/KNOWN_LIMITATIONS.md` updated: **yes** — records A3/OPEN-CLONE-1 (field-wise structs; custom impl Clone ignored), ordinary `.clone()` E0801, unsupported payload gates, Core enum/partial-move references, reentrancy, and the continuing no-teardown/no-hook-dispatch boundaries.
- `docs/ui/STATE_MODEL.md` §3 touched: **yes, implementation-status text only**. The normative `get_clone` signature and ownership semantics are unchanged; stale historical status was clarified and a 9B.1f-impl-b implementation update was added.
- `docs/compiler/LOWERING.md` also updated: the existing `nx_clone_<id>` naming row now records its get_clone call site.
- Commit hash: `2351c49` (`docs(runtime): document get_clone ABI and OPEN-CLONE-1 limitation`).

## 9. Spec Corrections Made

- The requested `DROP_GLUE_DESIGN.md` §11 does not exist in the checked-in document; its actual clone handoff is Q8 (`get_clone` / 9B.1f), which was read together with the full document.
- Impl-a's two old regression expectations (`get_clone` on Copy and non-Copy payloads remains E0801) were intentionally revised in Step 2 because this session's requested behavior is precisely to wire both paths. No other pre-existing test expectation was changed.
- A3 is an explicit implementation deviation from the abstract “call Core Clone” wording for user-written impls: field-wise glue is used and the deviation is documented in `KNOWN_LIMITATIONS.md` and the STATE_MODEL implementation note. No normative language was rewritten.
- The first get_clone Mutex implementation produced duplicate slot/operation diagnostics; Step 3 keeps the existing slot policy and suppresses the duplicate without changing the protected enum gate or OQ-UI-18.

## 10. Commits Created

- `dc791b6` — `docs(report): resolve OPEN-CLONE-1 for get_clone wiring` — initial report and mandatory Part-A resolution.
- `0aa5bd6` — `feat(mir): add UiStateGetClone RuntimeOp and lowering arm` — MIR variant, lowering, temporary compatibility arm, and Step-1 report.
- `74d7708` — `feat(codegen-c): emit get_clone for Copy and non-Copy T` — C emission, two obsolete E0801 test expectation updates, and Step-2 report.
- `cd51b87` — `test(codegen): get_clone Copy, non-Copy, sanitizer, and reentrancy tests` — new 16-test wiring suite, Mutex diagnostic deduplication refinement, and test report.
- `2351c49` — `docs(runtime): document get_clone ABI and OPEN-CLONE-1 limitation` — runtime/UI/lowering documentation and documentation report.

## 11. What Was NOT Done

- No non-Copy `update` (9B.1g), non-Copy `get` (which remains permanently Copy-only), slot teardown (9B.4), OQ-UI-18, or OQ-UI-16 implementation was started.
- No Core enum or partial-move bug was fixed; the existing gates and partial-move rejection remain intact.
- Ordinary `.clone()` on String/Vec/structs was not wired and remains E0801. Sema `Clone` bound-checking and all parser/sema/HIR-lowering changes remain frozen and untouched.
- Custom `impl Clone` dispatch was not implemented; A3 deliberately documents field-wise behavior instead. The Rust runtime mirror was not changed.
- Runtime hook dispatch was not implemented. The hook test directly invokes a generated thunk only to execute its body and explicitly does not claim OQ-UI-16 resolution.

## 12. Remaining Open Items for 9B.1g

- **Core reassignment probe:** a read-only `/tmp` probe of `fn assign(mut value: String) { *value = String::from("b") }` and the equivalent `State<String>::update(|v| { *v = String::from("b") })` passed `nexa check` (2 functions) and MIR emission. Sema therefore gives **no reassignment diagnostic** for non-Copy `mut T`; it accepts the assignment.
- **Exact gap:** MIR lowers the assignment as `(*_1) = move _2` with no drop of the old pointee and with source cleanup suppressed for the moved incoming String. The current C assignment would overwrite the old slot bytes without running its destructor. Removing the `update` Copy guard alone would therefore leak the old value and would not provide sound general reassignment/partial-move cleanup.
- **Does 9B.1g need frozen-stage changes?** A sound general implementation needs a Core/MIR reassignment design (old-pointee destruction, move/drop-flag handling, and panic/reentrancy behavior), not just this session's additive get_clone codegen. That Core/MIR lowering work was frozen and explicitly out of scope here.
- **Status:** **BLOCKED for sound general non-Copy `update` under the current frozen-stage constraints.** The existing Copy-only update path remains valid; 9B.1g must not simply remove its guard.

## 13. Next Session Handoff (9B.1g)

- Recommended first task: write and approve a Core reassignment/drop-flag design using the probe above, then implement old-pointee cleanup before considering any non-Copy `update` codegen. Keep the current Copy guard until that design and its ASan regressions land.
- Re-provision Rust 1.97.0 with Section 0 if `/tmp/arena-rust-installed` is absent; verify the starting tree by file content and run the workspace baseline rather than relying only on this report.
- Preserve `UiStateGetClone`, the existing `nx_clone_<MirTyId>` names, the non-dropped staging-temporary rule, the 9B.1d enum gate, Mutex policy, and the A3 OPEN-CLONE-1 documentation. Do not start slot teardown or ordinary `.clone()` as a side effect of 9B.1g.

## 14. Final Honest Assessment

**PASSED_WITH_DOCUMENTED_LIMITATIONS.** The requested get_clone implementation is complete on this branch: five implementation/test/documentation commits follow the mandatory Part-A commit; the tree was clean after Step 4 before this final report-only commit. The MIR operation, both codegen paths, 16 focused tests, documentation, and final report are present. The full workspace suite is 702/0 across 63 suites versus the required 686/0 baseline, focused get_clone tests are 16/16, and V-01 is 2/0.

The implementation is intentionally not a universal `T: Clone` implementation. A3 means user custom Clone behavior is ignored; supported shapes exclude the retained non-Copy enum/Mutex cases and unsupported glue shapes. Copy `get`/`update` guards and non-Copy `set` remain as required, and sanitizer evidence excludes process-lifetime UI arena leaks rather than claiming slot teardown. Hook evidence executes the generated thunk directly, not runtime dispatch.

The most important follow-up is 9B.1g's Core reassignment design: the new probe proves sema accepts `mut String` reassignment, while MIR emits a pointer assignment without old-value destruction. General non-Copy update therefore remains **BLOCKED under the frozen-stage scope**, and no 9B.1g implementation was started.
