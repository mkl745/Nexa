# Nexa Phase 09 9B.1f-impl-b Report — get_clone Wiring

## 1. Executive Summary

Implementation is in progress. The mandatory OPEN-CLONE-1 analysis was completed before any compiler code change; the remaining sections will be filled in as each committable step lands.

## 2. Session Status

INCOMPLETE

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: passed before any changes.
- `cargo test --workspace --lib --tests`: baseline **686 passed / 0 failed** across 62 test-result summaries.
- Baseline verified (686/0): **yes**.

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
- **Commit hash:** this Step-3 commit (`test(codegen): get_clone Copy, non-Copy, sanitizer, and reentrancy tests`); its hash is recorded in Git history.

## 8. Step 4 — Documentation

Pending.

## 9. Spec Corrections Made

The requested `DROP_GLUE_DESIGN.md` §11 does not exist in the checked-in document; its actual clone handoff is Q8 (`get_clone` / 9B.1f), which was read together with the full document. No normative specification has been changed yet.

## 10. Commits Created

- `dc791b6` — `docs(report): resolve OPEN-CLONE-1 for get_clone wiring` — initial report and mandatory Part-A resolution.
- `0aa5bd6` — `feat(mir): add UiStateGetClone RuntimeOp and lowering arm` — MIR variant, lowering, temporary compatibility arm, and Step-1 report.
- `74d7708` — `feat(codegen-c): emit get_clone for Copy and non-Copy T` — C emission, two obsolete E0801 test expectation updates, and Step-2 report.
- This Step-3 commit — `test(codegen): get_clone Copy, non-Copy, sanitizer, and reentrancy tests` — new 16-test wiring suite, Mutex diagnostic deduplication refinement, and test report (hash in Git history).

## 11. What Was NOT Done

Implementation steps are pending at this checkpoint. No parser, sema, HIR-lowering, Core enum/partial-move, OQ-UI-18/OQ-UI-16, slot-teardown, ordinary `.clone()`, `get` non-Copy, or `update` non-Copy changes have been made.

## 12. Remaining Open Items for 9B.1g

To be assessed after `get_clone` is wired; no 9B.1g work is started in this session.

## 13. Next Session Handoff (9B.1g)

Pending final implementation results.

## 14. Final Honest Assessment

Part A is complete and committed before compiler changes. The final assessment will be updated after implementation and verification.
