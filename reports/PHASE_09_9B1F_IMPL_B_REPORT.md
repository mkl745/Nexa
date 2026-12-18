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
- Rationale: the current session brief explicitly permits A3 as the practical resolution. `AdtDef` in `compiler/nexa-mir/src/ir.rs` contains layout, Copy, repr, and Drop information but no derive-Clone or impl-Clone identity. `MirProgram`/`MirFn` likewise provide no reliable trait-impl metadata from which codegen could distinguish a derived impl from a user-written `impl Clone`. Detecting either kind of custom impl therefore requires preserving new sema/HIR/MIR metadata, which is outside this session's frozen-stage boundary. No parser, sema, or HIR change was made.
- If requires frozen-stage changes: **A1/A2 would require exactly that missing trait-impl metadata and are not implemented; A3 does not require a frozen-stage change and is the selected path authorized by this brief.**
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
- Unsupported payloads: if glue is needed but `clone_supported` is false, codegen emits E0920 rather than referencing a missing `nx_clone_<id>` symbol. The protected 9B.1d enum gate and separate Mutex policy are called, not modified.
- Commit hash: this Step-2 commit (`feat(codegen-c): emit get_clone for Copy and non-Copy T`); its hash is recorded in Git history. The two impl-a tests that explicitly asserted the old E0801 behavior were updated to the newly required success/emission expectations in this commit so the intermediate tree remains green.

## 7. Step 3 — Tests

The Step-2 compatibility updates keep the original 686-test count green. Comprehensive Copy/non-Copy, sanitizer, rejection, reentrancy, OPEN-CLONE-1, end-to-end, and MIR regression coverage is added in the Step-3 commit.

## 8. Step 4 — Documentation

Pending.

## 9. Spec Corrections Made

The requested `DROP_GLUE_DESIGN.md` §11 does not exist in the checked-in document; its actual clone handoff is Q8 (`get_clone` / 9B.1f), which was read together with the full document. No normative specification has been changed yet.

## 10. Commits Created

- `dc791b6` — `docs(report): resolve OPEN-CLONE-1 for get_clone wiring` — initial report and mandatory Part-A resolution.
- `0aa5bd6` — `feat(mir): add UiStateGetClone RuntimeOp and lowering arm` — MIR variant, lowering, temporary compatibility arm, and Step-1 report.
- This Step-2 commit — `feat(codegen-c): emit get_clone for Copy and non-Copy T` — C emission, two obsolete E0801 test expectation updates, and Step-2 report (hash in Git history).

## 11. What Was NOT Done

Implementation steps are pending at this checkpoint. No parser, sema, HIR-lowering, Core enum/partial-move, OQ-UI-18/OQ-UI-16, slot-teardown, ordinary `.clone()`, `get` non-Copy, or `update` non-Copy changes have been made.

## 12. Remaining Open Items for 9B.1g

To be assessed after `get_clone` is wired; no 9B.1g work is started in this session.

## 13. Next Session Handoff (9B.1g)

Pending final implementation results.

## 14. Final Honest Assessment

Part A is complete and committed before compiler changes. The final assessment will be updated after implementation and verification.
