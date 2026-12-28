# Navigation and Animation Architecture (Phase 09 9F — Design Contract)

- **Status:** Design complete; **PROPOSED**. No implementation exists. Acceptance is
  pending a user decision (`docs/decisions/ADR-0029-navigation-stack-and-deterministic-animation-timing.md`).
- **Date:** 2026-12-19
- **Owner:** Phase 09 9F (Workstream 6). Consumes 9B (`STATE_MODEL.md`), 9C
  (`LAYOUT_ENGINE.md`), 9D (`RENDERING_ARCHITECTURE.md`), and 9E (`GRAPHICS_TYPOGRAPHY.md`,
  `ACCESSIBILITY.md`).
- **Decision records:** `ADR-0008` (hybrid rendering), `ADR-0011` (structured concurrency),
  `ADR-0023` (layout parity), `ADR-0024` (value-based Scene + DisplayList), `ADR-0029`
  (navigation stack and deterministic animation timing — Proposed).
- **Report:** `reports/PHASE_09_9F_DESIGN_REPORT.md`.

## Markers used in this document

| Marker | Meaning |
|---|---|
| **[Decided]** | Backed by an existing normative document. Cited inline. |
| **[Proposed]** | This design's choice. Needs acceptance (`ADR-0029`). |
| **[OPEN OQ-NAV-nn / OQ-ANI-nn]** | Cannot be decided from existing evidence. Listed in §9. |

---

## 1. Scope

### 1.1 In scope

1. **Navigation model** (§2): stack data model, route identity, `push` / `pop` / `replace`,
   back handling, and route parameters.
2. **State preservation** (§3): which component instances retain state across navigation,
   which unmount, and interaction with 9B state ownership and `Context` identity.
3. **Lifecycle interaction** (§4): mount/unmount ordering, hook clearing, async task
   cancellation (9B.5/9B.6b), and re-render/pruning.
4. **Screen transitions** (§5): entry/exit transitions as pure transforms over 9D `Scene`
   and `DisplayList`.
5. **Basic animation subset** (§6): MVP 4 primitives, deterministic integer/fixed-point
   timing model, easing/interpolation, and host frame driving.
6. **Cross-host parity** (§7): NFR-LAY-01/02 compliance — no platform-native animation
   delegates driving geometry or timing.
7. **Invariants and test obligations** (§8).

### 1.2 Out of scope

- Implementation (9F-impl).
- Android/iOS platform bridges, system back-gesture plumbing, Activity/UIViewController
  lifecycle (9G/9H).
- Deep links, URI parsing, nested tab/drawer navigators, shared-element hero transitions.
- Physics-based springs, keyframe timelines, Lottie/vector animation playback.
- Any change to parser, sema, HIR, or Layout IR v1 schema.

---

## 2. Navigation Model

### 2.1 Stack as a pure value **[Proposed]**

Navigation state is an explicit, immutable **stack of route entries** owned by the runtime
host layer (not hidden in platform back stacks):

```text
NavStack {
  version: u32,               // 1
  entries: Vec<RouteEntry>,   // non-empty when running; top = entries.last()
}

RouteEntry {
  route_id:   RouteId,        // unique instance id allocated monotonically on push/replace
  route_name: String,         // logical route identifier (e.g. "home", "detail")
  params:     RouteParams,    // immutable snapshot passed at navigation time
}
```

- **Top of stack** (`entries.last()`) is the active screen.
- **Route identity** (`RouteId`): monotonically increasing `u64` assigned on `push` or
  `replace`. Two pushes to the same `route_name` yield distinct `RouteId`s and therefore
  distinct `Context` subtrees (`Context::child(ROUTE_SLOT, Key::from_i64(route_id))`), so
  their state never collides.
- **Empty stack:** `pop` on a stack of length 1 is a **root-exit signal** to the host
  (same contract as `STATE_MODEL.md` §5.3 / 9B.4 root unmount), never a panic.

### 2.2 Operations

| Operation | Effect on `NavStack` | Notes |
|---|---|---|
| `push(name, params)` | Appends a new `RouteEntry` with a fresh `RouteId`. | Previous top remains in `entries` (suspended, state preserved — §3). |
| `pop()` | Removes `entries.last()` if `len > 1`. | If `len == 1`, signals root-exit / no-op per host policy (`OQ-NAV-01`). |
| `replace(name, params)` | Replaces `entries.last()` with a new `RouteEntry` (fresh `RouteId`). | Old top unmounts immediately after transition exit (§4). |
| `back()` | Equivalent to `pop()`. | Platform back gestures/buttons normalise to `back()` (9G). |

---

## 3. State Preservation **[Proposed]**

| Route state in `NavStack` | Component instances | `State<T>` slots | Async tasks |
|---|---|---|---|
| **Active** (top of stack) | Mounted, receiving layout/render/input | Live | Live |
| **Covered** (below top after `push`) | Retained in host cache keyed by `RouteId` (not in active `LayoutIr`/`DisplayList`) | **Preserved** (not destroyed) | Open question: suspend vs continue (`OQ-NAV-03`) |
| **Popped / Replaced** | Unmounted per 9B.4 | **Destroyed** in reverse declaration order | **Cancelled** per 9B.5/9B.6b |

