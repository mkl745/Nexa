# ADR-0036: One-Shot UI State Closure Environment Cleanup

- **Status:** Accepted for P0.3 only (2026-12-19)
- **Date:** 2026-12-19
- **Decision owners:** Compiler Core and UI runtime maintainers
- **Related:** ADR-0020; ADR-0034 (P0.1 only); ADR-0035 (P0.2 only); `docs/compiler/CORE_DEBT_PLAN.md` §§2–5; `docs/ui/STATE_MODEL.md` §3; `docs/ui/UI_LANGUAGE.md` §9.5; `docs/specification/MEMORY_MODEL.md` §4.

## Context

P0.3 in `CORE_DEBT_PLAN.md` is a code-path ownership finding, not yet a
sanitizer reproduction. The existing generated-C State fixture has a moved
`String` capture but disables leak checking for process-lifetime UI arena
allocations. This ADR does not treat that existing fixture as LSan evidence.

The read-only trace found the following bounded gap:

- HIR constructs a closure environment for a State initializer, `State::with`,
  or `State::update`. MIR materializes the UI operand in a temporary and moves
  it into the runtime operation; the temporary is not a lexical scope local.
- `UiStateSlot` invokes its initializer only when the slot is fresh. The
  `State::with` and `State::update` adapters invoke their closure synchronously.
  The C emitter passes each environment by address but does not drop the
  consumed environment after the call, including when the initializer is
  skipped.
- A closure body addresses captures through projected fields of its
  environment parameter. Existing closure drop glue recursively drops every
  drop-needing field, but a move of a captured field is not represented by a
  local drop flag. Adding only an unconditional post-call drop would therefore
  double-drop a capture that the body moved to a result or another owner.

MIR return lowering already runs normal scope cleanup before returning, so the
State-operation boundary can clean the consumed environment after the
synchronous adapter returns. Panic/abort cleanup is not part of this decision;
`MEMORY_MODEL.md` §4 is normative and explicitly exempts panic/abort cleanup.

## Decision

Treat the closure environment passed to each `UiStateSlot`, `State::with`, and
`State::update` operation as a one-shot owned value. On every normal completion
of the State operation, generated code destroys that environment exactly once.
For `UiStateSlot`, emit the environment cleanup **outside** the freshness
conditional: an uninvoked initializer is still consumed and its captures must
be released. For `with`/`update`, clean up only after the synchronous adapter
returns normally. Normal and early returns are covered; panic/abort cleanup is
exempt per `MEMORY_MODEL.md` §4.

Generated closure environments will carry internal ownership state for each
owned field that needs drop glue. Construction marks such fields owned; moving
a complete captured value into the closure result, a local, or another owner
clears that field's ownership state; closure drop glue destroys only fields
that remain owned. This is C-backend bookkeeping for closure environments, not
a new MIR ownership model. It must preserve existing fail-closed behavior for
partial moves from fields *inside* a captured aggregate; those general
move-path cases remain P1.1 and are not enabled by P0.3.

This decision does not change persistent `Handler` or hook environment
lifetimes. Their environment remains runtime-owned and is destroyed only by
the runtime's existing registered drop callback on its established release
path. Do not add immediate post-invocation cleanup to Handler or hook
registration/dispatch. P0.2 event-parameter ownership is independent.

No sema/HIR/MIR schema change, runtime ABI change, general partial-move fix,
non-Copy `State::update` enablement, State enum/interior-mutability gate
relaxation, general closure-call ownership change, or Phase 11 write
authorization is part of this ADR. Existing unrelated E0920/E0801 gates stay
in place.

## Frozen-stage file allowlist

**None.** No sema, HIR, MIR-lowering, MIR-IR, or MIR-verifier file is
authorized by this P0.3 decision. The implementation must remain within the
non-frozen allowlist below. If a frozen-stage path proves necessary, stop and
amend ADR-0036 before touching it; do not infer authorization from this ADR.

