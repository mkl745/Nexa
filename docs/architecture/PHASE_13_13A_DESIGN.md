# Phase 13A Design — Core debts full closure (design + ADR drafts only)

**Date:** 2026-12-26
**Status:** Design and ADR drafting complete. **No implementation, no gate
removal, no ADR acceptance, no frozen-crate edit is authorized or performed by
this document or by this session.** Acceptance of each ADR happens only inside
its own 13A-impl session, per debt. Phase 13A (13A-impl-1..4) must not start
until the owner approves this design and the four ADR drafts.
**Branch:** `arena/7debe82d-nexa` (HEAD at time of writing: `3a89fbf`)
**Scope authority:** `docs/architecture/PHASE_13_PLAN.md` §5.13A only. This
document invents no additional debt, feature, or phase boundary.

---

## 1. What §5.13A authorizes (read on disk, reproduced)

The keystone sub-milestone, verbatim from the plan §5.13A
(`docs/architecture/PHASE_13_PLAN.md`):

> **Scope (bounded).** Close the four fenced Core debts tracked in
> `docs/compiler/CORE_DEBT_PLAN.md`: **P0.1** (enum `match` on non-Copy
> payloads — double-free on drop + owned wildcard/partial leaks; ADR-0034
> covers the narrow match arm only), **P0.2** (owned event leaked on
> successful closure dispatch), **P0.3** (one-shot UI closures leak their
> captured environment after last dispatch), **P1.1** (partial-move drop
> state). Expand the memory-safety wording **only** for each item closed …
> Keep the transition gates: E0920 sites are removed **per item**, never
> wholesale; `OQ-UI-*`/`E0920` docs are updated as items close. **Revisit
> PD-11** with one narrow freeze-lift ADR per owning crate (parser/sema/HIR
> as applicable per item — do not bundle).
>
> **Dependencies.** Owner approval of the freeze-lift ADRs (recorded as PDs
> or ADR acceptances). No code runs ahead of them.
>
> **Exit gates.** (1) Per-item exact-drop/leak evidence (pre-image counters
> at zero, sanitizer-clean generated C); (2) both baselines green; new
> regression tests fail pre-fix/pass post-fix per item; (3) E0920 fence list
> updated only for proven items; (4) `KNOWN_LIMITATIONS.md` updated in
> place; (5) SECURITY_REVIEW.md register updated; (6) CI green with run ids.
>
> **Non-goals.** No language feature work; no PD-2 wholesale claim; no
> partial-credit milestone marked "done".
>
> **Status risk.** `BLOCKED-PD-11` until the freeze-lift ADRs are approved.

Everything in this document is a design for those four debts and nothing
else. In particular, **P1.2 / 10.5f, P2 / 10.5g (ADR-0039) and P2 / 10.5h
(ADR-0040) are bounded-complete and are explicitly NOT 13A scope; no ADR is
drafted for them, and no 13A-impl session may touch them.**

## 2. Inputs and verification performed this session

| Item | Result |
|---|---|
| Rust 1.97.0 (`MSRV`, `--lib --tests`) | **GREEN — 1,248/0/128** (`CARGO_EXIT=0`; 128 `test result:` lines; `/tmp/baseline_197.log`) |
| Rust 1.100.1 (`--workspace`, doctests included, `RUSTDOCFLAGS`/`RUSTFLAGS` bfd recipe per 12B/12H, `-j 2`) | **GREEN — 1,318/0/164** (`CARGO_EXIT=0`; 164 `test result:` lines; `passed=1318 failed=0`; 0 `failed [1-9]` lines; `/tmp/baseline_1100.log`) |
| Baselines vs `reports/PHASE_12_REPORT.md` | Match exactly (1,248/0/128 and 1,318/0/164). No delta ⇒ no stop condition |
| Frozen crates diff (`compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir`) | Empty (design session; zero frozen edits made or authorized here) |
| `docs/decisions/` free ADR numbers | ADR-0047…ADR-0050 are the next free identifiers (ADR-0046 is the highest committed) |

