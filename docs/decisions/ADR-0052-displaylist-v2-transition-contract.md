# ADR-0052: Additive DisplayList v2 transform/opacity contract (resolves OQ-ANI-03) — 13C-animations

- **Status:** Accepted (2026-12-26) — accepted solely inside the 13C-animations session, for this item only; no carryover authorization to any other session, ADR, debt, or phase. Nothing in this file authorizes work outside the 13C-animations allowlist below. The §5 "Out of scope" list remains in force and unauthorized to lift here (no Android JNI/Choreographer wiring beyond the existing lifecycle map, no iOS, no DisplayList command beyond the four named, no ADR-0029 acceptance, no frozen-stage edit).
- **Date:** 2026-12-26 (proposed and accepted 2026-12-26, same day, by owner authorization of the 13C-animations session; docs-only Proposed commit `4276f5e`).
- **Decision owners:** UI runtime (`runtime/nexa-ui`) and 9D/9F maintainers
- **Supersedes (in part, this item only):** the acceptance clause of
  [ADR-0035](ADR-0035-native-pixel-renderer-workstream.md) —
  *"This acceptance does not resolve 9F `OQ-ANI-03` or authorize DisplayList
  transform/opacity commands…"* — is superseded **only** for the additive v2
  commands accepted here. ADR-0035 remains in force for everything else
  (10.5i scope, minSdk policy, glyph subset, no Android ABI change, no frozen
  stages). ADR-0035's pointer text stays in its file unchanged (historical
  record); the supersession is recorded here and in the 13C-animations
  report.
- **Related:** `docs/ui/NAVIGATION_ANIMATION.md` §5.2, §6, §9 (OQ-ANI-03);
  `docs/decisions/ADR-0024-render-tree-and-hybrid-presentation.md` (value-based
  Scene/DisplayList), `ADR-0029-navigation-stack-and-deterministic-animation-timing.md`
  (**still Proposed — this ADR does not accept it**), `ADR-0032-shared-preview-contract.md`
  (SVG/TUI projections), `docs/ui/RENDERING_ARCHITECTURE.md` §6, §8, §10;
  `docs/architecture/PHASE_13_PLAN.md` §5.13C item (3);
  `docs/ui/NATIVE_PIXEL_RENDERER.md` (Android Canvas backend);
  `reports/PHASE_09_9G_REPORT.md` (10.5i deferred-transitions decision).

## Context — OQ-ANI-03, verbatim

> **OQ-ANI-03** (`NAVIGATION_ANIMATION.md` §9 register): *Should the 9D
> `DisplayList` add `PushTransform`/`PopTransform` and `PushOpacity`/`PopOpacity`
> commands as an additive `list_version` bump (v2)?*
> Blocks: Display-list composition for transitions. Owner: 9D + 9F.

Facts verified at the base commit (`6a42e4d`, 2026-12-26) before writing
this ADR:

1. `DisplayList` carries `list_version` (`LIST_VERSION = 1` in
   `runtime/nexa-ui/src/render/display_list.rs`) and `Command` is the v1
   command set (`FillRect`, `PushClip`/`PopClip`, `DrawText`, `TextPlaceholder`,
   `DrawImagePlaceholder`, `PresentNativeLeaf`, `FocusIndicator`). RA §6.2:
   *"Adding a command is an additive, versioned change to `list_version`."*
2. `TransitionTransforms` / `TransitionState` / `transition_transforms` already
   exist (`runtime/nexa-ui/src/nav/animation.rs`, Phase 09 9F): deterministic
   integer permille opacity and LU X-offsets for exiting/entering routes.
   **No path carries them into a `DisplayList`.**
3. `hit_test` (`runtime/nexa-ui/src/render/input.rs`) iterates
   `display_list.commands` in reverse and tests `node.frame` with no notion
   of a composition-time transform — there is nothing to inverse-map today.
4. The Android pixel renderer (`runtime/nexa-ui-android/src/renderer.rs`)
   fails closed on `list_version != 1`; the Java Canvas dispatcher
   (`runtime/nexa-ui/src/android/templates/NexaCanvasRenderer.java.template`)
   validates exact operation-count keys.
