# ADR-0029: Value-Based Navigation Stack and Deterministic Fixed-Point Animation Timing

- **Status:** **Proposed** — design recorded 2026-12-19 (Phase 09 9F); acceptance pending a user decision. Implementation is not started.
- **Date:** 2026-12-19
- **Related:** [ADR-0008](ADR-0008-ui-rendering-strategy.md), [ADR-0011](ADR-0011-concurrency-model.md), [ADR-0023](ADR-0023-layout-model-and-cross-host-parity.md), [ADR-0024](ADR-0024-render-tree-and-hybrid-presentation.md).
- **Design document:** `docs/ui/NAVIGATION_ANIMATION.md`.
- **Report:** `reports/PHASE_09_9F_DESIGN_REPORT.md`.

## Context

Phase 09 9F introduces navigation (route stack, push/pop/replace, back handling), screen
transitions, and a basic animation subset on top of the 9B runtime, 9C Layout IR, 9D
Scene/DisplayList, and 9E text/graphics/accessibility deliverables.

Two core architectural choices govern cross-host parity (`NFR-LAY-01/02`) and determinism:

1. **Navigation ownership:** delegate navigation/back stack to platform controllers
   (`FragmentManager`, `UINavigationController`) or own it as a pure value inside the
   shared Nexa runtime.
2. **Animation timing:** delegate transitions/animations to platform engines
   (`ValueAnimator`, `UIView.animate`) or drive them with engine-owned integer/fixed-point
   math over a host-supplied monotonic `now_ms`.

## Decision

1. **Navigation stack is a pure, engine-owned value (`NavStack`).** Each route entry has a
   monotonically increasing `RouteId` mapped to a distinct `Context` subtree so state
   preservation across `push`/`pop` and full 9B.4 unmount/task cancellation on
   `pop`/`replace` behave identically on all hosts.
2. **Covered routes retain their `State<T>` slots** while not participating in active
   layout or hit-testing; popped/replaced routes run full 9B.4 teardown after exit
   transition completion.
3. **Animation timing is engine-owned, integer-only, and host-clock-injected.** The core
   never reads OS wall clocks. Progress is computed in permille `[0, 1000]` from
   `(now_ms, start_ms, duration_ms)` using integer arithmetic. Interpolation applies only
   at 9D display-list composition time without mutating `LayoutIr` v1.
4. **No platform-native animation delegates** may drive Nexa transitions or animated
   geometry/timing.

## Consequences

- **Positive:** Bit-identical navigation state, transition progress, and display-list
  commands across Android, iOS, and headless tests for any `(NavOp, now_ms)` sequence.
  Preserves `NFR-LAY-01/02` and `ADR-0024` purity by construction.
- **Negative:** Requires additive `DisplayList` v2 transform/opacity commands
  (`OQ-ANI-03`) and host-side frame-tick plumbing (Choreographer / CADisplayLink) in 9G/9H.
  Does not claim visual/pixel parity or identical real-world FPS.

## Verification obligations (for 9F-impl)

- Deterministic replay tests for `NavStack` ops, state preservation across `push`→`pop`,
  and full 9B.4 unmount/cancellation on `pop`/`replace`.
- Fixed-`now_ms` golden tests for `None`, `Fade`, and `SlideHorizontal` (LTR/RTL) at
  `p = 0, 500, 1000`.
- Review gate confirming no `std::time::Instant::now()` or platform animation API in core.
