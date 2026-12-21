# ADR-0034: Resolve Core Ownership Safety Debt Before Semantic Editing

- **Status:** Accepted for P0.1 only (2026-12-19). P0.2 and all later debt items remain Proposed and require separate approval in a later 10.5 session.
- **Date:** 2026-12-19
- **Decision owners:** Compiler Core maintainers
- **Related:** ADR-0004 (ownership model); `docs/compiler/CORE_DEBT_PLAN.md`; `reports/PHASE_10_REPORT.md`; `docs/release/KNOWN_LIMITATIONS.md`; Phase 11 roadmap and MVP scope.

## Context

The Phase 10 handoff records two high-severity Core ownership defects: a non-Copy enum-pattern double-free / owned remainder leaks, and a drop-needing event temporary leak on generated closure dispatch. It also records partial-move state that is tracked per local instead of per projected path, and reassignment through a mutable reference that can overwrite an old owned value without dropping it. These are memory-safety and resource-lifetime defects, not merely missing diagnostics.

A Phase 10.5a read-only trace additionally found that `lower_ui_operand` moves one-shot closure arguments into unscoped temporaries. `UiStateSlot` initializer closures and `State::with`/`State::update` closures are invoked inline (and a State initializer may be skipped for an existing slot), while their codegen adapters do not visibly destroy the consumed closure environment afterward. The current UI ASan fixtures disable LSan because process-lifetime UI arenas remain allocated; the existing moved-capture fixture is therefore not evidence that this closure path is leak-free. Treat this as a code-path finding requiring an isolated generated-C reproducer, not as a sanitizer result. Persistent Handler/hook registrations are different: the runtime intentionally retains their environment and has a registered drop callback.

The current implementation spreads ownership across sema, HIR patterns, MIR lowering, MIR verification, generated C, closure adapters, and UI runtime calls. The current HIR pattern representation does not retain enough information to distinguish an inferred borrowed binding from an explicit owned binding. MIR `FlowState` currently tracks initialization per local. A local-only codegen patch cannot correctly repair all borrowed/owned nested patterns, guards, remainders, and branch joins.

The project roadmap proposes semantic editing and agent writes in Phase 11. Such capabilities increase the amount of user-controlled programs that can exercise Core ownership paths. Separately, some Phase 11 read-only planning/inspection work does not require semantic editing and remains independently schedulable.

## Decision

Prioritize and close the inherited Core soundness debts before enabling semantic editing or agent write operations. The Core plan sequences:

1. Preserve match ownership mode and origin across sema/HIR/MIR and implement borrow-aware bindings, owned remainder cleanup, guard-safe binding, and path-aware verifier state for enum patterns.
2. Define exactly one owner for drop-needing event values on successful generated-closure dispatch, while retaining one runtime drop on stale/rejected dispatch.
3. Close the one-shot State closure-environment cleanup gap for `UiStateSlot`, `State::with`, and `State::update`, including the initializer-not-run path. First produce a focused leak reproduction; do not infer this result from tests that disable LSan.
4. Complete move-path/drop-state tracking for partial moves and branch joins.
5. Drop an initialized old owned value before supported reassignment through mutable references or projections; retain `State::update` fences until proved.
6. Revisit clone and State feature gaps independently, only removing gates for tested type families.

This ordering is a sequencing constraint, not a claim that all read-only Phase 11 work must wait. Native pixel rendering is an independent parallel UI workstream and is not coupled to the Core safety fixes.

## Approved frozen-stage exception for P0.1

This ADR is **accepted for P0.1 only**: non-Copy enum-match ownership, including the borrowed-match double-free and owned wildcard/partial-match remainder leaks. The approval does not authorize P0.2 (owned event transfer), P0.3 (one-shot State closures), partial-move/reassignment work beyond the P0.1 match remainder paths, or any P2 feature-gate work.

The following frozen-stage files form the complete source allowlist for this session. The path mapping was checked against the existing `check_match`, `lower_match`/`read_place`, HIR pattern lowering, and MIR `FlowState` implementations. Reuse the existing HIR local type, MIR `Place`/`Projection`, and `Drop(Place)` representations; no HIR/MIR schema change is pre-authorized.

| Frozen-stage file | Exact P0.1 change authorized |
|---|---|
| `compiler/nexa-sema/src/check.rs` | In `check_match` and recursive pattern declaration, preserve the scrutinee's pre-auto-deref borrow/ownership mode and origin; type nested non-Copy borrowed bindings as scoped shared/mutable references while Copy payloads remain copied and owned matches remain consuming; reject invalid borrowed transfers/escapes and preserve branch/guard move state. |
| `compiler/nexa-hir/src/lower.rs` | Carry those sema-approved binding types into `HirLocal.ty` for nested tuple/struct/enum patterns and retain enough information from the original match scrutinee for MIR lowering. `HirLocal.ty` is the approved typed representation of binding mode; do not change HIR IR shape in this exception. |
| `compiler/nexa-mir/src/lower.rs` | Lower borrowed payload bindings as references, Copy payloads as copies, and owned payload bindings as moves; commit owned bindings only after a pattern/guard is accepted; emit exactly-once drops for owned wildcard, unbound, and partial-pattern remainders using existing MIR drops; do not drop the scrutinee root after its paths have been transferred/dropped. |
| `compiler/nexa-mir/src/verify.rs` | Extend initialization/move validation from locals to supported projected paths and active enum variants; validate branch joins, reject moves out of shared/mutable borrows and use/drop of moved paths, and fail closed on unsupported dynamic-index/dereference overlap. |

