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
does not add the transferred event to the closure body's scope cleanup. HIR
currently marks closure parameters `ParamMode::Borrow` because closure syntax
does not encode a parameter mode. Therefore the implementation must not
register every non-Copy closure parameter as owned; that would drop values in
ordinary borrowing closures. Instead, MIR lowering must identify the concrete
closure passed to synchronous `Handler::new`, carry that ownership context in
lowerer-only metadata until the pending closure body is lowered, and register
only its drop-needing event parameter for cleanup. Existing move/drop flags
can suppress cleanup if the callback moves its event onward.

This ADR authorizes only P0.2. It does not authorize P0.3 one-shot State
closure cleanup, general partial-move/reassignment work, State API or Clone
expansion, runtime ABI changes, or Phase 11 semantic editing.

## Decision

When lowering synchronous `Handler::new`, mark the concrete MIR closure
passed as its callback in lowerer-only ownership metadata. In
`lower_closure_body`, only for a marked Handler callback, register its
by-value, drop-needing event parameter as an initialized owned local in the
body scope, using the existing drop-flag and cleanup machinery. The closure
drops an unmoved event on every normal scope exit; an event moved onward is
not dropped again because the existing move path clears its ownership flag.
Ordinary closure parameters retain their current borrowing behavior.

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
| `compiler/nexa-mir/src/lower.rs` | In `Handler::new` association lowering, identify and record the concrete callback `ClosureId` in lowerer-only metadata. In `FnBuilder::lower_closure_body`, register only a marked callback's drop-needing by-value event parameter with the closure-body scope and initialize its existing drop flag as owned-at-entry; rely on normal scope cleanup and the moved-parameter flag to avoid a second drop after forwarding. Do not register ordinary closure parameters, alter HIR's default mode, or change MIR data structures. |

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
| `runtime/nexa-ui/tests/handler_abi_smoke.rs` | Tighten the existing stale-event rejection assertion to require exactly one `EVENT_DROPPED` marker before the stale-handle panic and no adapter invocation. Do not change runtime source or ABI. |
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
