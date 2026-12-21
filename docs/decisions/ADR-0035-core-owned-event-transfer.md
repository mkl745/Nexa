# ADR-0035: Owned Event Transfer on Generated-Closure Dispatch

- **Status:** Accepted for P0.2 only (2026-12-19)
- **Date:** 2026-12-19
- **Decision owners:** Compiler Core and UI runtime maintainers
- **Related:** ADR-0020; ADR-0034 (P0.1 only); `docs/compiler/CORE_DEBT_PLAN.md` §2/§3.4; `reports/PHASE_09_9B2_IMPL_B_REPORT.md` §§2, 8, 12; `docs/runtime/RUNTIME_API.md` §14.1; `docs/ui/STATE_MODEL.md` §14.1.

## Context

The 9B.2 implementation report records an ASan leak when a generated
`Handler::call` invokes a closure with a drop-needing event. Codegen already
selects `nx_ui_handler_call_with_drop` for such events. The runtime invokes
the adapter on a live handle without dropping the event afterward, because
successful dispatch transfers the event value to the closure. On a stale or
rejected handle, the runtime instead invokes the supplied drop callback before
aborting.

The ownership gap is in `FnBuilder::lower_closure_body` in
`compiler/nexa-mir/src/lower.rs`: it maps closure parameters to MIR locals but
does not add owned, drop-needing parameters to the closure body's scope
cleanup. `lower_fn_body` already registers `take` parameters with the normal
scope cleanup and a drop flag. The closure path must give the transferred
event the same callee-side ownership semantics. Existing move/drop flags can
suppress cleanup if the closure moves its event parameter onward.

This ADR authorizes only P0.2. It does not authorize P0.3 one-shot State
closure cleanup, general partial-move/reassignment work, State API or Clone
expansion, runtime ABI changes, or Phase 11 semantic editing.

## Decision

For each generated closure body, register every `ParamMode::Take` parameter
whose MIR type needs drop as an initialized owned local in that body's scope,
using the existing drop-flag and cleanup machinery. The closure drops an
unmoved parameter on every normal scope exit; a parameter moved onward is not
dropped again because the existing move path clears its ownership flag.

The successful dispatch transfer remains callee-owned: do **not** add a
second success-path event drop in `nx_ui_handler_call_with_drop` or its
adapter. Keep the runtime's existing drop callback for stale/rejected dispatch,
where the adapter is not invoked. Keep handler-environment retention and
destruction independent from event-value cleanup.

No HIR/MIR schema change, new ABI, new general ownership rule, or relaxation
of an unrelated gate is part of this decision.

## ADR-0035 pathname collision resolution

This checkout already contains the unrelated, untracked draft
`docs/decisions/ADR-0035-native-pixel-renderer-workstream.md`. It is absent
from the reconciled task-branch history. Per the task's explicit P0.2 ADR-0035
requirement, this decision uses the distinct path
`docs/decisions/ADR-0035-core-owned-event-transfer.md` and is the only
ADR-0035 added to committed history by this task. The renderer draft is
preserved byte-for-byte; it is not edited, renamed, staged, or included in any
P0.2 commit. If that independent draft is later proposed for adoption, its
identifier must be reconciled before it is committed so the repository does
not acquire two committed ADR-0035 records.

## Frozen-stage file allowlist

The following is the complete frozen-stage allowlist for P0.2:

| Frozen-stage file | Exact P0.2 change authorized |
|---|---|
| `compiler/nexa-mir/src/lower.rs` | In `FnBuilder::lower_closure_body`, register only drop-needing `ParamMode::Take` closure parameters with the closure-body scope, initialize their existing drop flags as owned-at-entry, and rely on normal scope cleanup. Preserve the moved-parameter flag behavior so a forwarded event is not destroyed twice. Do not alter other closure lowering or MIR data structures. |

No other frozen-stage file is authorized. In particular, do not change
`compiler/nexa-mir/src/ir.rs`, `compiler/nexa-mir/src/verify.rs`, HIR, sema,
C runtime sources, or the generated Handler ABI. If implementation proves an
additional frozen-stage path necessary, stop and amend this ADR before touching
that path.

## Non-frozen P0.2 verification and documentation allowlist

These exact non-frozen paths are authorized as P0.2 follow-throughs:

| Path | Exact P0.2 change authorized |
|---|---|
| `compiler/nexa-codegen-c/tests/native_tests.rs` | Extend the existing generated-C Handler test to execute the 9B.2 `Handler::call(String::from("x"))` reproducer under ASan/LSan. Add generated-closure event cases for an ignored parameter, an observed parameter, and a parameter moved/forwarded onward; assert exact custom-drop output and run the ownership fixture at O0 and O2. Keep existing assertions and tests intact. |
| `docs/runtime/RUNTIME_API.md` | Document the successful by-value transfer into the closure's owned parameter and its callee-side cleanup; distinguish it from stale/rejected dispatch cleanup. |
| `docs/ui/STATE_MODEL.md` | Clarify §14.1: a live call transfers the event to the closure parameter; the runtime retains the stale/rejected drop responsibility. Do not alter Handler environment lifetime rules. |
| `docs/release/KNOWN_LIMITATIONS.md` | After all P0.2 evidence passes, close only the owned-event temporary leak item. Keep P0.3 and all other Core limitations/gates unchanged. |
| `reports/PHASE_10_5C_REPORT.md` | Create the required final P0.2 report with checkout/history and toolchain reconciliation, fail-before/pass-after evidence, baseline and final suites/delta, exact allowlist, retained gates, dirty-worktree note, and handoff. |

Do not edit or stage the renderer draft, `docs/architecture/PREVIEW_ARCHITECTURE.md`,
or unrelated pending documentation. The report is the final P0.2 artifact; no
later 10.5 work, native renderer implementation, or Phase 11 work may start.

## Verification and stop gate

P0.2 may be reported complete only when all of the following are recorded:

1. The new ASan/LSan generated-C regression fails on the pre-fix closure
   cleanup path for the 9B.2 non-Copy event reproducer, then passes after the
   MIR change. Do not remove the known-limitation item before this passes.
2. O0 and O2 runs have no ASan, UBSan, or LSan report and assert exact
   destruction for the ignored, observed, and forwarded event cases. A moved
   parameter must not be dropped by both the closure and its new owner.
3. Existing stale/rejected dispatch coverage still demonstrates exactly one
   runtime drop before abort, while existing Handler-environment ownership
   tests remain unchanged and pass.
4. Targeted compiler/runtime tests and the full locked/offline workspace suite
   pass on the recorded toolchain. Reconcile every test-count change by suite;
   do not claim the earlier missing-rustdoc run is the full baseline when
   Rust 1.100.1 doctests are available.
5. Only after the full fix and tests pass may the P0.2 limitation be closed.
   If the regression does not fail before, does not pass after, or any required
   change falls outside this allowlist, stop, retain the limitation, and amend
   the ADR before widening scope.

P0.3, P1, and P2 remain separate decisions. No later Core debt or Phase 11
work is authorized by this ADR.