No other frozen-stage file is authorized. In particular, do not change `compiler/nexa-sema/src/model.rs`, `compiler/nexa-hir/src/ir.rs`, `compiler/nexa-hir/src/verify.rs`, `compiler/nexa-mir/src/ir.rs`, `compiler/nexa-mir/src/dump.rs`, parser/AST files, or C drop glue as part of this exception. If an implementation step proves one of those files is necessary, stop and request the exact additional path/change rather than widening the allowlist.

The task also explicitly authorizes these **non-frozen P0.1 follow-throughs**, separate from the frozen-stage exception:

- After the complete P0.1 regression matrix passes, remove only the temporary user-enum declaration gate (`CEmitter::check_enum_payloads`, its helper, and its `emit_c11` call) in `compiler/nexa-codegen-c/src/emit.rs`; update `compiler/nexa-codegen-c/tests/enum_payload_workaround.rs` to retain equivalent-or-stronger positive coverage and add ASan/LSan regressions under `compiler/nexa-codegen-c/tests/`.
- Keep the separate State-operation enum/partial-move E0920 gates and all unrelated E0920 checks. P0.1 does not authorize State operation expansion or Clone support; only the tested match-path declaration workaround is superseded.
- Update `docs/release/KNOWN_LIMITATIONS.md` and `docs/specification/MEMORY_MODEL.md` only as needed to state the verified P0.1 contract and remaining gates, and create `reports/PHASE_10_5B_REPORT.md` as the required final handoff.

If the baseline or a P0.1 regression fails, do not remove a gate. If any necessary source path falls outside the frozen allowlist above, stop with the exact requested scope clarification.

## Consequences

### Positive

- Semantic-editing and agent-write capabilities do not expand before the known double-free/leak and path-cleanup defects have explicit closure criteria.
- Ownership fixes are required to be cross-stage, preventing codegen from silently compensating for information lost in HIR/MIR.
- Existing fail-closed diagnostics such as the partial-move `State::set`/`replace` E0920 guard remain in place until the relevant proof and regression matrix pass.
- Each debt has sanitizer, verifier-negative, and exact-drop expectations rather than a vague “ownership fixed” claim.

### Costs and limitations

- Semantic editing and agent writes remain gated behind Core implementation, review, and sanitizer verification.
- The fixes may require coordinated changes to frozen sema/HIR/MIR stages and explicit freeze authorization.
- Passing isolated `String`, `Vec`, or struct cases does not establish soundness for nested enums, guards, projections, dynamic indices, custom drop, or branch joins.
- Ordinary `.clone()`, general non-Copy `State::get/update`, pending Nexa-level futures, and async handler gaps remain separate limitations.

## Rejected alternatives

- **Enable semantic editing now and patch failures as they surface.** Rejected because the known defects already permit double-free/leak behavior and agent-authored edits enlarge exposure.
- **Fix only C codegen.** Rejected because the missing borrowed/owned mode and path-level move state are upstream semantic facts; codegen cannot reconstruct them soundly.
- **Remove State-operation fences to improve ergonomics.** Rejected because reassignment and partial-move cleanup are not yet correct.
- **Block all Phase 11 work.** Rejected because read-only work is independent of semantic editing and agent writes.
- **Bundle `.clone()` and State API expansion with safety fixes.** Rejected because they are separable feature gaps with different contracts and test matrices.

## Verification / review gate

Acceptance of this ADR authorizes P0.1 only; it does **not** mark P0.1 complete or close the broader Core write gate. P0.1 may be reported complete only after the requested baseline matches, the borrowed/owned enum matrix (including `Option<String>` and `Result<String, I32>`) passes ASan/UBSan/LSan with exact-drop checks, guard failure preserves the owned scrutinee, verifier-negative cases reject invalid borrowed moves and unsupported projections, the temporary declaration gate is removed only after those tests pass, and the targeted plus aggregate workspace suites are recorded. The implementation report must give before/after results and identify retained E0920 gates. P0.2, P0.3, P1, and P2 remain Proposed and require their own explicit approval and allowlist in a later session; no event, one-shot State-closure, general partial-move/reassignment, or Clone claim is implied here.

## Follow-up

Use `docs/compiler/CORE_DEBT_PLAN.md` as the P0.1 implementation checklist, subject to the exact allowlist above. Do not edit P0.2 or later items in this session. Any later Core debt needs separate approval and a separately recorded frozen-file allowlist; read-only Phase 11 planning and the native-renderer workstream remain outside this ADR's P0.1 exception.