- A route's `Context` root is derived from its `RouteId`, guaranteeing that returning to a
  covered route via `pop` restores its exact `State<T>` handles and dependency edges
  without re-running initialisers (`STATE_MODEL.md` §4 / `UiRuntime::state_slot`).
- Scroll offsets and focus identity of a covered route are preserved only when stored per
  `RouteId`; restoring focus on `pop` is `OQ-NAV-04` (9E cleared focus on unmount).

---

## 4. Lifecycle Interaction **[Decided: 9B/9B.4/9B.6b; Proposed ordering]**

Navigation transitions strictly respect 9B's existing lifecycle contract:

1. **Push (`A → B`):**
   - `B` mounts (initial render → `on mount` in §8.1 post-order: children first).
   - `A` is **not** unmounted; its hooks and state remain registered.
   - During an animated transition (§5), both `A` (exiting) and `B` (entering) may be
     composed in the display list; `A` stops receiving hit-test events as soon as the
     transition begins (`input` routes to `B` or is dropped during transition — `OQ-NAV-05`).
2. **Pop (`B → A`):**
   - `A` is already mounted; its scene is rebuilt/re-presented (no `on mount`).
   - `B` is unmounted **after** its exit transition completes (or immediately if duration = 0):
     - `on unmount` fires parent-before-children (§8.1).
     - Hooks (`Mount`, `Update`, `Unmount`) are cleared.
     - State slots are destroyed in reverse declaration order.
     - Async task scope for `B` is cancelled; any suspended frame drops its awaited child
       exactly once (verified in 9B.6b).
     - Dependency edges and render closures for `B` are removed.
3. **Replace (`A → B`):**
   - `B` mounts with a fresh `RouteId`.
   - `A` unmounts with the same teardown sequence as `pop`.
4. **Root exit:** triggers `UiRuntime::tree_shutdown()` for all remaining entries from top
   to bottom.

---

## 5. Transitions (Interaction with 9D Scene & Display List) **[Proposed]**

Screen transitions are **pure, engine-computed transforms** applied at display-list
composition time (9D stage ④). Layout IR v1 is never modified (RND-R-04).

### 5.1 MVP 4 transition kinds

| Transition | Visual transform | Geometry impact |
|---|---|---|
| `None` | Instant cut (duration `0 ms`). | None. |
| `Fade` | Opacity interpolation `0 → 1000` (permille integer) on entering/exiting screen. | None. |
| `SlideHorizontal` | X-translation offset in `LU` (engine-computed from viewport width × progress). Respects `Direction::Ltr` / `Direction::Rtl` mirroring. | None (offset applied at composition; `LayoutBox` frames untouched). |

### 5.2 Composition rule

During an active transition at normalized progress `p ∈ [0, 1000]` (fixed-point permille):
- Exiting screen `A` emits its `DisplayList` wrapped in a transition transform/opacity.
- Entering screen `B` emits its `DisplayList` wrapped in its complementary transform/opacity.
- Paint order: exiting screen below entering screen on `push`/`replace`; entering (`A`)
  below exiting (`B`) on `pop`.
- At `p == 1000`, the transition completes: the exiting screen is dropped from composition
  (and unmounted if `pop`/`replace`).

---

## 6. Basic Animation Subset & Deterministic Timing Model **[Proposed]**

### 6.1 MVP 4 subset

- Animated properties: **opacity** (0..1000 permille) and **translation X/Y** (integer LU).
- Easing curves (integer/rational approximations, no floating point in core):
  - `Linear`: `e(t) = t`
  - `EaseOutCubic`: deterministic fixed-point cubic approximation over `[0, 1000]`
- Duration: explicit integer milliseconds (`u32`, e.g. `250 ms`), never implicit platform
  defaults.

### 6.2 Deterministic timing (no wall-clock drift)

```text
AnimationClock {
  now_ms: u64,   // monotonic host-supplied tick in integer milliseconds
}

Animation {
  id:          u64,
  start_ms:    u64,
  duration_ms: u32,
  easing:      Easing,
}
```

- **Elapsed time:** `elapsed = now_ms.saturating_sub(start_ms)`.
- **Progress (permille):** `t = if duration_ms == 0 { 1000 } else { (elapsed.min(duration_ms) * 1000 / duration_ms) as u32 }`.
- **Interpolation:** pure integer arithmetic `lerp(a, b, p) = a + (b - a) * p / 1000`.
- The core **never reads** `std::time::Instant::now()` or any platform clock. The host
  (or deterministic test driver) supplies `now_ms` on each frame tick.

### 6.3 Host / frame driving

1. Host computes/advances `now_ms` (e.g. Choreographer on Android, CADisplayLink on iOS,
   synthetic steps in headless tests).
