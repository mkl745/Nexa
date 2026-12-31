# ADR-0050: P0.2 — Dispatch-Site-Driven Owned Transfer for Erased By-Value Closure Dispatch (13A)

- **Status:** Accepted (2026-12-26) — accepted solely inside the 13A-impl-4 session, for this debt only; no carryover authorization to any other session, ADR, debt, or phase. The §Decision 3 deferral remains in force and unauthorized to lift here: source-level expected-type closure-parameter mode inference in frozen sema/HIR stays deferred until its recorded revisit trigger fires. Nothing in this file authorizes work outside the 13A-impl-4 allowlist.
- **Date:** 2026-12-26 (proposed and accepted 2026-12-26, same day, by owner authorization of the 13A-impl-4 session).
- **Decision owners:** Compiler Core and UI runtime maintainers
- **Related:** ADR-0020, ADR-0035 (Accepted, P0.2 only), ADR-0036, ADR-0047, ADR-0048, ADR-0049; `docs/ui/STATE_MODEL.md` §14.1; `docs/runtime/RUNTIME_API.md` §14.1; `reports/PHASE_09_9B2_IMPL_B_REPORT.md`; `reports/PHASE_10_5C_REPORT.md`; `reports/PHASE_12_12E_REPORT.md` §4; `docs/architecture/PHASE_13_13A_DESIGN.md`.

## Context

P0.2 as classified in 12E is **closed-with-evidence (bounded)**: a
drop-needing event transferred by a generated `Handler::call` into its
callback closure is dropped exactly once on every normal exit (ignored /
observed / forwarded), verified at O0 and O2 with ASan+UBSan and LSan,
`EEE` exact-drop markers
(`nexa-codegen-c/tests/native_tests.rs::generated_owned_event_parameters_drop_exactly_once_at_o0_and_o2`);
stale/rejected dispatch keeps the runtime's drop callback (unchanged). The
fence that remains is precisely: **"ordinary closure-parameter ownership
stays gated (not exercised)"** — ordinary source-level closure parameters
keep `ParamMode::Borrow` and are never scope-registered.

The 13A-design review traced every by-value transfer into a closure in the
current language and runtime:

| Dispatch site | Transfer mode | Owner mechanism |
|---|---|---|
| UI `Handler::call` (generated code → erased runtime adapter, `nx_ui_handler_call_with_drop`) | event moved into closure on success path | ADR-0035 (closure body drops unmoved param; runtime drops on stale/rejected) |
| `State::with` / `State::update` adapters | synchronous **borrow** (shared / `MutRef`) of the slot — never a by-value transfer | not an ownership transfer; P0.2 does not apply |
| `State::set`/`replace`, `get_clone` | value moves into/out of the slot, not into a closure | P1.1/P1.2/ADR-0038/ADR-0040 mechanics |
| `ui::spawn` / async blocks, hooks | borrow/handle captures; executor-driven; not a by-value event transfer through a synchronous adapter | 13C scope (X-29, `nxr-async`), not 13A |
| Ordinary higher-order calls of closure-typed values (`fn(Event)` parameters) | **none found in-tree** — `check_typed_call` checks args against param types without any by-value-ownership transfer, because closure parameter types in `Ty::Closure(_, params, ret)` carry no mode at all | the "ordinary closure-parameter" case is not reachable today |

Two conclusions follow. First, there is **no reproduced or reachable leak**
attached to the "ordinary closure-parameter" remainder; a fix for it would
be speculative language-design work, not debt closure, and 13A forbids
feature work. Second, the real weakness in the bounded fix is one of
**mechanism**, not of soundness: ADR-0035 keys the owned-transfer decision
on a `Handler::new` constructor-name match in MIR lowering. Any future
erased by-value dispatch site added in that shape would silently lose the
owned-parameter rule, and nobody would notice until a sanitizer run.

## Decision

13A-impl-4 will close P0.2 for the bounded contract by **converting the
ADR-0035 mechanism to a dispatch-site registry and hardening the evidence
matrix**. Concretely:

1. **Dispatch-site registry (lowerer-only, not frozen).** In
   `compiler/nexa-mir/src/lower.rs`, replace the name-based
   `Handler::new` callback marking with an explicit lowerer-only registry
   mapping *dispatch-site callee* → *closure argument position*. The
   registry contains exactly one entry today
   (the generated Handler constructor → its first callback argument) and is
   the single place a future by-value erased dispatch site must be added.
   The ownership rule itself is unchanged: only a registered closure's
   drop-needing by-value event parameter is registered as an initialized
   owned local in the body scope with owned-at-entry drop state; normal
   scope cleanup drops it exactly once; onward moves clear the flag.
   Adding a second registry entry **without** its own ADR is forbidden.
2. **Matrix hardening (test-only, non-frozen).** Extend the generated-C
   Handler coverage in `native_tests.rs`:
   - two `Handler::new` closures in one function, both receiving
     drop-needing events — both owned-at-entry, each event dropped once;
   - a mixed Copy event and a non-Copy event in the same component — the
     Copy parameter is never scope-registered, the non-Copy one is;
   - an ordinary closure nested **inside** a marked callback — the inner
     closure's parameter stays `Borrow`, is never registered, and its
     `Drop` ledger is empty (control case proving the Borrow default is
     intact);
   - an event **forwarded onward** via a second `Handler::call` inside the
     callback — ownership passes toward the nested dispatch; exactly one
     drop totals across the chain;
   - the stale-handle path still performs exactly one runtime drop before
     abort, with zero adapter invocations (unchanged assertion set, re-run);
   - `EEE` exact-drop markers preserved.