5. The SVG preview (`tools/nexa-preview/src/svg.rs`) projects v1 lists;
   the TUI preview (`tools/nexa-preview/src/tui.rs`) projects the committed
   `Node` tree, not the display list.
6. 10.5i shipped the pixel renderer **without** animated transitions, by
   owner-approved deferral, pointing at this OQ.

## Decision

OQ-ANI-03 is **RESOLVED**: **yes — additively, as an opt-in v2 command set.**

### 1. The v2 contract (the "ADR-0052 contract")

Four new commands, an **additive** bump to `list_version`:

| Command | Fields | Semantics |
|---|---|---|
| `PushTransform` | `node`, `offset_x_lu: i32`, `offset_y_lu: i32` | Opens a translation scope for the subtree until the matching `PopTransform { node }`. |
| `PopTransform` | `node` | Closes the matching scope; balance enforced. |
| `PushOpacity` | `node`, `opacity_permille: u32` (`0..=1000`) | Opens an opacity scope until the matching `PopOpacity { node }`. |
| `PopOpacity` | `node` | Closes the matching scope; balance enforced. |

Rules (normative for all emitters/consumers):

1. A `DisplayList` containing **≥1 v2 command MUST carry `list_version: 2`**.
   A list with zero v2 commands MUST carry `list_version: 1`.
   `emit_display_list` (v1) and its observable output — commands, order,
   `to_json()` bytes — are **byte-identical** to today.
2. **Nested transforms add** (saturating at `i32`). **Nested opacities
   multiply in permille**: effective permille = `floor(parent * child / 1000)`,
   saturating at 0. `1000` is the identity; `0` is fully transparent. Integer
   arithmetic only — no floats anywhere in this path.
3. Scope pairing is strict and **LIFO per kind, and non-interleaving per
   node across kinds in practice**: each `Push*` opens a scope tagged
   `(node, kind)`; the matching `Pop*` must name the same `node` and `kind`.
   A pop whose innermost open scope **of the same kind** has a different
   `node` is a structural error; consumers MUST fail closed with a typed
   error (mirroring `PopClip` balance handling) — never skip, reorder, or
   silently balance. A v2 list MUST be balanced at end of list.
4. **Transforms apply to everything in scope, including clips** (uniform
   translation of all geometry; consistent for both paint and hit-test).
   `PushClip` inside a transform scope is offset with its scope for
   hit-testing and for renderers that clip. `PopClip` remains
   newest-first as in v1; transform/opacity pops never unbalance clips
   (clip stack and transform/opacity stacks are independent, both must be
   balanced at list end).
5. **Input hit-testing** inverse-maps the pointer: for commands inside
   translation scopes, the effective LU point is `p − Σ(scope offsets)`
   before frame/clip containment is evaluated. Opacity never inhibits hit
   testing: an entering screen is hittable where painted, regardless of
   permille. **OQ-NAV-05** (input routing during an active transition)
   remains **OPEN** — nothing in this ADR decides it; `dispatch_input`
   keeps its current routing (topmost enabled hit node).
6. v2 commands never alter `LayoutIR` or `Scene` frames (RND-INV-3/10); the
   translation is applied at display-list composition and at render time
   only. `Focus` remains a paint input; a focus indicator inside a scope is
   drawn at the scope-relative frame (translated with its scope).
7. **`PresentNativeLeaf`** inside a scope is presented at the engine-computed
   frame **plus the cumulative translation** (px, exact integer conversion);
   the host still may not resize it. Opacity applies to the native leaf only
   if the platform composes it with an alpha layer; the Android path does
   **not** alpha native slots in this session (documented in the packet
   diagnostics; unchanged from 10.5i).

### 2. Emission API (additive)