2. Host calls `step_animations(now_ms)` → produces active transition/animation transforms.
3. Engine rebuilds/emits the `DisplayList` for the active frame with those transforms.
4. Host presents via 9D `Renderer`.
5. When no animations remain active, the host stops requesting continuous frame ticks
   (idle, zero busy-loop).

---

## 7. Cross-Host Parity (NFR-LAY-01 / NFR-LAY-02)

- **No platform-native animation delegates** (no Android `ValueAnimator`/`FragmentTransition`,
  no iOS `UIView.animate`/`UINavigationController` transition) may drive Nexa route
  transitions or animated geometry/timing.
- For any sequence of `(NavOp, now_ms)` inputs, every host MUST produce:
  - the exact same `NavStack` state and `RouteId`s,
  - the exact same integer progress `p ∈ [0, 1000]`,
  - the exact same interpolated integer LU offsets and permille opacities,
  - the exact same `DisplayList` command stream.
- As in 9D/9E, visual pixel rasterization and frame pacing (actual FPS / dropped frames)
  are **not** claimed identical across hosts.

---

## 8. Invariants and Test Requirements

### 8.1 Invariants

| ID | Invariant |
|---|---|
| NAV-INV-1 | `NavStack` operations are pure and deterministic; `RouteId` is never reused. |
| NAV-INV-2 | Covered routes preserve their `State<T>` handles across `push` → `pop`. |
| NAV-INV-3 | Popped/replaced routes run full 9B.4 unmount (hooks cleared, state dropped in reverse order, tasks cancelled). |
| NAV-INV-4 | `LayoutIr` v1 is never mutated by navigation transitions or animations. |
| ANI-INV-1 | Animation progress and interpolation are integer-only and reproducible bit-for-bit for identical `(start_ms, duration_ms, now_ms, easing)`. |
| ANI-INV-2 | No core clock read (`Instant::now` / OS timer) exists in 9F. |

### 8.2 Minimum tests for 9F-impl

- `push` / `pop` / `replace` / `back` stack transitions & `RouteId` uniqueness.
- Same route pushed twice has isolated `State<T>`.
- State preservation: push `A → B`, mutate `A` state before push, pop `B → A` → `A` retains state.
- Unmount teardown on `pop`/`replace`: `on unmount` parent-before-children, hooks cleared, state dropped reverse-order, async task cancelled.
- Transition composition: `None`, `Fade`, `SlideHorizontal` (LTR and RTL) at `p = 0, 500, 1000`.
- Animation determinism: fixed `now_ms` sequence produces byte-identical `DisplayList` JSON across runs.
- `duration_ms == 0` completes immediately with no intermediate frame.
- Idle check: after `p == 1000`, `has_active_animations() == false`.

---

## 9. Open Questions

| ID | Exact question | Blocks | Owner |
|---|---|---|---|
| **OQ-NAV-01** | On `pop()` / `back()` with `len == 1`, should the runtime signal root-exit (allowing the host to finish the Activity/process) or treat it as a no-op? | Root back-button UX | 9F-impl + 9G |
| **OQ-NAV-02** | What is the source-language API syntax for declaring routes and triggering `push`/`pop`/`replace`? (Parser/sema/HIR are frozen.) | Nexa-source navigation programs | Upstream language spec |
| **OQ-NAV-03** | Should async tasks spawned by a covered (pushed-over) route continue running in the background or be paused/cancelled? | Resource usage & background state updates | 9F + 9B owner |
| **OQ-NAV-04** | When popping back to a covered route `A`, should focus restore to the element focused before `push`, or clear to `None` (per 9E OQ-A11Y-03)? | Keyboard/a11y UX on back navigation | 9E + 9F |
| **OQ-NAV-05** | Should pointer/key input during an active transition be dropped, queued, or routed to the entering screen? | Double-tap / mid-transition input races | 9F-impl |
| **OQ-NAV-06** | Is there a maximum navigation stack depth or memory cap for retained covered routes? | Memory-constrained Android devices | 9F + 9G |
| **OQ-ANI-01** | Should `EaseOutCubic` use a precomputed lookup table (1001 entries) or a closed-form integer polynomial? | Exact rounding agreement across hosts | 9F-impl |
| **OQ-ANI-02** | Are interrupted/reversed transitions (e.g. `pop` mid-`push`) in MVP 4 scope, or do they snap to target before starting the next transition? | Gesture-back smoothness | 9F-impl / 9G |
| **OQ-ANI-03** | **RESOLVED 2026-12-26 (ADR-0052, this session only).** The 9D `DisplayList` adds `PushTransform`/`PopTransform` and `PushOpacity`/`PopOpacity` as an additive `list_version` v2 bump.  v1 emission is unchanged and byte-identical. | Display-list composition for transitions | 9D + 9F |
| **OQ-ANI-04** | Should reduced-motion accessibility preference (`prefers-reduced-motion`) force `duration_ms = 0` in MVP 4? | A11Y parity for motion-sensitive users | 9E + 9F |
