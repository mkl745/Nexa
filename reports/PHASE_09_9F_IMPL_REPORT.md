# PHASE 09 — 9F-impl report

**Phase:** 09 · **Step:** 9F-impl (Navigation and Animation Implementation)
**Branch:** `arena/cbd20d8a-nexa` (base `d235ebe` — 9F-design complete)
**Status:** **COMPLETE**

Normative inputs: `docs/ui/NAVIGATION_ANIMATION.md`, `docs/decisions/ADR-0029`,
`reports/PHASE_09_9F_DESIGN_REPORT.md`, `reports/PHASE_09_9D_IMPL_REPORT.md`.

---

## 1. Pre-condition gate and baseline

- Baseline from `reports/PHASE_09_9D_IMPL_REPORT.md` / `PHASE_09_9F_DESIGN_REPORT.md`:
  **900 passed / 0 failed / 0 ignored across 73 harnesses** (28 rustdoc-limited doctest
  targets accepted).
- Toolchain: Rust 1.97.0 (`/tmp/arena-rust-installed`), `CARGO_HOME=/tmp/cargo-home`,
  offline.

## 2. What was implemented (`runtime/nexa-ui/src/nav/`)

| Module | Contents |
|---|---|
| `mod.rs` | Public surface re-exporting navigation and animation APIs. |
| `stack.rs` | `NAV_VERSION = 1`, `ROUTE_SLOT`, `RouteId` (monotonic, never reused, derives unique `Context`), `RouteParams`, `RouteEntry`, `NavOutcome`, and `NavStack` (`new`, `push`, `pop`, `back`, `replace`, `top`, `entries`, `get`, `len`, `is_empty`). |
| `animation.rs` | `PERMILLE_MAX = 1000`, `AnimationClock` (host-supplied `now_ms`), `Easing` (`Linear`, `EaseOutCubic` integer polynomial), `Animation`, `step_progress_permille`, `lerp_i32`, `lerp_u32`, `TransitionKind` (`None`, `Fade`, `SlideHorizontal`), `TransitionState`, `TransitionTransform`, `TransitionTransforms`, and `transition_transforms(state, viewport_width, dir, clock)`. No OS wall-clock reads and no floating point. |
| `tests.rs` | 5 unit tests covering stack ops, route isolation, state preservation & unmount teardown, deterministic integer timing, and LTR/RTL transitions. |

Registered `pub mod nav;` in `runtime/nexa-ui/src/lib.rs`. Parser, sema, HIR,
Layout IR v1, and 9D/9E/9C/9B/9A code were left untouched.

## 3. Tests added (5 new: `nexa-ui` lib 149 → **154**; workspace 900 → **905**, 0 failed)

- `nav::tests::nav_stack_push_pop_replace_back_and_params`
- `nav::tests::same_route_pushed_twice_has_distinct_context_and_state`
- `nav::tests::state_preservation_across_push_pop_and_unmount_on_pop`
- `nav::tests::animation_timing_is_deterministic_integer_only`
- `nav::tests::transitions_none_fade_and_slide_horizontal_ltr_rtl`

## 4. Regression & verification

- `cargo test -p nexa-ui --offline --lib nav::tests`: **5 passed / 0 failed**.
- Full workspace (`cargo test --workspace --offline --no-fail-fast`): **905 passed / 0 failed / 0 ignored** across 73 harnesses (900 baseline + 5 new).
- Parity: timing and transition transforms are pure integer math over host-supplied `now_ms`; no platform-native animation delegates or wall-clock reads exist.
- ASan + LSan: not applicable (pure safe Rust, no C/FFI changes).

## 5. Remaining gaps & open questions

- Open questions `OQ-NAV-01..06` and `OQ-ANI-01..04` remain OPEN as documented in
  `docs/ui/NAVIGATION_ANIMATION.md` §9.
- Platform frame-tick driving (Choreographer / CADisplayLink), system back-gesture
  wiring, and `DisplayList` v2 transform/opacity commands are deferred to 9G/9H.

## 6. Handoff

**9G (Android host bridge) is unblocked** on the core navigation/animation model.
Next recommended step: **9G** (or a targeted Core-debt pass if prioritized before
Android NDK integration).

**Stop here as instructed — 9G not started.**
