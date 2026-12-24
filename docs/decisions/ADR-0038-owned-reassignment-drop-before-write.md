# ADR-0038: Drop Initialized Owned Values Before Supported Reassignment (P1.2)

- **Status:** Accepted for Phase 10.5f / P1.2 only.
- **Status transition:** Proposed → Accepted (2026-12-22), by the explicit Phase 10.5f task authorization.
- **Date:** 2026-12-22
- **Decision owners:** Compiler Core maintainers
- **Related:** `docs/compiler/CORE_DEBT_PLAN.md` §1 item 5, §§2–5; `reports/PHASE_09_9B1F_IMPL_B_REPORT.md` §12; `docs/specification/MEMORY_MODEL.md` §4.

## Context

The 9B.1f implementation report's §12 probe showed that sema accepts
reassignment through a mutable reference, but MIR lowers
`*value = String::from(...)` without first dropping the old pointee. Generated C
then overwrites its owning pointer and leaks the previous String. Ordinary
whole-local reassignment already has a narrower old-value drop in MIR lowering;
this ADR does not characterize that existing case as the same defect.

P1.1 added static field move tracking and remainder cleanup, but deliberately
did not add projected reassignment. A projected write therefore needs an
explicit, validated old-value drop and a corresponding ownership-state update;
merely adding a `Drop` can otherwise either drop a moved value or leave a new
field unowned at scope exit.

The non-Copy `State::update` E0920 gate is still required. This decision does
not authorize its removal: a general State-update contract needs separate
proof of old-pointee cleanup and all relevant state-slot behavior. ADR-0034
through ADR-0037 are historical decisions for different items and grant no
scope or allowlist carryover to this P1.2 change.

## Decision

For the bounded assignment shapes below, evaluate the right-hand side exactly
once in language order, then destroy the initialized old target exactly once,
then install the new owner. The lowering must preserve that order by emitting
the old-target `Drop` after RHS evaluation and immediately before the write.
The old whole-local assignment behavior remains unchanged.

A drop-bearing projected target is supported only when it is one of:

1. The whole pointee of exactly one safe `MutRef<T>` dereference, optionally
   followed by statically named `Field` projections through struct/tuple
   containers; or
2. A statically named `Field` path rooted in an initialized, mutable,
   owned struct/tuple local.

For either field-path form, every strict aggregate container traversed by the
field path must be a struct/tuple without a user-defined `Drop`; the final
target may itself be any drop-bearing value with supported existing drop
glue. The path must not contain `Index`, `VariantField`, another dereference,
raw pointer, shared reference, Box, or interior-mutability projection. This
adds no dynamic-index, enum-payload, or general overlap reasoning.

A moved or uninitialized projected target is not reinitialized by this ADR:
the verifier must keep rejecting it, and generated code must not attempt a
second drop. Drop-free/Copy writes need no old-value cleanup and retain their
existing behavior. Non-Copy `State::update`, its E0920 gate, all State enum and
interior-mutability gates, closure-capture gates, and unrelated E0920/E0801
gates remain unchanged.

The guarantee covers normal execution only. Panic/abort cleanup remains exempt
under `MEMORY_MODEL.md` §4; this ADR adds no unwinding or abort cleanup and
makes no new asynchronous reassignment claim.

## Frozen-stage file allowlist

These are the complete frozen-stage paths authorized by ADR-0038:

| Frozen-stage file | Exact P1.2 change authorized |
|---|---|
| `compiler/nexa-mir/src/lower.rs` | For an initialized, drop-bearing target in the supported `MutRef`/static-`Field` shapes, emit `Drop(target)` after evaluating the RHS and immediately before `Assign(target, rhs)`. Preserve existing whole-local behavior. Diagnose or leave fail-closed any unsupported projected shape; do not change sema/HIR or State-update eligibility. |
| `compiler/nexa-mir/src/verify.rs` | Validate the supported target shapes and the exact drop-before-write sequence; permit only that just-dropped initialized path to be written, and reject moved/uninitialized paths and unsupported drop-bearing projected writes. Preserve P1.1 move-path, enum, dynamic-index, dereference, custom-Drop, and unrelated verifier behavior outside this narrow assignment rule. |