## Non-frozen P0.3 implementation, test, and documentation allowlist

These exact paths are authorized as P0.3 follow-throughs:

| Path | Exact P0.3 change authorized |
|---|---|
| `compiler/nexa-codegen-c/src/emit.rs` | Emit per-owned-field state for closure environments, initialize it on closure construction, clear it when a complete owned environment capture is moved, and make closure drop glue honor it. Emit one-shot environment cleanup for `UiStateSlot` outside the freshness branch and for `State::with`/`State::update` after successful synchronous adapter completion. Keep Handler/hook runtime-owned cleanup paths unchanged. Keep existing partial-aggregate, enum, interior-mutability, Clone, and non-Copy `State::update` gates; do not change runtime sources or ABI. |
| `compiler/nexa-codegen-c/tests/state_one_shot_cleanup.rs` | Add focused generated-C sanitizer regressions with exact observable drop counts for fresh/invoked and existing-slot/skipped initializers, `with` and `update`, complete capture moves/nested ownership transfers, normal and early returns, and persistent Handler/hook environments remaining runtime-owned until their existing release. Run ASan/UBSan with LSan enabled for isolated one-shot cases; retain all existing tests and their current scopes. |
| `docs/compiler/CORE_DEBT_PLAN.md` | Make only the required editorial correction in §§4–5: normal and early returns are in scope; panic/abort cleanup is exempt per `MEMORY_MODEL.md` §4. Do not change `MEMORY_MODEL.md`. The correction was applied in the pre-existing worktree before implementation; no other plan edits are authorized. |
| `docs/release/KNOWN_LIMITATIONS.md` | Only after every P0.3 verification gate passes, remove or precisely narrow the P0.3 one-shot State-closure limitation. Keep unrelated P0.1/P0.2/P1/P2 findings and all State API gates. If any P0.3 gate fails, leave the limitation in place. |
| `reports/PHASE_10_5D_REPORT.md` | Create the final P0.3 report with toolchain/baseline scope, exact allowlist, fail-before/pass-after sanitizer and drop-counter evidence, suite-count reconciliation, gate state, dirty-worktree note, and handoff. This is the final 10.5d artifact. |

No other source, test, runtime, or documentation path is authorized. In
particular, do not edit `MEMORY_MODEL.md`, broaden the allowlist, or stage
pre-existing dirty/untracked files. If an additional path is needed, stop and
amend this ADR first.

## Verification and stop gate

P0.3 may be reported complete only when all of the following are recorded:

1. Add the focused generated-C regression before the implementation edit and
   show a sanitizer fail-before result on the current code path. The failure
   must be attributable to the one-shot closure environment (with exact-drop
   counters), not an unrelated process-lifetime UI allocation.
2. After the fix, fresh/invoked and existing-slot/skipped initializer paths,
   `with`, and `update` must each have exactly one owner/drop for every
   drop-needing capture. Whole captures moved into results, locals, or other
   owners must not be dropped again by the source environment; remaining
   captures must still be released. Normal and early returns are covered;
   panic/abort cleanup is exempt.
3. Run the isolated generated-C ownership cases with ASan, UBSan, and LSan
   enabled, and run them at O0 and O2. Persistent Handler/hook captures must
   remain alive until their runtime-owned release path and then drop exactly
   once. Do not globally remove leak-check suppression from unrelated tests.
4. Run the targeted compiler tests and full locked/offline workspace suite.
   Reconcile every per-suite count against the Phase 10.5c baseline; an
   unexplained mismatch is a stop condition. Record the Rust 1.97.0 scope and
   the doctest-capable toolchain commands/results separately.
5. Remove or narrow only the P0.3 limitation after all preceding evidence
   passes. Otherwise keep it and report the partial fix. Commit the ADR before
   source changes, implementation/tests separately, and the final report in a
   third commit.

Stop after `reports/PHASE_10_5D_REPORT.md`. No later 10.5 item, renderer work,
open-question resolution, or Phase 11 work is authorized.
