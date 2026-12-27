# Phase 13 — 13A-design (Design + ADR drafts) Report

**Date:** 2026-12-26
**Branch:** `arena/7debe82d-nexa` (HEAD before this session's commits: `3a89fbf`)
**Status:** **PASSED — 13A design and ADR drafting complete; nothing implemented,
nothing accepted, no gate removed, no freeze lifted.**
**Scope:** `docs/architecture/PHASE_13_PLAN.md` §5.13A only.

---

## 1. What this session was (and was not)

Authorized: read the plan's §5.13A and the Core-debt evidence on disk; design
the full-closure path for the four fenced debts; draft narrow per-debt ADRs
(next free identifiers); produce the design document, the report, and one
additive clarity edit to the plan.

Not authorized, and **not done**: any implementation; any change to frozen
crates (`nexa-parser`, `nexa-sema`, `nexa-hir`) — zero edits; moving any ADR
Proposed → Accepted; removing or relaxing any gate/fence/diagnostic; resolving
or rewording any OPEN OQ; any 13 sub-milestone start (13A-impl-1 included);
any release/tag/dependency/marketing action; any PD lift; firing PD-14.

## 2. Verification performed this session (baselines)

| Toolchain | Command recipe | Result | Log |
|---|---|---|---|
| Rust 1.97.0 (MSRV; `/tmp/arena-rust-installed`) | `cargo test --workspace --locked --offline --lib --tests` (via provisioned prefix) | **GREEN — 1,248 passed / 0 failed / 128 suites** (`CARGO_EXIT=0`, 128 `test result:` lines) | `/tmp/baseline_197.log` (ephemeral `/tmp`); counts reproduced here |
| Rust 1.100.1 (`/tmp/rust100`, `RUSTFLAGS`/`RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"`, `-j 2`, doctests included) | `cargo test --workspace --locked --offline -j 2` | **GREEN — 1,318 passed / 0 failed / 164 suites** (`CARGO_EXIT=0`, 164 `test result:` lines; 0 `failed [1-9]` lines; workspace totals match `reports/PHASE_12_REPORT.md` exactly) | `/tmp/baseline_1100.log` |

Both match the declared Phase-12 baselines exactly ⇒ **no per-suite
reconciliation required and no mismatch stop condition fired.** Notes:
`/tmp` is wiped between sessions; toolchain and build directories were
reprovisioned this session (disk headroom checked first: 18 GB free); the
12H 1.100.1 retry evidence carries the same counts; earlier 1.100.1 link
failure history (disk exhaustion) does not recur at the recorded `-j 2`
recipe and is noted only for transparency. The earlier `passed=` awk
mis-parse observed in the first summary line of the 1.100.1 log was
re-computed directly from the log lines (`passed=1318 failed=0`); no
claim here relies on that mis-parsed summary.

Frozen crates: `git diff -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` — **empty**.

## 3. §5.13A scope, read on disk (not invented)

§5.13A authorizes exactly: the four fenced debts (**P0.1** enum-match
double-free/wildcard-partial leaks; **P0.2** owned event leak on successful
generated-closure dispatch; **P0.3** one-shot UI closure environment leak;
**P1.1** partial-move/remainder drop state); per-item exact-drop evidence and
gate updates **only for proven items**; PD-2 wording changes **only per closed
item with owner sign-off**; PD-11 revisit **one narrow freeze-lift ADR per
owning frozen crate, as applicable, never bundled**. Non-goals: no feature
work, no wholesale PD-2 claim, no partial-credit "done". Status risk:
`BLOCKED-PD-11` until the freeze-lift ADRs are approved.

Not in §5.13A (and **not touched**): P1.2/10.5f (ADR-0038), P2/10.5g
(ADR-0039), P2/10.5h (ADR-0040) — all bounded-complete; the State-operation
recursive enum and interior-mutability gates; Copy-only `State::get`;
F-12D-04 (13N); PD-9; `A-12G-07`; the whole 13B–13N range.

## 4. Confirmed debt register (12E §4 re-verified, on disk this session)

No item is `reproduced-open`; none was closed unboundedly; every bounded
closure is backed by a named, executed sanitizer/exact-drop regression.
**Genuinely open remainders found by this design:**

| # | Remainder | Routed to |
|---|---|---|
| 1 | Remainder/projected **reinitialization** after a partial move (write overlapping a moved static path rejected `E0913`; MEMORY_MODEL/CORE_DEBT_PLAN §3.2 require assignment→reinitialize) | ADR-0048 (P1.1) — single rule, reused by P0.3 for captures |
| 2 | Partial (static-field) moves **out of closure-environment captures** (rejected `E0920` in codegen; capture places excluded from the moved-path state machine) | ADR-0049 (P0.3), ordered after ADR-0048 |
| 3 | P0.1 **evidence completion** for nested/remainder shapes + recorded fence ratification (no `reproduced-open` case exists; see below) | ADR-0047 (P0.1) — test+docs only |
| 4 | P0.2 mechanism keyed on `Handler::new` constructor name; **ordinary closure-parameter ownership gated and unreachable today** (no in-tree by-value erased dispatch site outside `Handler::call`; closure-typed calls perform no ownership transfer) | ADR-0050 (P0.2) — dispatch-site registry (lowerer-only), matrix hardening, honest deferral of source-level expected-type inference with explicit revisit trigger |

Fenced-and-retained (listed verbatim in the design doc §7; none removed):
`E0920` State-enum recursive (23 tests), `E0920` interior-mutability (8),
`E0920` State backstops incl. 10.5h's, `E0201` (borrow fences ×2),
`E0801` (clone unsupported shapes + core-profile Handler rejected),
`E0913`/`E0915` (dynamic-index/dereference/`VariantField`/user-`Drop`
negatives incl. `rejects_partial_move_through_dynamic_index`,
`rejects_partial_move_through_user_drop_container`,
`rejects_projected_reassignment_without_preceding_drop`,
`rejects_drop_bearing_dynamic_index_reassignment`), `E0412`,
Copy-only `get`, `E0920.5h` backstop, match-only `VariantField` proof,
conservative branch-join union, the canonical drop-free `for`-iteration
compatibility pattern. `partial_moves_inside_nested_captures_remain_fenced`
is retained/retargeted in 13A-impl-3, never deleted.

## 5. New ADR drafts (ALL Status: Proposed; nothing accepted here)

| ADR | Debt | impl | Frozen files |
|---|---|---|---|
| `docs/decisions/ADR-0047-p0-1-enum-match-evidence-completion.md` | P0.1 | 13A-impl-1 | None (test+docs) |
| `docs/decisions/ADR-0048-p1-1-projected-reinitialization.md` | P1.1 | 13A-impl-2 | None (`lower.rs`/`verify.rs`/`emit.rs` not frozen) |
| `docs/decisions/ADR-0049-p0-3-closure-capture-partial-moves.md` | P0.3 | 13A-impl-3 | None (`emit.rs`/`verify.rs`) |
| `docs/decisions/ADR-0050-p0-2-dispatch-site-owned-transfer.md` | P0.2 | 13A-impl-4 | None (`lower.rs` only) |

All four ADRs carry: exact per-debt decision, exact allowlist (frozen-stage
section present and explicitly **None** where applicable), enumerated gate
narrowings (2 narrowings across 0048/0049; 0047/0050 remove none),
fail-before/pass-after verification gates (ASan+UBSan, LSan for one-shot/dispatch
cases, O0/O2, exact-drop `Probe` counters), revisit criteria, and non-claims.
The fail-before expectation is honest per item (impl-4 records that no new
failing case may exist and treats any such discovery as reproduced-open ⇒
STOP).

## 6. Freeze-lift ledger (PD-11 preserved — zero lifts as designed)

Applicability assessed per debt × per frozen crate (design doc §5): **no 13A
item requires a `nexa-parser`, `nexa-sema` or `nexa-hir` edit.** §13A's
"one narrow freeze-lift ADR per owning crate, as applicable, do not bundle"
is satisfied by zero applicability — not by a blanket opt-out, and not by
bundling. If an impl session proves a frozen edit necessary, it must stop and
either amend its ADR to name the exact frozen file(s) and changes (per owning
crate, unbundled) or report the debt **BLOCKED-PD-11** with the bounded 10.5x
contract retained. The plan's `BLOCKED-PD-11` status-risk line is unchanged;
this downgrade in applicability is recorded in the design doc only; the owner
may reject any or all ADRs and the blocking fallback stands.

**PD-9** unchanged; **PD-14** armed and untouched (see §10); **PD-11** fully
in force for 13A.

## 7. Execution order, dependencies, handoff

Order: **13A-impl-1 (P0.1) → 13A-impl-2 (P1.1) → 13A-impl-3 (P0.3) →
13A-impl-4 (P0.2)**. Edges: impl-3 depends on impl-2 (single shared
reinitialization rule; without accepted ADR-0048, capture reinit stays
fail-closed — recorded, not smuggled). impl-1/impl-2/impl-4 independent;
impl-4 recommended last (mechanism/policy risk). Each session: accepts only
its own ADR (Proposed→Accepted, owner-authorized, recorded); implements
strictly within the allowlist; fail-before/pass-after evidence mandatory;
gate removal only after the matrix passes and only the named gate; both
baselines re-verified at head or explained per-suite delta; per-suite test
delta reconciled; ends with its report; may not start any other
sub-milestone. Binding handoff rules are design doc §6.2; the 13A closure
review (registers + per-item PD-2 amendments) is a separate future
owner-commissioned session, not pre-authorized here.

## 8. Expected gate removals (complete, enumerated)

Only two narrowings are authorized anywhere in 13A, both conditional on
green evidence: (1) verifier write-overlap `E0913` for static full-overwrite/
prefix/root reinitialization (ADR-0048; test rewritten in place; all dynamic/
deref/`VariantField`/user-`Drop`/partial-overlap write rejections stay);
(2) capture partial-move `E0920` narrowed to the unsupported remainder
(ADR-0049; supported set = static Field paths, no user-`Drop` strict
containers). ADR-0047 and ADR-0050 remove zero gates. Everything else in the
fence ledger (§4) is retained verbatim; 10.5h's `E0920.5h` backstop is
untouched; no fence is removed wholesale.

## 9. Test strategy and reproducer corpus

Design doc §8 enumerates the reused repro reports (`PHASE_09_9B1D_*`,
`PHASE_09_9B1B_*`, `PHASE_09_9B2_IMPL_B` §12, `PHASE_09_9B1E_IMPL_A` §4.6,
`PHASE_09_9B1F_IMPL_B` §12, `PHASE_09_9B6B`, `PHASE_10_5B…H`,
MIR `ownership_path_tests`) and the sanitizer discipline (O0+O2, ASan+UBSan,
LSan for one-shot/dispatch cases, exact-drop counters, panic/abort exemption
per `MEMORY_MODEL.md` §4, no global LSan disablement, UI arena suppressions
scoped). Verifier-negative policy: negatives are extended, never weakened;
the two superseded negative tests are rewritten in place to the narrowed
semantics, additions-only elsewhere.

## 10. F-12D-04 / PD-14 — escalation preserved, not fired

13A touches no parser file, diagnostic path, recursion limit or depth
counter. **F-12D-04 remains Medium, Deferred, owned by `compiler/nexa-parser`,
with PD-14 triggers (1–4) armed and un-fired** — dispositions identical to
`SECURITY_REVIEW.md` §4.1. Recorded interaction: a believed-necessary parser
change in any 13A item routes to a PD-11 narrow-lift evaluation for that
specific change — never to a PD-14 evaluation, and never to an F-12D-04
closure; 13N remains F-12D-04's only home. No 13A item weakens, rewords or
re-scopes any PD-14 trigger.

## 11. PD-2 / B-1 / registers

PD-2 stays fenced as recorded; per-item revisiting requires owner sign-off
and a recorded PD amendment after the item closes with evidence. **B-1 stays
open** until all four debts close with evidence. `KNOWN_LIMITATIONS.md` is
updated in place only by impl sessions (P0.1 entry at impl-1; P1.1 at impl-2;
P0.3 at impl-3; P0.2 at impl-4) — each confined to its entry.
`SECURITY_REVIEW.md` unchanged now; impl/closure sessions add findings in
PD-3 format if any appear (none expected; none claimed).
`UNSAFE_INVENTORY.md` unchanged (no `unsafe` anywhere in the design; none
planned). `deny.toml` untouched; its 2027-12-25 expiry still forces 13L.
`COMPATIBILITY_MATRIX.md` untouched.

## 12. OPEN OQs preserved

No open question is resolved, narrowed, reworded, scheduled or claimed by
this session — including (non-exhaustively) `OQ-RND-05`, `OQ-ANI-03`, `X-29`,
`OQ-EDT-01/02`, `OQ-PLG-01/02`, `OQ-A11Y-*`, `OQ-REC-01/02`, `OQ-REG-*`,
`OQ-PKG-01`, all `OQ-UI-*`, `OQ-PRV-01`, `A-12G-07`, `E0846`, `E0847`.
13A-impl sessions may update `OQ-UI-*`/`E0920` docs **only** for proven
closures, in place.

## 13. Boundary with later sub-milestones (no overclaim)

13A unblocks **UI prerequisites only** and only the ownership-related ones:
a sound P0.2 dispatch mechanism is a precondition for any future
`Handler::new_async` design review; P0.3 capture completion removes a
documented UI ergonomics fence. **No 13C item is advanced**: pending futures
(needs 13B reactor + timers/IO), TextField (`OQ-RND-05`), transitions
(`OQ-ANI-03`), async handlers (`X-29`, `E0603`, `nxr-async` profile) remain
exactly as gated. **13B unaffected** (no reactor/TLS/WebSocket dependency in
either direction; narrative ordering only). 13D–13N untouched. No claim of
renderer, platform, performance, certification, or production readiness is
made or implied; no comparative language anywhere.

## 14. Deliverables (all in this commit)

1. `docs/architecture/PHASE_13_13A_DESIGN.md` — full design (§§1–16).
2. `docs/architecture/PHASE_13_PLAN.md` — **one additive clarity bullet** in
   §5.13A pointing at the design doc; no technical change; the
   `BLOCKED-PD-11` risk line is verbatim; no gate/edge/priority touched.
3. `docs/decisions/ADR-0047-p0-1-enum-match-evidence-completion.md` (Proposed).
4. `docs/decisions/ADR-0048-p1-1-projected-reinitialization.md` (Proposed).
5. `docs/decisions/ADR-0049-p0-3-closure-capture-partial-moves.md` (Proposed).
6. `docs/decisions/ADR-0050-p0-2-dispatch-site-owned-transfer.md` (Proposed).
7. This report.

## 15. Risks and honest fallbacks

- Extended enum matrix (impl-1) reproduces a defect ⇒ P0.1 reported
  `reproduced-open`; fix only under an amended ADR; no silent widening.
- Reinitialization (impl-2) proves to need frozen sema/HIR ⇒ amend ADR-0048
  with exact files or report **BLOCKED-PD-11**; bounded 10.5e contract retained.
- Capture reinit (impl-3) without accepted ADR-0048 ⇒ stays fail-closed
  (E0913/`E0920` unchanged for those writes); never a second reinit rule.
- P0.2 (impl-4) reveals an in-tree by-value dispatch site unreachable under
  the registry rule ⇒ §Decision-4 of ADR-0050: amend with the two frozen
  files (`check.rs`, `lower.rs` only) or record **BLOCKED-PD-11**; bounded
  10.5c contract retained.
- Registry conversion not behavior-preserving ⇒ impl-4 STOP.
- Baseline mismatch in any impl session ⇒ explained per-suite delta or STOP.
- All four blocked-PD-11 (each by its own fallback) ⇒ 13A reports BLOCKED
  honestly; RC wording stays fenced; phase continues at owner's discretion.

## 16. Non-claims (preserved)

Nothing here is implemented, built, benchmarked, fuzzed or shipped. No PD is
lifted. No claim that any debt is closed is made by this session. No
"memory-safe language", no parity, no performance, no platform/device, no
accessibility, no production-readiness, no "replaces Flutter/Kotlin" claim is
made or implied. `v0.1.0-rc.1` (source-only; declared head `9d9814b`) is
untouched and unaffected. OQs stay OPEN exactly as recorded. F-12D-04 stays
Medium/Deferred with PD-14 armed. The plan and the RC remain the only
published artifacts.

## 17. Next steps / handoff to the owner

1. Review this report + `docs/architecture/PHASE_13_13A_DESIGN.md` + the
   four ADR drafts. Approve, amend, or reject per ADR.
2. Confirm the zero-freeze-lift outcome (§6) or order specific narrow
   per-crate freeze-lift ADRs (unbundled, one owning crate each).
3. Confirm or reorder 13A-impl-1..4; each session is individually
   commissioned and individually gated (Proposed→Accepted there only).
4. PR #49 remains **OPEN** (merge unaffected by this session); branch
   protection on `main` (W11-G4) remains an owner action, unverifiable here.
5. On approval, **13A-impl-1 is the next session** — explicitly not started
   here.

## 18. Commit and CI record

- Commit: this report's commit on `arena/7debe82d-nexa` (single docs commit
  carrying all deliverables in §14, per the per-step docs+report-in-one-commit
  gate); pushed to `origin/arena/7debe82d-nexa`; no force-push; no history
  rewrite; RC tag untouched.
- CI at this head (`69bb20d`, `arena/7debe82d-nexa`): **green, observed after
  push** — `gh pr checks 49` exit 0; `Nexa CI` run `52140879883`
  (`completed/success`), `Nexa Release Gates` run `52140880069`
  (`completed/success`); Android 9G Integration run `52140884777`
  `completed/success`; `OQ-1 Rust Toolchain Provisioning Gate` pass;
  `Sanitizers (generated-C ASan/UBSan/LSan harnesses)` pass; `Supply chain`
  and `Reproducibility` pass; `OQ-3 Android NDK r30 Experiment 9A` skipping
  (by design, not a failure).
- This CI-record update is a docs-only follow-up commit; no deliverable
  content changed (§§1–17 unchanged in substance).
