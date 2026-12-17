# Nexa Phase 09 Part 5 Cleanup Report — Pre-9A.1.5 Hygiene

## 1. Executive Summary

Item 1 is resolved at the specification level: §9.3 now defines `σ_root` for both a single-element component root and an implicit root `Fragment`. The Part 5 HIR lowerer was intentionally left unchanged, so V-13 still reaches its existing E0901 path; re-enabling that lowering is deferred, not claimed as complete here. Items 2 and 3 are pending verification/mitigation. No 9A.1.5 codegen, runtime-call, or layout work was started.

## 2. Session Status

**INCOMPLETE** — Item 1 is committed; Items 2 and 3 remain in progress.

## 3. Toolchain

- `rustc`: 1.97.0 (2d8144b78 2026-07-07)
- `cargo`: 1.97.0 (c980f4866 2026-06-30)
- `cargo build --offline -p nexa`: passed.
- Section 0.2 preflight `cargo test --workspace --lib --tests`: **576 passed / 0 failed** across 55 test binaries.
- After Item 1, `cargo test --offline -p nexa-hir --lib --tests`: **13 passed / 0 failed**. A serialized workspace rerun stopped in `nexa-async` with the known `sleep_completes_after_the_deadline` failure; the isolated timer test passed. Item 3 will address this flake.
- Prior state verified (576/0 and Part 5 report present): **yes**. `reports/PHASE_09_PART5_REPORT.md` and `docs/ui/UI_LANGUAGE.md` both exist.

## 4. Item 1 — V-13 `σ_root` Spec Gap

- **Exact question raised in Part 5 §4:** whether the implicit root `Fragment` reserves an ordinal or participates in the element pre-order sequence; the HIR lowerer had refused to guess and emitted E0901.
- **Precedent:** §9.3.8 assigns ordinal 0 to the single root `Row` and then numbers its element children from 1. §9.3.3 assigns ordinals to element occurrences in pre-order/source order, but the synthetic Fragment itself is not an element occurrence.
- **Rule added to §9.3.4:** “A view whose only element entry is the component root assigns that element `σ_root = 0` (as in the worked lowering in §9.3.8). When the view requires an implicit root `Fragment`, the Fragment's context frame also uses `σ_root = 0`; the synthetic Fragment does not consume an element-occurrence ordinal, so the first element in `__kids` has ordinal 0 in the Fragment context at depth 1. Subsequent element occurrences continue the pre-order, source-order sequence of §9.3.3. The full nested context path distinguishes equal numeric ordinals at different depths (e.g. the root/child path `(0, 0)`).”
- V-13 lowering re-enabled: **no**. Per this cleanup's default boundary, the Part 5 lowerer and tests were not changed; the spec gap is resolved, but the existing HIR implementation still needs its deferred Fragment-root path enabled before V-13 lowers.
- Cleanup commit: **(this commit)**.

## 5. Item 2 — E0801 / X-27 Verification

Pending; source, diagnostic registration, profile plumbing and tests are being checked before deciding whether this is implemented, implementable, or blocked.

## 6. Item 3 — Async Timer Test Flake

Pending; the exact test will be run repeatedly in isolation and under parallel load before choosing a test-only mitigation.

## 7. Commits Created

- `e02c61b` — `feat(hir): lower UI components to canonical HIR` — committed the already-tested Part 5 worktree that was present at cleanup-session start but had no Part 5 commit object in this checkout. This establishes the verified 576/0 starting state; it is a prerequisite commit, not a cleanup item.
- **(this commit)** — `docs(ui): define σ_root ordinal for implicit root Fragment (§9.3)` — `docs/ui/UI_LANGUAGE.md` and this report's Item 1 section.

## 8. What Was NOT Done

- Item 2 and Item 3 are not complete yet.
- V-13 HIR lowering was not re-enabled; the existing E0901 code path remains for a later implementation step.
- No UI parser/sema, codegen, runtime, or layout changes; no OQ was resolved.
- The requested Part 5 report §§10–12 are not present in this checkout's `reports/PHASE_09_PART5_REPORT.md`; it has §§1–6. The applicable limitation and handoff details are in §§4 and 6, respectively.
- The prior Part 5 commit hash named in the previous turn (`d157ab1`) is not present in this checkout. The current working-tree Part 5 changes were therefore committed as `e02c61b` before the cleanup items; its diff was checked directly for E0801 as recorded in §5.

## 9. Remaining Open Items for 9A.1.5

- V-13's implicit root Fragment is now specified, but the Part 5 HIR lowerer still emits E0901 and omits `Pager`; 9A.1.5 must not begin until the team decides whether the existing HIR lowering should be re-enabled as part of that step.
- Item 2 profile/E0801 status and Item 3 timer-test stability remain pending.
- No 9A.1.5 work has started.

## 10. Test Totals

- Workspace before cleanup: **576 passed / 0 failed** (55 test binaries).
- Workspace after Item 1: pending rerun.
- New tests in this item: **0** (spec-only change).

## 11. Final Honest Assessment

The §9.3 ordinal ambiguity has a concrete, depth-aware rule and is no longer a specification blocker. V-13 lowering remains unimplemented by deliberate scope boundary. Items 2 and 3 are still pending, so the cleanup session is not complete and 9A.1.5 readiness has not yet been declared.