- `LIST_VERSION` stays `1`; new `LIST_VERSION_V2: u32 = 2`.
- New emitter sibling (v1 emitter untouched):
  `emit_route_transition(exiting: &Scene, entering: &Scene, focus: Option<&NodeId>, tf: &TransitionTransforms, exiting_below: bool)`
  returns the composed v2 `DisplayList` (or `SceneError` — see §4). It:
  - requires `exiting.viewport == entering.viewport` (width/height/dir/
    metrics_id, in LU); mismatch ⇒ `SceneError::TransitionViewportMismatch`
    (new additive variant) — no composite is emitted on mismatch;
  - paints the layers in scope order: `exiting_below = true` (push/replace)
    emits exiting first then entering; `false` (pop/back) emits entering
    first then exiting (NA §5.2);
  - wraps each layer's command range in
    `PushTransform(<route root>, offset_x_lu, 0) … PopTransform` and
    `PushOpacity(<route root>, opacity_permille) … PopOpacity`
    (opacity innermost; transform outermost);
  - emits diagnostics from both layers in paint order; focus indicator logic
    is unchanged (a focus identity belongs to exactly one layer's scene);
  - always produces `list_version: 2` (it contains v2 commands by
    construction).
- `Scene` and the LayoutIR schema are untouched; **9C stays frozen.**
- `hit_test` inverse-maps cumulative translation scopes described in (1.5);
  `hit_test_px` is unchanged (delegates).

### 3. Consumers

- **Android pixel renderer** consumes v2 (this session): new validated
  `CanvasOp::PushTransform`/`PushOpacity` (+ paired pops); the frame packet
  gains additive `transform_ops`/`opacity_ops` counts and a `list_version`
  field; legacy keys unchanged; `schema` stays `nexa.android.canvas-frame/1`;
  Java dispatcher gains matching arms (push: `canvas.save(); translate(px, px)` /
  `saveLayerAlpha`; pop: `restoreToCount`) and count validation; a
  `list_version` of anything but 1 or 2 fails closed.
- **SVG preview** consumes v2 (this session): scopes project as nested
  `<g transform="translate(dx dy)" opacity="p/1000">` with an in-document
  comment marking the static approximation (no animation playback);
  pops close groups. v1 lists byte-identical output.
- **TUI preview** (this session): unchanged projection; an optional
  caller-supplied annotation line (e.g. `Some("transition: slide-horizontal p=500")`)
  adds exactly one `[transition: …]` footer line; default output identical
  to today.
- **Web viewer / perf bin**: no v2 consumer exists there; they continue to
  handle v1 lists only. A v2 list passed to a v1-only consumer MUST fail
  closed with a typed error — never silently misrendered.

### 4. Determinism

Same scenes + same transforms ⇒ byte-identical v2 `to_json()` (golden-test
obligation; integer-only math; emission order fixed by the paint-order
rule). Golden-frame tests pin `None`/`Fade`/`SlideHorizontal` at fixed
`now_ms` (`p = 0, 500, 1000`; LTR and RTL).

### 5. Out of scope (explicitly)

Android JNI/EditText or Choreographer *wiring* beyond the existing
`ResumeFrames`/`PauseFrames` lifecycle mapping (host pump, not this ADR);
iOS; any DisplayList command beyond the four named; any Layout IR /
Scene / Paragraph-schema change; **any parser/sema/HIR/MIR edit**; OQ-NAV-05
input routing during transitions; reduced motion (OQ-ANI-04); easing
rounding (OQ-ANI-01); interrupted transitions (OQ-ANI-02); `enabled`;
per-keystroke committed-tree updates; acceptance of ADR-0029; **13B /
13C-pending-future / 13D / later items**; any frozen-stage allowlist beyond
"None" below.

## Gate ledger

**None removed, none narrowed, none reworded.** v1 gates are retained;
v2 consumers add additive checks only (Android packet count validation).
`E0920`/`E0913`/`E0801` untouched. No new exception to the 9D purity rule:
the transform/opacity application happens in stage ④/⑤ composition, not in
scene build.

## Frozen-stage allowlist

**None.** No parser, sema, HIR, or MIR edit; no new toolchain feature; no
new diagnostic; no C ABI change; no `unsafe` added or removed; no new
crates.io dependency. All changes are in `runtime/nexa-ui` (safe Rust),
`runtime/nexa-ui-android`, the Android Java packet dispatcher template,
preview projections, tests, and docs.

## Allowlist (when accepted, 13C-animations session only)

| Path | Authorized change |
|---|---|
| `runtime/nexa-ui/src/render/display_list.rs` | additive v2: `LIST_VERSION_V2`; four new `Command` variants; `emit_route_transition`; `TransitionTransforms`-typed composition; v1 emission byte-identical |
| `runtime/nexa-ui/src/render/transition.rs` (NEW) | composition orchestration (paint order, viewport check, wrap) if not folded into `display_list.rs` |
| `runtime/nexa-ui/src/render/scene.rs` | additive `SceneError::TransitionViewportMismatch` variant only |
| `runtime/nexa-ui/src/render/input.rs` | hit-test inverse mapping of cumulative translation scopes; no dispatch-behavior change |
| `runtime/nexa-ui/src/render/mod.rs` | re-exports for the new API only |
| `runtime/nexa-ui/src/nav/animation.rs` | unchanged (consumed as-is) |
| `runtime/nexa-ui-android/src/renderer.rs` | v2 acceptance; `CanvasOp::PushTransform`/`PushOpacity`; additive packet keys; v1 packets byte-identical |
| `runtime/nexa-ui/src/android/templates/NexaCanvasRenderer.java.template` | matching op arms + additive count validation (template; no new class files, no permission changes) |
| `tools/nexa-preview/src/svg.rs` | v2 arms: nested `<g transform opacity>` approximation; v1 output byte-identical |
| `tools/nexa-preview/src/tui.rs` | optional one-line transition annotation; default output unchanged |
| `runtime/nexa-ui/tests/route_transition_v2.rs` (NEW) | v1 byte-compat, v2 composition/order, hit-test through transform, determinism/golden frames, fail-closed consumers |
| `docs/ui/NAVIGATION_ANIMATION.md` | OQ-ANI-03 register row → RESOLVED (2026-12-26, ADR-0052); pointer text only |
| `docs/ui/RENDERING_ARCHITECTURE.md` | §6.2 additive v2 sub-table; §6.1 `list_version` note; §6.3 emission-rule note; §10 OQ row if present; non-goals §1 cross-ref |
| `docs/ui/NATIVE_PIXEL_RENDERER.md` | v2 consumption subsection (op mapping, counts, alpha handling, unchanged exclusions) |
| `docs/ui/SVG_PREVIEW.md` | static nested-group approximation note |
| `docs/tooling/TUI_PREVIEW.md` | transition annotation note |
| `docs/ui/IOS_AND_OTHER_PLATFORMS.md` | v2 note: no platform-native animation delegates (unchanged rule); no iOS claim |
| `docs/tooling/PREVIEW_ARCHITECTURE.md` | transition projection row annotation (if present) |
| `docs/release/KNOWN_LIMITATIONS.md` | in-place annotation: animated transitions now available via additive DisplayList v2 (ADR-0052); MVP 4 keeps scope limits; counts unchanged |
| `docs/release/UI_CAPABILITY_INVENTORY.md` | in-place annotation (existing row, no new bullets, counts unchanged) |
| `docs/architecture/PHASE_13_PLAN.md` | additive 13C-animations status pointer only |
| `reports/PHASE_13_13C_ANIMATIONS_REPORT.md` | NEW report |

No other path is authorized. If the session discovers it must touch a frozen
stage, the C ABI, the Android JNI path, the Java class list beyond the
dispatcher arms above, or `SECURITY_REVIEW.md`, it **stops and reports**
rather than widening the allowlist.

## Verification

- v1 byte-compatibility test: `emit_display_list` output JSON equals the
  v1 golden for a fixed scene (locked literal).
- Fail-before: the new test file fails to compile/link against base sources
  (missing `emit_route_transition`, missing v2 commands, missing hit-test
  inverse mapping) — recorded in the report.
- Both baselines as available: 1.100.1 full workspace locally; 1.97.0 via CI
  MSRV job (see report §0 note on sandbox provisioning).
- No ASan/LSan claim (no `unsafe`, C ABI, or codegen change).
