# PHASE 09 — 9F-design: Navigation and Animation Design Report

- **Date:** 2026-12-19
- **Branch:** `arena/cbd20d8a-nexa` (base `f6a4ebf` — 9D-impl complete)
- **Type:** Design only. No code, no runtime, no test, no compiler change.
- **Status:** **DESIGN COMPLETE — PROPOSED.**

## 1. Summary

The 9F design defines a platform-agnostic, value-based navigation stack (`NavStack`) and
an engine-owned, integer-only, host-clock-injected animation timing model over the
existing 9B runtime, 9C Layout IR, 9D Scene/DisplayList, and 9E
text/graphics/accessibility deliverables.

Normative documents produced:
- `docs/ui/NAVIGATION_ANIMATION.md` (model, operations, state preservation, lifecycle
  interaction, transitions, basic animation subset, host frame driving, parity notes,
  invariants, test requirements, open questions).
- `docs/decisions/ADR-0029-navigation-stack-and-deterministic-animation-timing.md`
  (Proposed).
- Index row added to `docs/decisions/README.md`.

## 2. Pre-conditions

Design-only (no build required). Verified repository state at base `f6a4ebf`:
- 9D-impl report (`reports/PHASE_09_9D_IMPL_REPORT.md`): **900 passed / 0 failed / 0 ignored** across 73 harnesses.
- 9E-impl (`reports/PHASE_09_9E_IMPL_REPORT.md`): text pipeline, graphics primitives, and accessibility Semantics IR v1 complete.
- 9B.6b (`reports/PHASE_09_9B6B_REPORT.md`): unmount ordering, hook clearing, reverse-order state destruction, and suspended async-frame cancellation verified.

## 3. Key Decisions

| # | Decision | Status |
|---|---|---|
| D1 | `NavStack` is an immutable, engine-owned value with monotonically increasing `RouteId` mapped to distinct `Context` subtrees. | Proposed (`ADR-0029`) |
| D2 | Covered routes preserve `State<T>` slots across `push` → `pop`; popped/replaced routes run full 9B.4 unmount/task cancellation. | Proposed (`ADR-0029`) |
| D3 | MVP 4 transitions (`None`, `Fade`, `SlideHorizontal` LTR/RTL) compose over 9D `DisplayList` without modifying `LayoutIr` v1. | Proposed |
| D4 | Animation timing is pure integer permille (`[0, 1000]`) driven by host-supplied `now_ms`; no OS wall-clock reads or platform animation delegates. | Proposed (`ADR-0029`) |
| D5 | No source-language syntax invented; parser, sema, and HIR remain frozen. | Decided |

## 4. Open Questions

Recorded in `docs/ui/NAVIGATION_ANIMATION.md` §9 (none resolved here):
- `OQ-NAV-01`: `pop()`/`back()` at stack depth 1 (root-exit vs no-op).
- `OQ-NAV-02`: Source-language syntax for route declaration and navigation calls.
- `OQ-NAV-03`: Async task policy for covered routes (continue vs pause/cancel).
- `OQ-NAV-04`: Focus restoration on `pop` (restore vs clear per 9E OQ-A11Y-03).
- `OQ-NAV-05`: Input handling during active transitions (drop vs queue vs route).
- `OQ-NAV-06`: Maximum stack depth / memory cap for covered routes.
- `OQ-ANI-01`: `EaseOutCubic` implementation (lookup table vs integer polynomial).
- `OQ-ANI-02`: Interrupted/reversed transitions in MVP 4.
- `OQ-ANI-03`: Additive `DisplayList` v2 transform/opacity commands.
- `OQ-ANI-04`: Reduced-motion accessibility preference (`prefers-reduced-motion`).

## 5. Handoff — is 9F-impl unblocked?

**Yes — 9F-impl (core Rust runtime slice) is unblocked** for:
- `NavStack`, `RouteEntry`, `RouteId`, `push`/`pop`/`replace`/`back`.
- State preservation via `RouteId`-scoped `Context` subtrees and 9B.4 unmount teardown.
- `AnimationClock`, integer permille interpolation, `None`/`Fade`/`SlideHorizontal`
  transition state, and headless deterministic replay tests.

Concrete platform frame-tick wiring (Choreographer / CADisplayLink) and system back
gestures stay in 9G/9H.

**Stop here as instructed — 9F-impl not started.**
