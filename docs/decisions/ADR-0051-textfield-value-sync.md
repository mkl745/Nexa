# ADR-0051: TextField value ownership and on_input ordering (resolves OQ-RND-05) — 13C-textfield

- **Status:** Accepted (2026-12-26) — accepted solely inside the 13C-textfield session, for this item only; no carryover authorization to any other session, ADR, debt, or phase. The §7 "Not in scope" list remains in force and unauthorized to lift here (no Android JNI/EditText wiring, no IME composition policy, no `enabled` property, no OQ-A11Y-02 change). Nothing in this file authorizes work outside the 13C-textfield allowlist.
- **Date:** 2026-12-26 (proposed and accepted 2026-12-26, same day, by owner authorization of the 13C-textfield session; docs-only Proposed commit `6d0beba`).
- **Decision owners:** UI runtime (`runtime/nexa-ui`) and UI language/semantics maintainers
- **Related:** `docs/ui/UI_LANGUAGE.md` §4.7, §6.4, §7.2, §7.5; `docs/ui/STATE_MODEL.md` §6.2, §7.1; `docs/ui/RENDERING_ARCHITECTURE.md` §5.2, §6, §8.2–§8.5, §9; `docs/ui/ACCESSIBILITY.md` (OQ-A11Y-02, value field); `docs/ui/GRAPHICS_TYPOGRAPHY.md` (cross-reference); `docs/architecture/PHASE_13_PLAN.md` §5.13C; `docs/decisions/ADR-0024-render-tree-and-hybrid-presentation.md` and `ADR-0027-semantics-ir-and-a11y-requirement-wording.md` (Semantics IR, T-A11Y-PURITY); `docs/decisions/ADR-0050-p0-2-dispatch-site-owned-transfer.md` (dispatch-site pattern); `reports/PR_ANDROID_API35_REPORT.md` (10.5i input scope note — see Context).

## Context — OQ-RND-05, verbatim

> **OQ-RND-05** (`RENDERING_ARCHITECTURE.md` §10 register): *How does the
> rendering layer obtain a `TextField`'s current text without reading a
> `State<String>` during scene build or paint, and who writes the bound
> state before `on_input` runs?*
> Evidence: `UI_LANGUAGE.md` §4.7 declares `value: State<String>` and
> §7.2 requires the state to be updated before the handler runs; the
> committed node carries a state *handle* (`PropValue::State`), not the
> string; stage ③ may not read state (RND-R-05), and `LAYOUT_ENGINE.md`
> §7.9 leaves TextField intrinsic policy open.
> Owner: 9B + 9G.

Two facts were verified at the base head (`21b735b`, 2026-12-26) before
writing this ADR:

1. `runtime/nexa-ui/src/render/input.rs` `dispatch_input` transmits
   `NormalizedInput::TextEdit` as `on_input` with `payload = new_value`
   and invokes `UiRuntime::event_dispatch` — **nothing writes the bound
   state before the handler runs**. §7.2's "the bound `State<String>` is
   already updated when the handler runs" is unmet for the two-way bound
   case.
2. `build_scene` / `build_semantics` accept only the committed tree and
   `LayoutIr`; the committed `TextField` node carries `PropValue::State(h)`
   — a handle with no dereferencing path to the string — so the semantics
   `value` field for a bound `TextField` is always `None`
   (`KNOWN_LIMITATIONS.md` 9E entry).