No other frozen-stage file is authorized. In particular, do not edit
`compiler/nexa-mir/src/ir.rs`, `compiler/nexa-mir/src/dump.rs`, HIR, sema,
parser/AST, runtime, or ABI files. If another frozen-stage path is necessary,
stop and amend ADR-0038 before touching it. No authorization is inherited from
ADR-0034, ADR-0035, ADR-0036, or ADR-0037.

## Non-frozen P1.2 implementation, test, and documentation allowlist

These exact paths are authorized as P1.2 follow-throughs:

| Path | Exact P1.2 change authorized |
|---|---|
| `compiler/nexa-codegen-c/src/emit.rs` | After a supported projected assignment, restore only the P1.1 per-leaf ownership bits below that assigned static field path; the preceding `Drop` clears those bits. Do not add runtime/ABI changes or alter State gates. |
| `compiler/nexa-codegen-c/tests/owned_reassignment.rs` | Add the `mut String` fail-before/pass-after reproducer from the 9B.1f report and focused supported static-field cases. Execute generated C at O0 and O2 with ASan/UBSan/LSan, assert exact drop markers, RHS-once/order markers, and prove no moved target is double-dropped. Keep State-update rejection in its existing test. |
| `docs/release/KNOWN_LIMITATIONS.md` | Only after all verification gates pass, close or precisely narrow the P1.2 reassignment finding to the exact supported surface and retained limits. Keep the non-Copy `State::update`, enum/interior-mutability, unsupported projection, and unrelated gates. |
| `reports/PHASE_10_5F_REPORT.md` | Record the baseline, exact allowlist, fail-before/pass-after sanitizer evidence, full validation and test-count reconciliation, retained gates, worktree state, and handoff. Stop after this report. |

The P1.2 plan-label-only alignment in `CORE_DEBT_PLAN.md` was committed before
this ADR as a separate documentation preparation; no technical plan wording is
authorized to change here. Do not edit `MEMORY_MODEL.md`, prior phase reports
or ADRs, renderer/planning work, or any path not listed above. Amend this ADR
before touching an additional file.

## Verification and stop gate

P1.2 may be reported complete only when all of the following are recorded:

1. Run the focused generated-C regression before the implementation change.
   It must fail on the original `mut String` overwrite because the prior value
   is leaked (ASan/LSan evidence), not because of a compiler, fixture, or linker
   failure. Preserve the full fail-before output.
2. After the fix, run the same cases at O0 and O2 with ASan, UBSan, and LSan
   enabled. Assert each overwritten old value drops once, each replacement
   remains usable and drops once, RHS side effects occur exactly once and
   before the old-value drop, and a moved local/path is never dropped twice.
3. Verify that unsupported dynamic-index/enum/dereference shapes and writes to
   moved or uninitialized projected paths still fail closed. Re-run the
   existing non-Copy `State::update` E0920 test and retain all unrelated State
   gates; do not relax them as a side effect of supporting `MutRef` writes.
4. Run the targeted MIR and codegen-C suites and complete locked/offline
   workspace tests with Rust 1.97.0 and doctest-capable Rust 1.100.1. Reconcile
   every delta against `reports/PHASE_10_5E_REPORT.md` and explain every added,
   removed, or changed test. Any unexplained mismatch blocks completion.
5. Update only the P1.2 known-limitation wording after the implementation,
   sanitizer tests, retained-gate checks, and aggregate suites pass. Commit the
   implementation/tests separately from this ADR and the final report.

Stop after `reports/PHASE_10_5F_REPORT.md`. Do not begin another 10.5 item,
renderer work, open-question resolution, or Phase 11.