Reading performed on disk: `PHASE_13_PLAN.md` §5.13A; `PHASE_12_DECISIONS.md`
(PD-2, PD-11); `CORE_DEBT_PLAN.md`; `PHASE_12_12E_REPORT.md` §4 (debt
matrix); `MEMORY_MODEL.md` §§1, 1.1, 4; `KNOWN_LIMITATIONS.md` (P0.1, State
non-Copy set/replace/with, Non-Copy State::update sections); `SECURITY_REVIEW.md`
(F-12D-04/PD-14, F-12D-03); ADRs 0034–0040; `KNOWN_LIMITATIONS.md` fence
inventory; generated-C emit sites for the capture-partial-move `E0920`
(`compiler/nexa-codegen-c/src/emit.rs`), the State set/replace partial-move
`E0920`, the MIR verifier moved-path rules (`compiler/nexa-mir/src/verify.rs`),
the HIR local/capture representations (`compiler/nexa-hir/src/ir.rs`), and the
sema closure-call argument checking (`compiler/nexa-sema/src/check.rs`).

## 3. Confirmed debt register: closed vs fenced vs genuinely open

The word **closed** below always means *closed-with-evidence, bounded, per
12E §4* — never closed unboundedly. 12E re-verified this by executing the
named tests; nothing in this table is inferred from design text.

| Debt | Bounded contract (closed, evidence) | What remains open / fenced | 13A disposition |
|---|---|---|---|
| **P0.1** enum-match ownership | Ordinary matches of non-Copy `Option`/`Result`/user-enum payloads: borrowed-mode scoping, owned-transfer on selection, wildcard/unbound/partial remainders dropped exactly once, guards, `E0201` borrow fences. Evidence: `enum_match_ownership.rs::option_result_match_matrix_is_sanitizer_clean_with_exact_drops` (O0/O2, ASan+UBSan, LSan, `DDDDDD`) | (a) `E0920` recursive State-enum gate on State ops — **fence, retained** (State feature work, not 13A); (b) `E0920` interior-mutability State gate — **fence, retained**; (c) `E0201` borrowed-payload materialization/escape — **fence, retained** (correct by design); (d) remainder **reinitialization** (write back to a moved remainder) — **open**, routed to ADR-0048 (P1.1); (e) branch-join union — **conservative by design**, retained; (f) dynamic-index/`Deref` payload moves — **fail-closed**, retained | **13A-impl-1 (ADR-0047): evidence completion + fence ratification.** No compiler change; the one open *code* remainder is (d), owned by the P1.1 ADR so 13A has a single reinitialization rule, not two divergent ones |
| **P0.2** owned event on generated-closure dispatch | Drop-needing event transferred into the marked `Handler::new` callback drops exactly once (ignored/observed/forwarded); stale/rejected keeps runtime drop. Evidence: `native_tests.rs::generated_owned_event_parameters_drop_exactly_once_at_o0_and_o2` (O0/O2, ASan+UBSan, LSan, `EEE`) | (a) ordinary closure-parameter ownership — **gated, not reachable today** (no by-value erased dispatch site outside `Handler::call`; `check_typed_call` performs no ownership transfer across closure-typed calls); (b) mechanism keys on the `Handler::new` constructor name — fragile to future dispatch sites; (c) Handler-environment retention/destruction is a separate, correct path — untouched | **13A-impl-4 (ADR-0050): convert the mechanism to a dispatch-site registry (lowerer-only), harden the matrix, record the deferred expected-type inference with an explicit revisit trigger.** No frozen-crate edit; ordinary closure parameters stay `Borrow` by design |
| **P0.3** one-shot UI closure environments | `UiStateSlot` / `State::with` / `State::update` environments carry per-capture `._ownedN` bits; complete-capture moves clear bits; consumed environments drop exactly once (fresh/skipped initializer, normal and early return). Evidence: `state_one_shot_cleanup.rs::one_shot_state_closures_drop_fresh_skipped_moved_and_remaining_captures` (LSan) | **(a) partial (static-field) moves out of a capture** — rejected `E0920` (`emit.rs` capture-partial-move site); place rooted at env deref is excluded from the P1.1 moved-path state machine — **this is the open P0.3 remainder**; (b) partial moves through `Index`/`Deref`/`VariantField`/user-`Drop` in captures — **fail-closed**, retained; (c) persistent Handler/hook environments — runtime-owned by design, untouched | **13A-impl-3 (ADR-0049): per-leaf capture ownership bits + route capture-rooted static paths through the ordinary moved-path verifier rules.** Depends on ADR-0048 (reinitialization reuse) or stays fail-closed until 0048 lands |
| **P1.1** partial-move remainder cleanup | Static `Field` paths from owned non-`Drop` aggregates: disjoint siblings, moved-path overlap rejected on use/drop, branch-join conservative union, whole-local remainder drop, codegen per-leaf bits, async-frame cancellation parity. Evidence: `partial_move_cleanup.rs::partial_move_remainder_cleanup_is_exact_and_sanitizer_clean_at_o0_and_o2`; MIR `ownership_path_tests` (4 accept / 18 reject) | **(a) projected reinitialization** — a write overlapping a moved path is rejected `E0913` (`rejects_write_overlapping_a_moved_static_field`); MEMORY_MODEL/CORE_DEBT_PLAN §3.2 require assignment-to-path to reinitialize — **this is the open P1.1 remainder**; (b) dynamic-index/`Deref`/`VariantField`/user-`Drop` partial moves — **fail-closed**, retained; (c) enum `VariantField` reinitialization — retained (match-only proof); (d) whole-value restore of partially moved enum remainders — not supported, retained | **13A-impl-2 (ADR-0048): static-field projected reinitialization** (verifier split of the overlap rule; lowering accepts full-overwrite writes; codegen drops still-owned leaves → store → re-set leaf bits; branch joins unchanged) |
| **P1.2 / 10.5f** (owned reassignment) | Closed bounded (ADR-0038) | out of 13A | **Not 13A. Do not touch.** (P1.1 reinit composes with, but does not modify, the P1.2 old-value-drop contract) |
| **P2 / 10.5g** (`.clone()`) | Closed bounded (ADR-0039) | `E0801` unsupported shapes retained | **Not 13A. Do not touch.** |
| **P2 / 10.5h** (non-Copy `State::update`) | Closed bounded (ADR-0040) | recursive State-enum/interior-mutability `E0920` retained | **Not 13A. Do not touch.** |