3. **Deferred, recorded, and gated remainder.** Source-level
   *expected-type closure-parameter mode inference* in frozen sema/HIR
   (propagating a by-value-owned mode into ordinary closure parameters
   based on the receiving higher-order function's parameter mode) is
   **explicitly deferred and not authorized**: no reachable by-value
   dispatch site exists today; there is no fail-before reproducer; and the
   change belongs to the 13C async-handler workstream (X-29, `E0603`) or a
   future phase, where a second real dispatch site (e.g. `Handler::new_async`
   behind the `nxr-async` profile) will make it designable with evidence.
   The handoff rule is recorded: **any future dispatch site that transfers
   ownership of an argument into a user closure MUST (a) add its registry
   entry in the same PR, (b) extend this matrix, and (c) update this ADR's
   registry table; missing any of the three is a review-blocking omission.**
4. **STOP-and-amend protocol.** If 13A-impl-4 finds that a *real* in-tree
   by-value dispatch site cannot be expressed under rule 1 (for example a
   call site whose ownership flow is only visible after sema/HIR edits),
   the session stops and either (a) amends this ADR to add the exact
   frozen-stage allowlist (`compiler/nexa-sema/src/check.rs`,
   `compiler/nexa-hir/src/lower.rs` — those two files only) or (b) records
   the generalization as **BLOCKED-PD-11** with the bounded 10.5c contract
   retained. The bounded contract is never weakened either way.

## Frozen-stage allowlist

**None.** This ADR consumes **no** PD-11 freeze lift. The mechanism change
is confined to `compiler/nexa-mir/src/lower.rs` (not frozen). If rule 4(a)
fires, the amendment must enumerate the two frozen files and the exact
changes, and no other frozen path may be touched.

## Non-frozen allowlist (exact)

| Path | Authorized change |
|---|---|
| `compiler/nexa-mir/src/lower.rs` | §Decision 1 only: dispatch-site registry replacing the constructor-name marking; ownership rule unchanged; `ir.rs`/`verify.rs` untouched |
| `compiler/nexa-codegen-c/tests/native_tests.rs` | §Decision 2 only: additive cases; keep every existing assertion |
| `runtime/nexa-ui/tests/handler_abi_smoke.rs` | Unchanged assertions, re-run only (executed verification; no source edit) |
| `docs/runtime/RUNTIME_API.md` | §14.1 additive clarification: the ownership contract is defined per dispatch site in the compiler's registry (today: `Handler::call`); distinguish owned transfer vs stale/rejected drop |
| `docs/ui/STATE_MODEL.md` | §14.1 additive clarification, same wording discipline |
| `docs/release/KNOWN_LIMITATIONS.md` | P0.2 entry only: record dispatch-site-driven mechanism, extended matrix, and the explicitly deferred expected-type inference with its revisit trigger; retained boundaries restated |
| `reports/PHASE_13_13A_IMPL_4_REPORT.md` | Create the 13A-impl-4 report — normalized to the delivered path by the 13A closure session (owner decision, 2026-12-26); sub-allowlist description unchanged |

## Gate removals

**None.** No diagnostic fence is removed. The `ParamMode::Borrow` default
for ordinary closure parameters is retained (it is a default, not a fence);
no `E0801`/`E0920`/`E0201` gate is touched. The stale/rejected runtime drop
path is retained unchanged.

## Verification and stop gate

13A-impl-4 may be reported `PASSED` only when all hold:

1. **Fail-before (or its honest absence) recorded.** The
   `PHASE_09_9B2_IMPL_B` reproducer remains the canonical pre-10.5c fail
   case and is re-run to show it passes (the leak was fixed in 10.5c; this
   ADR does not claim a new failing case exists). For the new matrix cases,
   any case that fails pre-fix (expected: none, because the 10.5c
   mechanism already covers `Handler::new`) is recorded as such; cases
   that pass pre-fix are recorded as pass-before/pass-after and exist to
   pin behavior across the registry conversion and to protect future
   dispatch sites. A new failing case would indicate a second latent bug —
   treat as reproduced-open and stop per §Decision-4, never paper over it.
2. **Pass-after** at O0 and O2, ASan+UBSan with LSan: all §Decision-2 cases
   green with exact accounting (ignored/observed/forwarded/dual/mixed;
   `EEE` markers; nested ordinary closure unaffected). The registry
   conversion must be behavior-preserving on the existing 10.5c matrix
   (byte-identical outcomes; any delta is a stop condition).
3. Stale/rejected path: exactly one runtime drop before abort, adapter never
   invoked — re-run and recorded, byte-assertions unchanged.
4. Handler-environment retention/destruction tests unchanged and green
   (separate path, P0.3/runtime-owned).
5. Both baselines re-verified at the session head (1.97.0: 1,248/0/128;
   1.100.1: 1,318/0/164, doctests included) or an explained per-suite delta;
   no test weakened, deleted or quarantined; no frozen-stage path in the
   diff (the 10.5c bounded contract is byte-compatible in behavior).
6. Handoff rule §Decision-3 recorded verbatim in the report's handoff
   section; no open question is resolved or claimed resolved; `X-29` stays
   OPEN, `A-12G-07` stays OPEN.

## Revisit criteria

- A second by-value erased dispatch site is proposed (e.g. `Handler::new_async`
  under X-29/`E0603`, or any new runtime API moving values into user
  closures) ⇒ new registry entry + matrix extension in the same PR, and a
  scoping ADR if sema/HIR mode inference is wanted.
- The owner orders expected-type closure-parameter mode inference in frozen
  sema/HIR ⇒ a **new** freeze-lift ADR naming exactly
  `compiler/nexa-sema/src/check.rs` and `compiler/nexa-hir/src/lower.rs`;
  not this ADR, and not a blanket lift.
- Evidence of an ordinary-closure-parameter double-free/leak appears ⇒
  STOP, treat as reproduced-open, amend per §Decision-4.
- Otherwise the deferred remainder may remain deferred indefinitely; it is
  not a debt item with a silently passing status, and the limitation entry
  must keep naming it.

## Non-claims

- Ordinary source-level closure parameters are **not** made owned;
  `ParamMode::Borrow` remains the default.
- No general move/drop-flag proof is claimed; no PD-2/"memory-safe" wording
  upgrade is authorized here; no 13C work (X-29, `nxr-async`, `Handler::new_async`)
  is started or implied.
- No open question is resolved by this ADR; PD-11 consumes no lift here.