The 13C-textfield commission (owner, 2026-12-26) resolved the direction of
the two candidate answers recorded in the RA register ("runtime/commit
layer exposes the resolved string in the committed snapshot (9B)" vs
"native leaf owns the text and reports it back (9G)"): **both, in their
lanes.** The host owns the live buffer (9G's half) and the runtime
commit/dispatch layer owns resolution and the pre-handler write (9B's
half). Neither stage reads `State<T>` during scene build, paint, scene
determinism, or the default semantics build; resolution is an explicit,
one-shot input.

## Decision

OQ-RND-05 is **RESOLVED** as of this ADR by the following contract (the
"ADR-0051 contract"). Implementation is authorized only inside the
13C-textfield session allowlist below.

1. **Native-leaf ownership is retained.** While a `TextField` is focused,
   the platform host owns the editable text buffer; there is no per-
   keystroke write to any committed tree, Scene, or Layout IR.
   `RENDERING_ARCHITECTURE.md` §8 remains in force, including RND-R-05
   (no state read during scene build / display list / scene determinism;
   presentation reads none).
2. **Write-then-dispatch (the ordering half).** In
   `dispatch_input` (`runtime/nexa-ui/src/render/input.rs`), for
   `NormalizedInput::TextEdit`:
   a. Resolve the target node; **if the target is absent from the current
      committed scene (stale), drop the input — no write, no handler.**
   b. Locate the committed target node's `value` property. If it is
      `PropValue::State(handle)` (1-based arena-index convention matching
      the C ABI; `0` = null), decode it against the runtime's state
      arena and write `new_value` into the slot when it is a live
      `State<String>` (shallow-copy semantics identical to `State::set`:
      `assert_write_allowed`, value replaced, owning component's context
      dirty-marked).
   c. **Only after a successful write** is `event_dispatch` called. When
      the `on_input` handler runs, the bound `State<String>` holds the
      full new text. User handlers observe post-write state; they do not
      write the bound state themselves.
3. **Fail closed on value-write failure.** If the bound handle is present
   but cannot be written (unknown/out-of-range handle; downcast failure
   (not a `String` slot); destroyed slot; a reentrant same-slot write
   attempt during an active `with`/`update`), the input is dropped with a
   distinct outcome `DispatchOutcome::ValueNotWritten(target)` and the
   handler is **not** invoked. No silent success, no partial state.
4. **Unbound / `Str`-typed `value` stays native-local.** If `value` is
   a `Str` or absent, there is no slot to write; dispatch proceeds
   unchanged with the full new text as payload. (An author who wants no
   two-way binding gets exactly the old behavior.)
5. **Semantics carry the value through an explicit resolution input —
   never by reading `State<T>` (the rendering-half).** `build_semantics`
   keeps its existing signature and behavior (TextField `value: None`).
   Two additive siblings are introduced:
   - `build_scene_with_values(committed, layout_ir, text_bindings,
     resolved: &BTreeMap<NodeId, String>) -> Result<Scene, SceneError>`
   - `build_semantics_with_values(committed, layout_ir, dir, focus,
     metrics_id, resolved: &BTreeMap<NodeId, String>) -> SemanticsIr`
   Both traverse as their default counterparts; a `TextField` node whose
   `NodeId` appears in `resolved` emits `Content::TextInput { value:
   Some(s), .. }` / `SemanticNode { value: Some(s), .. }` respectively.
   `resolved` is produced at commit time by the host via the new
   `UiRuntime::resolved_text_values(&committed)` helper, which walks the
   committed tree and, for each `TextField` carrying a bound
   `PropValue::State`, downcasts the slot to `State<String>` and copies
   its current string. Scene build, display-list build, paint, and the
   default semantics build never read `State<T>`; purity
   (A11Y-INV-1/A11Y-R-05, T-A11Y-PURITY) is preserved in the strict
   sense: output depends only on explicit inputs, and
   `resolved_text_values` is an explicit one-shot input factory, not a
   side channel.
6. **Determinism.** Same committed tree + same state contents ⇒ identical
   `resolved` map ⇒ byte-identical output of both `*_with_values` builds.
   The default builders are unchanged in observable output.
7. **Not in scope.** Android JNI/EditText text-edit wiring; the 9G input
   dispatch for keystrokes (10.5i deferred `TextField` edits; this ADR does
   not un-defer them); IME composition policy (`RENDERING_ARCHITECTURE.md`
   §8.5, unchanged); any `enabled` property for `TextField`; OQ-A11Y-02
   stays DECIDED not-MVP-4 (`disabled` stays `false`); OQ-A11Y-03
   (restoration) unchanged; clipboard; display-list/Layout IR schema
   changes; per-keystroke committed-tree writes; any frozen parser/sema/HIR
   change; any other OPEN OQ.
8. **Interaction with `InputEvent`.** The payload is the full new text
   (§7.2 unchanged); the pre-dispatch write means the handler's own
   `InputEvent { value }` equals the bound slot's content at dispatch
   time; executors must not reorder the write after the handler call.
9. **Two-way binding semantics.** The §6.4 "handle is the channel" rule is
   now backed by the runtime for the `on_input` path: the write marks the
   slot-owning component dirty exactly like `State::set`, so the next
   frame re-renders from the new text.

## Gate ledger

**None removed, none narrowed, none reworded.** `E0920`/`E0913`/`E0801` are
untouched. No gate is added. No new exception to the semantics-build purity
is introduced — reading a slot for the one-shot `resolved_text_values` copy
is the sanctioned path, not a semantics exception.

## Frozen-stage allowlist

**None.** No parser, sema, HIR, or MIR edit, no new toolchain feature,
no new diagnostic. All work is in `runtime/nexa-ui` (safe Rust), its
tests, and docs.

## Allowlist (when accepted, 13C-textfield session only)

| Path | Authorized change |
|---|---|
| `runtime/nexa-ui/src/render/scene.rs` | `Content::TextInput` gains `value: Option<String>`; add `build_scene_with_values`; `build_scene` delegates with an empty map |
| `runtime/nexa-ui/src/a11y/mod.rs` | `visit`/`derive` gain a resolved-values parameter; add `build_semantics_with_values`; `build_semantics` delegates with an empty map |
| `runtime/nexa-ui/src/render/input.rs` | write-then-dispatch pre-step for `TextEdit`; new `DispatchOutcome::ValueNotWritten` variant; Android-match update deferred to the host file below |
| `runtime/nexa-ui/src/lib.rs` | `pub(crate)` state-arena String write helper mirroring `State::set` (downcast `RefCell<StateCell<String>>`; `assert_write_allowed`; `mark_dirty`); `pub fn state_prop_handle<T: 'static>(&State<T>) -> Option<Handle>`; `pub fn resolved_text_values(&self, &Node) -> BTreeMap<NodeId, String>`; private `Context::from_path` |
| `runtime/nexa-ui-android/src/lib.rs` | exhaustive `DispatchOutcome` match gains the new variant (status text only) |
| `runtime/nexa-ui/tests/textfield_value_sync.rs` | NEW integration test: ordering, write-before-dispatch, fail-closed cases (unknown/destroyed/wrong-typed handle; stale target), unbound Str pass-through, semantics/scene value resolution, back-compat of default builds |
| `docs/ui/STATE_MODEL.md` | §7 dispatch contract: additive pointer to the pre-dispatch write paragraph |
| `docs/ui/UI_LANGUAGE.md` | §7.2 input row: additive ADR-0051 pointer (no normative wording change) |
| `docs/ui/RENDERING_ARCHITECTURE.md` | §8.3 TextEdit pre-dispatch cell, §8.5 deferral list, §10 OQ-RND-05 register row → RESOLVED (2026-12-26, ADR-0051), §"plan §5.13C" readiness row |
| `docs/ui/ACCESSIBILITY.md` | OQ-A11Y-02 adjacent wording + the OQ-RND-05 cross-references (no OQ-A11Y-02 decision change) |
| `docs/ui/GRAPHICS_TYPOGRAPHY.md` | OQ-RND-05 cross-reference → resolved pointer |
| `docs/release/KNOWN_LIMITATIONS.md` | 9E entry updated in place: value reaches semantics via the with-values builders; disabled unchanged (OQ-A11Y-02); in-place, counts preserved |
| `docs/release/UI_CAPABILITY_INVENTORY.md` | UI-09 limitation 4 updated in place (semantics value, with-values contract); gate re-checked |
| `docs/architecture/PHASE_13_PLAN.md` | additive 13C-textfield status pointer only |
| `reports/PHASE_13_13C_TEXTFIELD_REPORT.md` | NEW report |

No other path is authorized. If the session discovers it must touch a
frozen stage, the C ABI, the Android JNI path, or `SECURITY_REVIEW.md`,
it **stops and reports** rather than widening the allowlist.

## Verification

- Fail-before, honestly bounded: at the base head the new test fails
  (missing `build_semantics_with_values` / `state_prop_handle` /
  `ValueNotWritten` — compile-time absence of the contract); with the
  ordering/value-resolution behavior stubbed inert, the behavioral tests
  fail at runtime. No crash reproducer exists or is claimed.
- Pass-after matrix at both baselines (1.97.0 MSRV, 1.100.1 with
  doctests): two-way ordering (handler observes post-write value);
  unbound `Str` pass-through; bound write before handler; stale target →
  no write, no handler; unknown/destroyed/wrong-typed handle →
  `ValueNotWritten`, handler not invoked; semantics snapshot contains
  resolved `value`; default `build_semantics` byte-identical to before
  (`value: None` chain) and back-compat of `Content::TextInput` shape for
  existing assertions updated additively; Android host unchanged except
  the exhaustive match arm.
- No ASan/UBSan/LSan claim for this item: no unsafe Rust, no C ABI, no
  generated code, no drop-glue change (the 13A evidence class does not
  apply); the sanitizer CI jobs remain green by vacuity.
- Both baselines green; per-suite delta explained (one new integration
  suite `nexa-ui/tests/textfield_value_sync.rs`).
- Docs link gate green; `cargo fmt --check` clean; `ui_inventory_check.py
  --check` green.

## Consequences

- `InputEvent` handlers for two-way bound `TextField`s observe the new
  value in the bound slot and in `event.value`; unaware code is
  unaffected.
- A bound `TextField` in a default semantics build still reports
  `value: None`; hosts that want the value in the Semantics IR must call
  the `_with_values` builder (Android 9G host integration is a later
  session; nothing in this ADR claims an Android device run).
- The committed snapshot carries no new per-keystroke state; commits stay
  at interactive rate.
- OQ-RND-05 is closed; OQ-A11Y-02, OQ-A11Y-03, OQ-A11Y-05, OQ-RND-04,
  OQ-RND-07, OQ-RND-10, IME composition policy, and X-29 remain open and
  untouched.