**Reading rule for the table.** Nothing is `reproduced-open` as of this
design; three concrete open remainders exist (P0.1-routed-to-P1.1 (d), P0.3
(a), P1.1 (a)) plus one recorded deferral (P0.2 (b) mechanism + ordinary
closure parameters). The 13A-impl sessions must close exactly those, with
fail-before/pass-after evidence; they may not close anything else.

## 4. Per-debt ADR drafts (Status: Proposed — nothing accepted here)

Four ADRs were drafted this session; **all carry `Status: Proposed`** and
authorize nothing until 13A-impl acceptance, per debt:

| ADR (file in `docs/decisions/`) | Debt | 13A-impl session | Frozen-stage allowlist | Disposition of fences |
|---|---|---|---|---|
| `ADR-0047-p0-1-enum-match-evidence-completion.md` | P0.1 | **impl-1** | **None** (test + docs only) | None removed; `E0920` State-enum, `E0920` interior-mutability, `E0201`, `E0913`/`E0915`, `E0412`, State backstop all retained verbatim |
| `ADR-0048-p1-1-projected-reinitialization.md` | P1.1 | **impl-2** | **None** (the touched files — `verify.rs`, `lower.rs`, `emit.rs` — are not frozen under PD-11) | Verifier write-overlap `E0913` **narrowed** for the static full-overwrite/prefix/root case; `rejects_write_overlapping_a_moved_static_field` rewritten in-place to the new accept/reject matrix (never deleted); dynamic/`Deref`/`VariantField`/user-`Drop`/partial-overlap write rejections stay |
| `ADR-0049-p0-3-closure-capture-partial-moves.md` | P0.3 | **impl-3** | **None** (`emit.rs`, `verify.rs`) | Capture partial-move `E0920` **narrowed** to the unsupported remainder (`Index`/`Deref`/`VariantField`/user-`Drop`/borrowed roots); removal only after the matrix passes; nested-capture fenced test retargeted, not deleted; depends on ADR-0048 ordering |
| `ADR-0050-p0-2-dispatch-site-owned-transfer.md` | P0.2 | **impl-4** | **None** (`lower.rs` only) | None removed; `ParamMode::Borrow` default retained by design; Handler runtime drop path untouched; `X-29`/`A-12G-07` stay OPEN |

Design notes that constrain the drafts:

