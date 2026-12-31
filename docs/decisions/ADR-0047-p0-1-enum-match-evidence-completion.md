# ADR-0047: P0.1 — Evidence Completion and Fence Ratification for Bounded Enum-Match Ownership (13A)

- **Status:** Accepted for 13A-impl-1 / P0.1 only (2026-12-27), by owner
  authorization recorded in the 13A-impl-1 session brief. The Proposed →
  Accepted transition applies to this item only; ADR-0048, ADR-0049 and
  ADR-0050 remain Proposed until their own 13A-impl sessions.
- **Date:** 2026-12-26
- **Status transition:** Proposed → Accepted (2026-12-27), by explicit owner authorization in the 13A-impl-1 session brief.
- **Decision owners:** Compiler Core maintainers
- **Related:** ADR-0034 (Accepted, P0.1 only), ADR-0037, ADR-0038, ADR-0050; `docs/compiler/CORE_DEBT_PLAN.md`; `docs/specification/MEMORY_MODEL.md` §§1, 1.1; `docs/release/KNOWN_LIMITATIONS.md` (P0.1 section); `reports/PHASE_10_5B_REPORT.md`; `reports/PHASE_12_12E_REPORT.md` §4; `docs/architecture/PHASE_13_13A_DESIGN.md`.

## Context

The 12E evidence matrix (`reports/PHASE_12_12E_REPORT.md` §4) classifies every
P0.1 remainder as **closed-with-evidence (bounded) + fenced elsewhere**, or
**fenced** — never `reproduced-open`:

| Remainder | State today (12E, re-verified in the 13A-design session) |
|---|---|
| Builtin `Option<T>` / `Result<T, E>` matched shapes (owned, borrowed, guard, wildcard/partial remainder) | Closed with evidence, bounded — `nexa-codegen-c/tests/enum_match_ownership.rs::option_result_match_matrix_is_sanitizer_clean_with_exact_drops` (O0/O2, ASan+UBSan, `detect_leaks=1`, exact-drop `DDDDDD`) |
| User-enum matches with `String` / `Vec` / `Copy` / custom-`Drop` payloads | Closed with evidence, bounded (same test file; recorded in `KNOWN_LIMITATIONS.md` P0.1 and `reports/PHASE_10_5B_REPORT.md`) |
| Borrowed payload materialized/escaped as owned (`E0201`) | Fenced by design — `borrowed_enum_payload_cannot_be_materialized_as_owned_string`, `…cannot_escape_as_owned_return_value` |
| Non-Copy enum State operations (`set`/`replace`/`with`/`update`/`get_clone`) | **Fenced** by the recursive State-operation `E0920` gate — not a match defect; `state_enum_gate` (23 tests), `state_interior_gate` (8) |
| Owned remainder **reinitialization** (write back to a partially moved remainder or moved enum path) | Not implemented anywhere; rejected fail-closed. Assigned to **ADR-0048 (P1.1)** — see that ADR; not duplicated here |
| Branch-join union precision | Conservative by design; possibly-moved paths stay unreadable. Kept, not "closed" |
| Dynamic-index / dereference enum payload moves | Fail-closed (`E0913`/`E0915`, `rejects_partial_move_through_dynamic_index`). Kept, not closed |

§5.13A of `docs/architecture/PHASE_13_PLAN.md` names P0.1 (enum `match` on
non-Copy payloads — double-free on drop + owned wildcard/partial leaks) as one
of the four fenced Core debts for Phase 13A. It does **not** authorize
enabling non-Copy enums in State operations, and it does **not** authorize a
program to escape a borrowed payload as owned. Those stay fenced and are
explicitly outside this ADR.

This ADR closes the one thing that is genuinely missing for P0.1:
**evidence completion for nested/remainder shapes at the sanitizer level, and
an explicit, recorded ratification of the fences that remain** — so that the
13A exit can attach an exact-drop/leak evidence pack to the bounded contract,
per item, without silently widening it.

## Decision

13A-impl-1 will:

1. **Extend the generated-C differential matrix** for enum-match ownership
   (test-only; no compiler change is authorized by this ADR):
   - nested enum-in-enum owned match whose payload needs drop; assert the
     wildcard / unbound / partially bound remainder is dropped **exactly
     once** (custom `Probe` drop counters), at O0 and O2, ASan+UBSan, with
     LSan enabled;
   - nested `Result<Option<String>, Vec<I32>>`-style combined shapes through
     two match levels; remainder of both levels drop-once;
   - a custom-`Drop` field inside a wildcard remainder of a nested enum
     (remainder `Drop` side effects observed exactly once; no double drop);
   - a guard whose body moves nothing and whose failure edge preserves the
     owned scrutinee, followed by a later arm that binds it — exactly one
     winner-arm drop set, no double drop on the failure path;
   - a borrowed match in which a non-Copy binding derived from the payload is
     used after the match arm and cannot escape as owned (`E0201` negative
     retained and re-run);
   - the existing `DDDDDD` exact-drop assertion preserved unchanged.
