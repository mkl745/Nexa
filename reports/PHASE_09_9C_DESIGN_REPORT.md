# Phase 09 9C-design — Layout Engine Design Report

- **Date:** 2026-12-19
- **Branch:** `arena/ff995e4a-nexa`
- **Base:** `6f34c89` (9B.6b)
- **Type:** Design only. No code, no runtime, no test changes.
- **Status:** **DESIGN COMPLETE — PROPOSED.** Acceptance is pending a user decision
  (ADR-0023). The design has not been implemented.

## 1. Summary

The layout engine design is written in `docs/ui/LAYOUT_ENGINE.md`. It defines the
data model, constraints, algorithm for each §4.7 primitive, invariants, a
fixed-point rounding rule, a text-measurement interface, and test and benchmark
requirements. The model choice is recorded in ADR-0023 (Proposed). Cross-host
parity is added as NFR-LAY-01 and NFR-LAY-02, and a ROADMAP gate (5a) is added.

**The design does not claim any performance figure, parity result, or
implementation.** Every number in it is either a hand-derived test vector or a
cited existing budget, and each is labelled.

**The central unresolved question is OQ-LAY-01 (text-metrics source).** Existing
documents disagree on it. It blocks any parity claim for text-bearing trees. It
does not block the structural box model.

## 2. Baseline (pre-condition)

Pre-condition: the non-doc workspace aggregate must match 9B.6b (804/0/0 across 73
binaries).

| Run | Result |
|---|---|
| `cargo test --workspace --offline --no-fail-fast` (Rust 1.97.0), log `/tmp/s/9c_design_baseline.log` | **Non-doc: 73 binaries, 804 passed, 0 failed, 0 ignored.** Matches 9B.6b. |
| Doctests | 28 targets fail with `error: 28 targets failed` (`EXIT=101`). Rustdoc is unavailable in the sandbox. Accepted as environment-limited, as in 9B.5b and 9B.6b. |

**Pre-condition met.** The check was a hard gate, and it passed.

Note: this run started before the document edits. Those edits do not touch code,
so the non-doc result still applies at the design commit.

## 3. Decisions made in this design

Each decision is labelled. "Decided" means it rests on an existing normative
document. "Proposed" means this design chose it and it needs acceptance.