1. **Why P0.1 got an evidence ADR rather than a compiler change.** The 12E
   matrix shows no `reproduced-open` P0.1 case. The open items in the P0.1
   class are (i) the State-operation gates — retained, not 13A; (ii) the
   `VariantField` match-only proof — retained; (iii) remainder
   reinitialization — which ADR-0048 owns **once** so two ADRs never define
   competing reinitialization semantics. ADR-0047 therefore completes the
   sanitizer/exact-drop evidence for nested/remainder shapes and ratifies
   the fence ledger in `KNOWN_LIMITATIONS.md`, with a binding
   fail-before/stop-and-amend protocol if any extended case reproduces a
   defect (then P0.1 is reported `reproduced-open` and a fix must come by
   amended ADR — never silently).
2. **Why P0.2 did not get a frozen-crate generalization.** Source-level
   expected-type closure-parameter mode inference in `nexa-sema`/`nexa-hir`
   would have no reachable in-tree by-value dispatch site to attach to (see
   §3, P0.2 row (a); `check_typed_call` performs no ownership transfer
   across closure-typed calls). Lifting the freeze for speculative
   inference would invert the burden of proof the freeze exists to
   enforce. ADR-0050 instead (a) makes the existing ADR-0035 mechanism
   dispatch-site-driven (one registry, one current entry), (b) hardens the
   evidence matrix, (c) records the deferred inference with its own revisit
   trigger, and (d) defines the stop-and-amend path should a real site
   appear. This is the honest maximum authorized by §5.13A and by evidence.
3. **P0.3 depends on P1.1's reinitialization rule.** ADR-0049 reuses the
   ADR-0048 write semantics for capture leaves; if ADR-0048 is not accepted
   before `13A-impl-3`, capture reinitialization stays fail-closed and this
   is recorded — never a second implementation.
4. **One reinitialization rule per tree, two consumers.** ADR-0048 defines
   the only reinitialization semantics; ADR-0049 applies it to capture
   roots. Neither authorizes `VariantField` or dynamic-index reinit.
5. **Interaction with P1.2 (ADR-0038).** Composed, not modified: P1.2 owns
   still-initialized old-value destruction; ADR-0048 owns already-moved
   target installation (dropping only the still-owned remainder first).

## 5. Freeze-lift ledger (PD-11 preservation record)

§5.13A asks for "one narrow freeze-lift ADR per owning crate (parser/sema/HIR
as applicable per item — do not bundle)". Applicability, honestly assessed:

| Frozen crate | Debt | Freeze-lift consumed by this design? |
|---|---|---|
| `compiler/nexa-parser` | any | **No — none, for any 13A item.** No diagnostic-path or grammar change exists in any of the four debts' 13A scopes |
| `compiler/nexa-sema` | P0.1 / P0.2 / P0.3 / P1.1 | **No.** ADR-0050 defers expected-type inference; no 13A item needs a sema edit |
| `compiler/nexa-hir` | P0.1 / P0.2 / P0.3 / P1.1 | **No.** `HirLocal.mode`/`HirParam.mode` representations are reused as-is by the current mechanisms; no HIR edit is needed |
| `compiler/nexa-mir` | all four | **Not frozen** (PD-11 names parser/sema/HIR only). Edits are scoped per ADR (`lower.rs`, `verify.rs`) |
| `compiler/nexa-codegen-c` | all four | **Not frozen.** Edits scoped per ADR (`emit.rs`) |
| `runtime/nexa-ui` | P0.2 (re-run only) / P0.3 | **Not frozen.** No source edit planned (P0.2 re-runs existing ABI tests; P0.3 edits are compiler-side) |

**Consequences recorded for the plan reconciliation (§12 below):**

- PD-11 remains **fully in force** for 13A as designed. The plan's
  `BLOCKED-PD-11` risk status for 13A is *downgraded to "no freeze lift
  required as designed; owner approval of the four Proposed ADRs still
  prerequisite afore any code"*. The phrase "owner approval of the
  freeze-lift ADRs" in §5.13A Dependencies is satisfied by owner approval of
  the four ADRs themselves.
- If any 13A-impl session proves a frozen-stage edit is necessary, the
  session stops and either amends its ADR to name the exact frozen file(s)
  and changes (a new narrow lift, per the owning crate — never bundled) or
  reports the debt `BLOCKED-PD-11` with the bounded contract retained.
  **No 13A-impl session may edit a frozen file without an accepted ADR
  naming it.**