2. **Ratify, without removing, the retained fences** in
   `docs/release/KNOWN_LIMITATIONS.md` (P0.1 entry): the bounded contract, the
   retained `E0920` State-operation enum gate, the `E0920` interior-mutability
   gate, the `E0201` borrow fences, the fail-closed dynamic-index/dereference
   boundary, the user-`Drop` partial-move prohibition, and the match-only
   `VariantField` proof. Each fence is named with its test file; none is
   relaxed, reworded toward permissiveness, or removed.
3. **Stop-and-amend protocol.** If any extended matrix case fails before a
   compiler change (i.e., it reproduces a double-free/leak on the current
   tree), then P0.1 is recorded `reproduced-open` in the 13A-impl-1 report,
   the implementation is restricted to the ADR-0034 machinery, and this ADR
   must be amended with an explicit, narrow frozen-stage allowlist before any
   fix lands. **No fix is pre-authorized by this ADR.**

## Frozen-stage allowlist

**None.** No parser, sema, HIR, MIR or runtime file is authorized by this
decision. Evidence-only work edits tests and docs. If the extended matrix
proves a frozen-stage defect, stop and amend this ADR (or draft a new narrow
one) naming the exact files and changes — do not widen this list implicitly.

## Non-frozen allowlist (exact)

| Path | Authorized change |
|---|---|
| `compiler/nexa-codegen-c/tests/enum_match_ownership.rs` | Add the §Decision-1 cases as new test functions; keep every existing test and assertion unchanged |
| `docs/release/KNOWN_LIMITATIONS.md` | P0.1 entry only: state the extended evidence and restate retained fences; do not touch P0.2/P0.3/P1.1/P1.2 or any State gate |
| `docs/specification/MEMORY_MODEL.md` | §1.1 only: additive note that the P0.1 matrix now covers nested/remainder shapes; normative wording and all other sections unchanged |
| `reports/PHASE_13_13A_IMPL_1_REPORT.md` | Create the 13A-impl-1 report (baseline reconciliation, fail-before/pass-after or bounded pass-after evidence, gate ledger, handoff) — normalized to the delivered path by the 13A closure session (owner decision, 2026-12-26); sub-allowlist description unchanged |

No other path is authorized. In particular: do not edit `compiler/` sources,
`runtime/`, ADRs other than this one, or `docs/architecture/PHASE_13_PLAN.md`.

## Gate removals

**None.** No gate, fence, diagnostic or negative test is removed by this ADR.
The `E0920` State-operation enum gate, `E0920` interior-mutability gate,
`E0201`, the State backstop, `E0913`/`E0915` verifier negatives and `E0412`
are all retained verbatim.

## Verification and stop gate

13A-impl-1 may be reported `PASSED` only when all of the following hold:

1. Both baselines re-verified at the session head: Rust 1.97.0
   `--lib --tests` ⇒ 1,248/0/128 (or an explained per-suite delta); Rust
   1.100.1 `--workspace` ⇒ 1,318/0/164 (or an explained per-suite delta,
   doctests included).
2. Every new §Decision-1 test fails to compile or reports a sanitizer/exact-drop
   mismatch against pre-13A behavior in its fail-before run (recorded), and
   passes at O0 and O2 under ASan+UBSan with LSan after the session's (test-only)
   changes; the new and existing matrix assertions are both green.
3. If (2) fails for a substantive reason (a real defect), the session stops per
   §Decision-3; P0.1 is reported `reproduced-open`/BLOCKED-amendment, not PASSED.
4. No frozen-stage file appears in the diff; `git diff -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` is empty.
5. `KNOWN_LIMITATIONS.md` and `MEMORY_MODEL.md` diffs confined to the authorized
   sections; `SECURITY_REVIEW.md` needs no change for this debt unless a new
   finding appears (then PD-3 format, per the register rules).
6. Test-count delta reconciled per suite; no test weakened, deleted or
   quarantined.

## Revisit criteria

- Revisit only if the extended matrix reproduces a defect ⇒ new amended ADR
  with an exact frozen-stage allowlist, or P0.1 stays fenced.
- Or when the owner re-opens the State-operation gates (separate decision,
  explicitly not 13A).
- Otherwise this ADR closes with 13A-impl-1; it does not expire.

## Non-claims

- This ADR does not lift any State-operation `E0920` gate and does not enable
  non-Copy enums in State operations.
- It does not establish a general move/drop-flag proof, does not cover
  dynamic-index/dereference payload moves, does not cover user-`Drop` partial
  moves, and does not make the language "memory-safe"; PD-2 wording is
  unchanged unless the owner separately amends it per item.
- It resolves no open question and fires no escalation trigger.
