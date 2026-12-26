# Phase 12E Report — Compiler/Runtime Correctness and Core-Debt Verification

> **Document status:** Phase 12E execution record (2026-12-26), built
> incrementally — one section per step commit (Hard Gate rule 5).
> **Plan:** `docs/release/PHASE_12_PLAN.md` §5.4 (12E scope), §7.3 (gate
> classes), §10 (gate), §11 (handoff) — normative.
> **Decisions:** `docs/release/PHASE_12_DECISIONS.md` (PD-1 scope, PD-2 claim
> scope, **PD-14 F-12D-04 severity**, PD-3/PD-9/PD-11 still blocked).
> **Phase 12 overall status:** `INCOMPLETE` (12F, 12G, 12H not started).
> **12E primary status:** assigned in §1.

## 1. Status

**Phase 12E primary status: `PASSED_WITH_DOCUMENTED_LIMITATIONS`.**
**12E-1 (evidence): complete. 12E-2 (fixes): `BLOCKED-PD-11` — not attempted,
by instruction and by plan.**
**Phase 12 overall: `INCOMPLETE`** — 12F, 12G, 12H have not started; **no
release candidate is declared**; nothing here is a certification.

Why not simply "PASSED": 12E is an *audit*. Every Core-debt item is classified
with executed evidence (§4), every fence still produces its documented
diagnostic (§4.8), the sanitizer suites run (§5), compiler correctness and
runtime reliability are exercised (§6, §7) — and two things remain open by
design:

1. **12E-2 is blocked.** The fixes 12E would deliver (P0.1 general enum match,
   P1.1 general partial moves, any sema/HIR/MIR change) require a freeze-lift
   that PD-11 forbids. The plan says so explicitly
   ("12E-2 … BLOCKED until an explicit freeze-lift or ADR authorization per
   ADR-0034 and `CORE_DEBT_PLAN.md` step 0"). It was not attempted.
2. **B-1 is not closed.** No item in this report closes Core-debt B-1 beyond
   what Phases 10.5c–h already delivered: the *bounded* contracts stand, the
   fenced remainder stands, and no universal ownership soundness is claimed.

**What 12E adds that did not exist before:** a mechanical NFR-MNT-03
diagnostic-contract gate (§6.4), a mechanical LeakSanitizer-suppression
inventory (§5.3), a configurable bounded leak soak with a recorded 100,000-
request run (§7.3), and the first end-to-end re-verification of the seven
Core-debt classifications against executed tests rather than design text.

**Escalation, stated plainly:** 12E changes nothing about 12D's escalation.
F-12D-04 is still the finding that decides whether 12D is `PASSED_WITH_
DOCUMENTED_LIMITATIONS` or `BLOCKED-PD-3`; the owner reviewed it and retained
Medium (§2.1), with the factual premise corrected.

## 2. Owner decisions recorded in 12E

### 2.1 PD-14 — F-12D-04 stays Medium; the "graceful" premise is withdrawn

Recorded in `docs/release/PHASE_12_DECISIONS.md` **PD-14** (owner-approved,
2026-12-26) and in the `docs/release/KNOWN_LIMITATIONS.md` Phase 12D addendum.

**Decision as directed:** F-12D-04 is **kept at Medium**, not reclassified to
High; PD-11 is preserved (parser stays frozen); 12D stays
`PASSED_WITH_DOCUMENTED_LIMITATIONS`; 12E-2 stays `BLOCKED-PD-11`.

**One rationale item could not be recorded as stated.** The owner's brief
justified Medium partly on "the parser rejects deeply nested input with a
diagnostic (graceful), not crash or silent acceptance". The tree does not do
that. Re-measured in 12E on the 1.97.0 debug build (`nexa check`, this
sandbox):

| Input | Observed | Exit |
|---|---|---|
| 600-deep nested `(` | `thread 'main' has overflowed its stack` / `fatal runtime error: stack overflow, aborting`, 0 diagnostics | **134** (SIGABRT) |
| 2,000-deep | same abort, 0 diagnostics | **134** |
| 5,000-deep | same abort, 0 diagnostics | **134** |

The failure is an **uncatchable abort**, not a diagnostic, so the "graceful"
sentence is withdrawn in both the decision record and the limitations entry,
and the disposition stands on the remaining grounds (availability-only, no
memory unsafety, no data corruption, frozen front end, PD-1 source-only
scope). This is a correction of a premise, **not** a re-litigation of the
owner's severity call: Medium was decided and is recorded as decided.

**Escalation trigger (now testable, in PD-14 and `KNOWN_LIMITATIONS.md`):**
reclassify to High and re-status 12D as `BLOCKED-PD-3` if (1) the abort becomes
reachable from input a user did not deliberately craft (formatter, build, or
LSP re-parsing accepted source), (2) it becomes silent acceptance or a wrong
result, (3) any soundness/memory-safety impact appears, or (4) it becomes a
denial of service on a supported long-running surface compiling untrusted
source.

### 2.2 Decisions that stay blocked — untouched by 12E

| Decision | Status | 12E action |
|---|---|---|
| PD-3 security-disposition standard (owner sign-off) | **BLOCKED-PD-3** | none — not attempted |
| PD-9 physical devices / macOS / Windows runners | **BLOCKED-PD-9** | none — no device claim made |
| PD-11 frozen-stage freeze-lift | not authorized | none — 12E-2 not attempted |
| PD-2 memory-safety claim scope | owner-approved | reused: bounded contracts only |

**12G hand-off respected:** the Android 9G API-35 emulator input flake
(`adb`-input timing, recorded in the 12D report §10.4) is a 12G
flake-stability item. **12E did not touch it** — the plan does not assign it
to 12E.

## 3. Scope actually executed (plan §5.4 read on disk)

Plan §5.4 defines 12E as two legs:

| Leg | Plan text | 12E action |
|---|---|---|
| **12E-1** | "evidence only; no frozen-stage edits" — four items: (1) Core-debt matrix from `CORE_DEBT_PLAN.md` §5, (2) sanitizer-instrumented C-backend tests + LSan-disable listing, (3) compiler correctness (W3), (4) runtime reliability (W4) | **executed in full** — §4, §5, §6, §7 |
| **12E-2** | "fixes; BLOCKED until an explicit freeze-lift or ADR authorization per ADR-0034 and `CORE_DEBT_PLAN.md` step 0" — P0.1 enum match, P1.1 partial moves, any sema/HIR/MIR change | **not attempted** — `BLOCKED-PD-11` (§8) |

The session brief asked for 12E-1 ("unblocked portion: runtime/backend
reliability + UI/mobile quality audit") and instructed that 12E-2 stay blocked
if the plan keeps it PD-11-gated. It does; see §8 for the exact wording.

**Constraints honoured:** frozen `nexa-parser` / `nexa-sema` / `nexa-hir`
sources untouched (`git diff --stat` empty for those three paths); no new
external crates.io dependency (the new tests use only in-tree crates); no test
weakened or deleted (one test gained an env-configurable, default-identical
iteration count — §7.3); source preservation (Contract §13) and fail-closed
defaults unchanged; no OQ resolved; no RC declared.