- F-12D-04 (parser recursion depth; Medium; PD-14) is **not touched** by
  any 13A item; it remains Medium, deferred, with PD-14 escalation triggers
  armed. See §11.

## 6. Execution order, dependencies, and handoff rules

### 6.1 Order

```
13A-impl-1  P0.1 evidence completion + fence ratification   (ADR-0047)  ──┐
13A-impl-2  P1.1 static projected reinitialization          (ADR-0048)  ──┼── all prerequisites: owner approval of this design + the four Proposed ADRs
13A-impl-3  P0.3 capture partial moves                      (ADR-0049)  ──┤   (this session: none approved)
13A-impl-4  P0.2 dispatch-site registry + matrix hardening  (ADR-0050)  ──┘

Dependency edges:  impl-3 → impl-2 (reinitialization reuse; if impl-2 not accepted, impl-3 ships without capture reinit — recorded, not smuggled).
  impl-1, impl-2, impl-4 are mutually independent; impl-4 is recommended last (highest policy risk: mechanism change; keep the harness warm first).
  impl-1 is recommended first (no code; establishes the per-session verification harness and baseline reconciliation rhythm).
```

### 6.2 Per-session handoff rules (binding on every 13A-impl session)

1. **One debt per session; that session accepts only its own ADR**
   (Proposed → Accepted), by explicit owner authorization recorded in its
   report. No ADR is accepted in any other session; no other debt may start.
2. Implement **strictly within the recorded allowlist**. Any path outside it,
   or any frozen-stage need, is a stop-and-amend event (new narrow ADR or
   BLOCKED), never an implicit widening.
3. **Fail-before / pass-after evidence is mandatory per item** (ASan+UBSan,
   LSan enabled for isolated one-shot/dispatch cases; exact-drop `Probe`
   counters; O0 and O2 for generated-C ownership cases). Tests that already
   pass pre-fix are recorded as such — no invented failing case.
4. **Gate removal only after the matrix passes**, and only the gate(s) the
   ADR names; never wholesale E0920/E0801; retained fences re-executed and
   shown green in the report.
5. **Both baselines re-verified at the session head** (1.97.0: 1,248/0/128;
   1.100.1: 1,318/0/164 with doctests, current bfd recipe) or an explained
   per-suite delta; any unexplained mismatch blocks completion. Test counts
   change only by addition, explained per suite.
6. **Per-item PD-2 wording** may be revisited only with owner sign-off and a
   recorded PD amendment naming the closed debt; no wholesale claim; the
   `B-1` register item stays open until all four debts close with evidence.
7. Each session ends with its report (`reports/PHASE_13_13A{1..4}_*_REPORT.md`);
   **no session may start the next sub-milestone (13B, 13C, …)**. 13A-impl
   sessions report; they do not close Phase 13.
8. Commit discipline unchanged: docs + tests + source in separately reviewable
   commits; push only to `arena/7debe82d-nexa`; never force-push, never
   rewrite shared history; no release action; no tag; no OQ resolution; no
   dependency addition.

### 6.3 Session boundaries and double-locks

- 13A-impl-1 may not remove or reword any fence; its sign-off wording in
  `KNOWN_LIMITATIONS.md` is evidence-only.
- 13A-impl-2 narrows one verifier diagnostic site; if the reinitialization
  rule cannot be made to keep every other negative green, stop — the
  fail-closed boundary wins over the milestone.
- 13A-impl-3 narrows one codegen `E0920` site; the unsupported remainder
  (dynamic/deref/variant/user-`Drop`) keeps the exact diagnostic text.
- 13A-impl-4 removes no fence; if the registry conversion is not
  behavior-preserving on the existing 10.5c matrix, stop.
- After 13A-impl-4, the 13A **closure review** is a separate owner-commissioned
  session (not pre-authorized): it re-runs everything, updates the 13A
  registers (`KNOWN_LIMITATIONS.md`, `SECURITY_REVIEW.md`), and only then may
  the per-item PD-2 amendments be recorded.

## 7. Expected gate removals — complete enumerated list

This is the exhaustive list of gate changes authorized across 13A. **Any gate
not named here stays verbatim.**