| # | Decision | Label | Where |
|---|---|---|---|
| D1 | Layout is a pure function of the committed tree, viewport, metrics ID, and `dir`. | Decided (NFR-LAY-02, ADR-0008 dec. 1); Proposed (wording) | LAYOUT_ENGINE §2, §3 |
| D2 | Model: restricted flex-like linear flow plus overlay `Stack` and clipping `Scroll`. Two-pass measure/arrange under min/max. No grow, shrink, fill, or justify in the first increment. | **Proposed** (ADR-0023) | §§6, 7 |
| D3 | Implementation: in-house pure function. No platform layout API, no registry dependency. | **Proposed** (ADR-0023) | §7; ADR-0023 |
| D4 | Arithmetic: integer `LU` = 1/64 dp, `i32` storage, `i64` intermediates, checked. Round-half-to-even on conversion; floor on division. | **Proposed** | §5 |
| D5 | Parity is structural and bit-identical geometry, not pixel parity. | Decided (ADR-0008 dec. 3, PRODUCT_VISION §4); NFR-LAY-01 Proposed | §2.2 |
| D6 | Logical direction: mirroring applies to the inline axis only, as a checked invariant. | Decided (NFR-I18N-02); mirror rule Proposed | §6 |
| D7 | Integer geometry exists to remove FMA and toolchain floating-point differences. | **Proposed** | §5.1 |
| D8 | Full relayout per commit for MVP. Incremental relayout later, and it must equal full relayout. | **Proposed** | §10 |
| D9 | Layout boundary: 9C owns the model and semantics. 9D owns serialization. | **Proposed** (asserts a split; the spec's table at `UI_LANGUAGE` §1.2 gives 9D the "Layout IR schema") | §1.3, OQ-LAY-15 |

## 4. Verification of the design

Every citation in the design was checked against the file it names.
Verification found and corrected the following errors:

| Error found | Correction |
|---|---|
| Cited `PRODUCT_VISION.md` §53 (a line number). | §4 (What Nexa Is Not). |
| Cited `STATE_MODEL.md` §4.6 for keys. §4 is dependency tracking. | `UI_LANGUAGE.md` §4.6. |
| Cited `PRODUCT_VISION.md` §8 for the iOS guarantee. The text is in §7. | §7. |
| Cited `UI_LANGUAGE.md` §7.4.1 for the render-spawn error. The source is the X-28 negative case under §7.4. | §7.4 X-28. |
| V-LAY-A used an unbounded root. The root is always tight to the viewport (§7.1). | Measured as a unit-level call, not a root. |
| Edge value `0.03125` was labelled a tie. It is not one. | `0.0078125`, `0.0234375`, `0.0390625` with correct tie outcomes. |
| V-LAY-D's viewport was not specified. | Fixed to `30 × 20` dp with an explicit axis. |
| Claimed preview `frame` units are dp. `PREVIEW_ARCHITECTURE` §3 states no unit. | Recorded as an unconfirmed item under OQ-LAY-15. |
| Claimed the repo has no registry dependencies, from a loose grep. | Verified precisely: `[workspace.dependencies]` has 0 non-path entries. |

Verified as correct and not changed: the layout-not-implemented statements in
`nxr_ui.h` and `lib.rs`; ADR-0008 decision 1 wording; `UI_ARCHITECTURE` §4 quotes;
the STATE_MODEL §11 "minimal work" quote and §16 "SIMULATED PREVIEW" label;
`PERFORMANCE_TARGETS` §3 warm-up method and §4 budgets; ADR-0005 abort default;
ADR-0014 proxy rejection; `UI_LANGUAGE` §2.9 and §4.7 (Fragment, `F32` dp).

Remaining unverifiable items are listed as OPEN in the design. They are not
asserted as fact.

## 5. Open questions

The full list with options is in `docs/ui/LAYOUT_ENGINE.md` §12. Summary:

| ID | Question | Blocks |
|---|---|---|
| **OQ-LAY-01** | Source of text metrics: embedded HarfBuzz (A), Latin-only bundled table (B), or platform stacks (C). **C conflicts with NFR-LAY-01.** | **All text-bearing parity** (`Text`, `Button`, `TextField`). |
| OQ-LAY-02 | Host must draw text with the engine's measured advances and breaks. | 9D rendering; text parity. |
| OQ-LAY-03 | `Spacer` with `size: None`. | Spacer `None` only. |
| OQ-LAY-04 | Add width, height, min, max, fill, or flex to the source language? | Proportional sizing. |
| OQ-LAY-05 | Stretch with an unbounded cross maximum; absent `align` default. | `Stretch`, absent `align`. |
| OQ-LAY-06 | `Scroll`: default axis; scroll offset owner; nested scroll; unbounded size. | `Scroll` beyond geometry. |
| OQ-LAY-07 | Text font size per `role`, line height, wrap, truncation, BiDi order. | Text content. |
| OQ-LAY-08 | Intrinsic size of `Button`, `TextField`, `Image`; whether 48 dp is enforced. | Those leaves. |
| OQ-LAY-09 | Absent-prop defaults for `gap`, `padding`, `Stack`. | Flow and stack results. |
| OQ-LAY-10 | Responsive layout rules and viewport change. | Responsive behaviour. |
| OQ-LAY-11 | Runtime invalid values (`NaN`, `±Inf`, negative, overflow, depth). | Error contract. |
| OQ-LAY-12 | Diagnostic codes for layout errors and the overflow lint. | Stable error contract. |
| OQ-LAY-13 | Component boxes; multi-node root layout. | Root results. |
| OQ-LAY-14 | Stable box identity across frames for diffing. | 9D diffing. |
| OQ-LAY-15 | 9C/9D boundary on Layout IR ownership, and the `frame` unit in the preview JSON. | Layout IR freeze (ROADMAP gate 4). |

Not decided here: OQ-UI-20, OQ-UI-21 (remain OPEN, untouched). OQ-3 (Android
measurement, ADR-0014) remains NOT CLEARED and does not gate the geometry design.

## 6. Documents changed

| File | Change |
|---|---|
| `docs/ui/LAYOUT_ENGINE.md` | **New.** The design. |
| `docs/decisions/ADR-0023-layout-model-and-cross-host-parity.md` | **New.** Status Proposed. Alternatives recorded. |
| `docs/decisions/README.md` | One index row added for ADR-0023. |
| `docs/specification/NON_FUNCTIONAL_REQUIREMENTS.md` | §5: NFR-LAY-01 (structural cross-host parity) and NFR-LAY-02 (purity and platform independence) added. Additive. NFR-I18N-01 not edited. |
| `docs/specification/ROADMAP.md` | Gate 5a added (before the Phase 12 gate). Gate 4 unchanged. Additive. |
| `reports/PHASE_09_9C_DESIGN_REPORT.md` | **New.** This report. |

Not edited (by design): `ADR-0008`, `UI_ARCHITECTURE.md`, `UI_LANGUAGE.md`,
`STATE_MODEL.md`, `PREVIEW_ARCHITECTURE.md`, and the 9B.5b and 9B.6b reports.

**Conflicts left in place, deliberately:** `UI_ARCHITECTURE.md` §4 Typography
assumes Android `StaticLayout` for shaping and measurement, which NFR-LAY-02
forbids for geometry. `NFR-I18N-01` allows platform stacks. Neither is changed. The
conflict is recorded as OQ-LAY-01 and needs a user decision before it is resolved
in any normative text.

## 7. Gating: is 9C-impl unblocked?

**Answer: conditionally, in two tiers.**

**Tier A — may start once ADR-0023 is accepted.** Non-text layout:
`Column`, `Row`, `Stack`, `Spacer`, `Scroll` geometry; the constraint model; the
`LU` arithmetic; invariants INV-1 through INV-9 and INV-11 and INV-12; the
golden vectors V-LAY-A through V-LAY-D; and property tests. None of this depends
on OQ-LAY-01 or OQ-3. Items with defaults (OQ-LAY-05, OQ-LAY-09) may proceed on
the recommended defaults if the user accepts them.

**Tier B — blocked.** Any text-bearing layout (`Text`, `Button`, `TextField`), any
claim of text-bearing cross-host parity, and any change to host text rendering.
These are blocked on **OQ-LAY-01** (and OQ-LAY-07, OQ-LAY-02). The text portion
must be implemented against an interface stub, not a platform stack.

**Also blocked, outside 9C:**
- **Layout IR schema freeze** (ROADMAP gate 4) is 9D-owned and is not done by 9C-impl.
- **iOS parity verification** is blocked on an iOS runner (Tier 3). The requirement
  is specified and cannot be verified today.
- **Android measurement** (OQ-3, ADR-0014) remains NOT CLEARED. It does not block
  Tier A, but any Android layout measurement claim cannot be made until it clears.

**No performance figure is available.** The benchmark method is specified in
LAYOUT_ENGINE §14. Measurement has not occurred, so budget compliance is unknown.

## 8. What was not done

- No implementation, no parser, sema, HIR, MIR, or codegen change.
- No runtime change. `nxr_ui.c` and `nxr_ui.h` untouched.
- No test added or changed. The design's tests are specified, not written.
- No benchmark run. No performance number is claimed.
- No ADR accepted on the user's behalf. ADR-0023 stays Proposed.
- OQ-UI-20, OQ-UI-21, 9B.1g, the node-holding `take` gap, and Core debts were not touched.
- 9C-impl was not started. Stop after this report, per the brief.

## 9. Handoff

To accept the design, the user should decide:
1. **OQ-LAY-01** (text-metrics source). This is the critical one.
2. Accept or revise **ADR-0023** (model and arithmetic).
3. Confirm the **9C/9D boundary** (OQ-LAY-15).
4. Accept the recommended defaults for OQ-LAY-05 and OQ-LAY-09, or give alternatives.

Then 9C-impl Tier A can start as a separate phase with its own report, in
accordance with Rule 4 (each step is code, tests, and a report section in one commit).
