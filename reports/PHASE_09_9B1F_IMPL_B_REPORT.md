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
- Commit: `feat(mir): add UiStateGetClone RuntimeOp and lowering arm` (this Step-1 commit; its hash is recorded in Git history). A temporary codegen compatibility arm preserves the old E0801 result until Step 2 so this intermediate commit remains buildable and the 686/0 baseline stays green; it is replaced in Step 2.

## 6. Step 2 — Codegen

Pending.

## 7. Step 3 — Tests

Pending.

## 8. Step 4 — Documentation

Pending.

## 9. Spec Corrections Made

The requested `DROP_GLUE_DESIGN.md` §11 does not exist in the checked-in document; its actual clone handoff is Q8 (`get_clone` / 9B.1f), which was read together with the full document. No normative specification has been changed yet.

## 10. Commits Created

- This Part A report commit records the mandatory pre-implementation resolution.

## 11. What Was NOT Done

Implementation steps are pending at this checkpoint. No parser, sema, HIR-lowering, Core enum/partial-move, OQ-UI-18/OQ-UI-16, slot-teardown, ordinary `.clone()`, `get` non-Copy, or `update` non-Copy changes have been made.

## 12. Remaining Open Items for 9B.1g

To be assessed after `get_clone` is wired; no 9B.1g work is started in this session.

## 13. Next Session Handoff (9B.1g)

Pending final implementation results.

## 14. Final Honest Assessment

Part A is complete and committed before compiler changes. The final assessment will be updated after implementation and verification.