| Gate / negative | Where | ADR | Action | Precondition |
|---|---|---|---|---|
| Verifier write-overlap on static `Field` paths (`use or drop of … overlaps previously moved path …` emitted for writes) | `nexa-mir/src/verify.rs` + `rejects_write_overlapping_a_moved_static_field` test | 0048 | **Narrowed**: full-overwrite/prefix/root static writes on non-`Drop`-strict-container paths reinitialize; remaining overlaps unchanged | impl-2 matrix green at O0/O2/ASan/UBSan/LSan |
| Capture partial-move `E0920` (`partial moves from a closure-environment capture remain unsupported`) | `nexa-codegen-c/src/emit.rs` (operand-move site) + capture-rooted place handling | 0049 | **Narrowed**: fires only for `Index`/`Deref`/`VariantField`/user-`Drop`/borrowed-root capture moves | impl-3 matrix green; ADR-0048 accepted or capture reinit recorded fail-closed |
| All other gates | everywhere | — | **None removed or reworded**: `E0920` State-enum recursive gate (23 tests), `E0920` interior-mutability (8), `E0920` State set/replace/update backstops incl. 10.5h backstop, `E0201`, `E0801` (ordinary clone unsupported shapes; `native_tests::handler_typed_component_in_core_profile_rejected_with_e0801`), `E0913`/`E0915` dynamic-index/dereference/`VariantField`/user-`Drop` negatives, `E0412`, Copy-only `State::get`, E0920 `get_clone` cases, State `update` recursive gate, recursive `partial_moves_inside_nested_captures_remain_fenced` (retargeted — never deleted) | — |

No gate is removed in 13A-impl-1 or 13A-impl-4. No `E0920` site is removed
wholesale. The `state_enum_gate`, `state_interior_gate`, `enum_match_ownership`,
`partial_move_cleanup`, `owned_reassignment`, `state_one_shot_cleanup`,
`state_update_noncopy`, `ordinary_clone`, `native_tests` and
`handler_abi_smoke` suites must remain green in every 13A-impl session.

## 8. Test strategy and reproducer corpus (reuse, do not reinvent)

| Source report / fixture | Used by | Purpose |
|---|---|---|
| `reports/PHASE_09_9B1D_CLEANUP_REPORT.md` + `PHASE_09_9B1D_OPTION_RESULT_PROBE.md` | impl-1, impl-2 | Historical `Holder`/Option-Result double-free reproducer shapes; exact sanitizer commands (`ASAN_OPTIONS=detect_leaks=1`) and O0/O2 matrices to copy for the new fixtures |
| `reports/PHASE_09_9B1B_OPTION_RESULT_PROBE.md` / 9B.1d probes | impl-1 | Guard-failure/scrutinee-preservation and borrowed-payload exact-drop assertions |
| `reports/PHASE_09_9B2_IMPL_B_REPORT.md` §12 | impl-4 | Canonical 9B.2 Handler `String::from("x")` reproducer; stale vs successful dispatch drop accounting |
| `reports/PHASE_09_9B1E_IMPL_A_REPORT.md` §4.6 | impl-2 | `Holder { name: String }` partial-move/remainder reproducer for reinitialization and remainder-drop-after-overwrite |
| `reports/PHASE_09_9B1F_IMPL_B_REPORT.md` §12 | impl-2 (compose) | P1.2 `MutRef`/static-field old-value reassignment matrix; overlap boundary used to keep P1.2 regressions green |
| `reports/PHASE_09_9B6B_REPORT.md` | impl-3 | Async-frame cancellation and end-to-end ASan matrix style for the capture-leaf bits (cancellation drops still-owned leaves once) |
| `reports/PHASE_09_9B2_IMPL_A_REPORT.md`, `PHASE_09_9B1F_IMPL_A_REPORT.md` | impl-3 | One-shot environment / `with`-`update` LSan configurations and the UI-arena leak-suppression scope rules (never globally disable LSan) |
| `reports/PHASE_10_5B…H_REPORT.md` §2/§4 | all impl sessions | Per-debt implementation mechanics and allowlist-compliance checklists to mirror |
| `compiler/nexa-mir/src/verify.rs` `ownership_path_tests` (22 tests) | impl-2, impl-3 | Extended (not weakened) with accept cases for full-overwrite static reinit and capture-rooted static paths; rejects retained |

Sanitizer discipline (binding): generated-C cases run at **O0 and O2**;
**ASan+UBSan** always; **LSan enabled** for isolated one-shot/dispatch
cases; exact-drop `Probe` counters assert drop **counts**, not just absence
of reports; allocator-failure paths are not in scope; panic/abort cleanup
remains exempt per `MEMORY_MODEL.md` §4 and may not be claimed.

## 9. What closing each debt does — and does not — allow claiming

- **Per-item closure (after impl evidence + owner PD amendment):** the
  specific named shapes (P0.1 evidence matrix; P1.1 static reinit; P0.3
  static capture partial moves; P0.2 dispatch-registry mechanism) may drop
  from the fenced-remainder list in `KNOWN_LIMITATIONS.md`, with a matching
  `SECURITY_REVIEW.md`/register update at the closure review.
- **Never implied by 13A:** a Rust-equivalent memory-safety claim (PD-2 is
  per-item with owner sign-off only); State enum/interior-mutability support
  (gates stay); general closure-parameter ownership (deferred); dynamic-index
  or dereference partial moves; enum `VariantField` reinit; `B-1` closure;
  `OQ-*` resolution of any kind; `X-29` or `A-12G-07` progress; a release,
  tag, or renderer claim.

## 10. Boundary with later sub-milestones (no overclaiming)

- **13B (backend scale):** 13A does not depend on 13B and does not unblock
  any 13B gate (reactor, TLS, WebSocket). Narrative ordering only: the
  release story prefers 13A green first. No 13B artifact is touched here.
- **13C (UI/UX gaps):** 13A may unblock **prerequisites only**, and only the
  ownership-related ones: a sound P0.2 dispatch mechanism is a precondition
  for any future `Handler::new_async` design review, and P0.3 capture
  completion removes a documented UI ergonomics fence. 13C items themselves
  remain gated exactly as the plan records them: pending futures (needs 13B
  reactor), TextField/`OQ-RND-05`, transitions/`OQ-ANI-03`, async handlers
  (**X-29**, `E0603`, `nxr-async` profile) — none of these is advanced by
  13A, and none may be claimed afterward without their own evidence.
- **13N / F-12D-04:** unaffected; see §11.
- **B-1:** stays open until all four debts close with evidence under the
  per-session rules above; then a separate owner-commissioned closure review
  decides the register wording.
- **PD-2:** revisitable per item only, with owner sign-off; the Phase-13
  non-claims (§11 of the plan) are untouched.
- **PD-9 / A-12G-07 / E0846 / deny.toml 2027-12-25 expiry / W11-G1..G6:**
  all unchanged and out of 13A.

## 11. F-12D-04 / PD-14 interaction record (escalation preserved, not fired)

13A touches **no parser file**, no diagnostic path, no recursion limit, and
no depth counter. F-12D-04 (parser recursion depth; Medium; Deferred;
owner: `compiler/nexa-parser`, frozen) therefore remains exactly as recorded
in `SECURITY_REVIEW.md` §4.1:

- Disposition **Deferred** stands; Medium stands; **no PD-14 escalation
  trigger is fired by this design**, and none is fired, weakened, or
  reworded by any 13A item: (1) abort reachable from non-crafted input —
  not established; (2) silent acceptance or wrong result — not established;
  (3) soundness/ownership impact — 13A items *repair* ownership edges, they
  do not create parser-visible effects; (4) DoS on a supported long-running
  surface — not established.
- The only structural interaction to record: if any 13A-impl session believes
  a needed change lives in `compiler/nexa-parser` (expected: never), the
  correct response is a **PD-11** narrow lift evaluation for that specific
  change — **not** a PD-14 evaluation, and not an F-12D-04 closure. PD-14
  and PD-11 are separate instruments; 13A uses (at most) PD-11, and this
  design uses zero of it (§5).
- 13N remains the only scheduled home for F-12D-04; this design neither
  starts nor schedules it.

## 12. Plan reconciliation (additive edit to PHASE_13_PLAN.md only)

The plan file receives **one additive clarifying pointer** in §5.13A naming
this design document and the four Proposed ADRs; no technical wording, gate,
priority, dependency edge, risk line or acceptance criterion changes (the
`BLOCKED-PD-11` status-risk line in the plan stays verbatim; the honest
applicability downgrade is recorded in this design document only). If the
owner disagrees with the zero-lift assessment, the ADRs are rejected and 13A
stays blocked per the plan's fallback.

**BLOCKED-PD-11 accounting.** No 13A item is blocked-PD-11 *as designed*.
The recorded fallback (per item): freeze needed ⇒ amend ADR narrowly or
report BLOCKED-PD-11 with the bounded contract retained; silent widening
forbidden; no forced green. Should all four be so blocked, 13A reports
BLOCKED honestly, RC wording stays fenced, and the phase continues with
other sub-milestones at the owner's discretion.

## 13. Open questions and registers preserved

- **No open question is resolved, narrowed, reworded or scheduled by this
  design** — including (non-exhaustively) `OQ-RND-05`, `OQ-ANI-03`, `X-29`,
  `OQ-EDT-01/02`, `OQ-PLG-01/02`, `OQ-PRV-01`, `OQ-A11Y-*`, `OQ-REC-01/02`,
  `OQ-PKG-01`, `OQ-REG-01/02`, `A-12G-07`, and every `OQ-UI-*`. Where §5.13A
  mentions `OQ-UI-*` fence docs, 13A-impl sessions update those docs only
  for proven closures, in place.
- `SECURITY_REVIEW.md` unchanged this session; at each impl session, any new
  finding is added in PD-3 format; F-12D-03's per-file lint obligations stay
  folded into 13A/13B as the plan records (not this document's scope, no
  crate gets a new lint here).
- `UNSAFE_INVENTORY.md` unchanged (no `unsafe` added or planned).
- `deny.toml`, `COMPATIBILITY_MATRIX.md`, CI configuration: unchanged.

## 14. Deliverable ledger and verification of this session

| Deliverable | Path | State |
|---|---|---|
| This design | `docs/architecture/PHASE_13_13A_DESIGN.md` | written this session; truthful status header (design only; nothing accepted/implemented) |
| P0.1 ADR draft | `docs/decisions/ADR-0047-p0-1-enum-match-evidence-completion.md` | created; `Status: Proposed` |
| P1.1 ADR draft | `docs/decisions/ADR-0048-p1-1-projected-reinitialization.md` | created; `Status: Proposed` |
| P0.3 ADR draft | `docs/decisions/ADR-0049-p0-3-closure-capture-partial-moves.md` | created; `Status: Proposed` |
| P0.2 ADR draft | `docs/decisions/ADR-0050-p0-2-dispatch-site-owned-transfer.md` | created; `Status: Proposed` |
| Plan pointer (additive) | `docs/architecture/PHASE_13_PLAN.md` §5.13A | one additive clarity edit (no technical change) |
| Session report | `reports/PHASE_13_13A_DESIGN_REPORT.md` | references this commit |

Verification performed this session (details in the report): both baselines
re-run green at HEAD (`3a89fbf`); tree clean before edits; zero frozen-crate
diffs; zero gate/fence touched; `cargo fmt`/clippy not applicable (docs
only + zero source edits); docs link gate re-run on the changed files.

## 15. What this design requires of the owner before any code

1. Approval of this document and of the four ADR drafts **as Proposed**, or
   explicit rejection/amendment instructions.
2. Confirmation that the zero-freeze-lift outcome (§5) is acceptable as
   designed — or an order to draft specific narrow per-crate lifts (each as
   its own ADR, existing allowlist discipline).
3. Confirmation of the 13A-impl order (1→2→3→4 with 3→2 dependency) or a
   reorder; all four sessions remain individually owner-gated.
4. No approval given here may be read as authorizing 13A-impl-1 to start in
   the same action; each impl session is a fresh, individually commissioned
   piece of work.

## 16. Non-goals and non-claims

1. Nothing in this session implements, builds, benchmarks, fuzzes or tests a
   fix. The four ADR drafts authorize zero code until accepted per debt.
2. No PD is lifted; PD-2/PD-9/PD-11/PD-14 remain exactly as recorded.
3. No claim is made that any debt is closed; "closed" appears only in
   §3 as a reference to bounded prior evidence.
4. No language-semantics promise (Rust equivalence), no performance, no
   platform, no release claim; comparative language is absent by construction.
5. This document does not schedule 13B–13N, does not alter any sub-milestone
   gate, and does not mark any part of Phase 13 done.
6. The RC (`v0.1.0-rc.1`) and the declared RC head (`9d9814b`) are untouched
   and unaffected.
