# Accessibility Model (Phase 09 9E — Design Contract)

- **Status:** Design complete; **PROPOSED**. No implementation exists. Acceptance is
  pending a user decision (`ADR-0027` Semantics IR and the `NFR-A11Y-01` wording).
  This document **resolves OQ-RND-02** (accessibility data lives in a separate, versioned
  Semantics IR keyed by `NodeId`, not in the 9C Layout IR), and resolves OQ-RND-03
  (derived focus order), OQ-RND-08 (role vocabulary), and OQ-RND-09 (font scale selects a
  metrics table and relays out).
- **Date:** 2026-12-19
- **Owner:** Phase 09 9E (`UI_LANGUAGE.md` §1.2: "Graphics, typography, theming,
  accessibility model, RTL").
- **Decision records:** `ADR-0027` (Semantics IR placement and `NFR-A11Y-01` wording),
  `ADR-0025` (text pipeline — font scale and metrics identity), `ADR-0026` (theme tokens —
  contrast, colour), `ADR-0024` (scene/display list — focus as a paint input).
- **Report:** `reports/PHASE_09_9E_DESIGN_REPORT.md`.
- **Companion:** `docs/ui/GRAPHICS_TYPOGRAPHY.md` (text pipeline, theme tokens, graphics).

## Markers used in this document

| Marker | Meaning |
|---|---|
| **[Decided]** | Backed by an existing normative document. Cited inline. |
| **[Proposed]** | This design's choice. Needs acceptance (ADR-0027 and the §13 questions). |
| **[OPEN OQ-A11Y-nn]** | Cannot be decided from existing evidence. §13 lists the exact question. |

`OQ-A11Y-nn` identifiers are new here. This document resolves `OQ-RND-02`, `OQ-RND-03`,
`OQ-RND-08`, and `OQ-RND-09`; it leaves `OQ-RND-04`, `OQ-RND-07`, and
`OQ-RND-10` open and cross-references them.

---

## 1. Scope

### 1.1 In scope

1. The **data model**: a versioned Semantics IR, its node schema, role vocabulary, state,
   and focus order (§3–§5).
2. **Where the data lives** and the resulting `NFR-A11Y-01` wording revision (§4).
3. **Labels and text alternatives**, including diagnostics for missing ones (§5).
4. **Focus and keyboard navigation**: focusability, traversal, activation, visibility,
   restoration (§6).
5. **Scalable text** and its interaction with layout parity (§7).
6. **High contrast** and colour-use rules (§8).
7. **Touch targets** and the lint boundary (§9).
8. What is explicitly **not** claimed, and the verification obligations (§10–§12).

### 1.2 Out of scope

- Platform accessibility APIs and node trees: Android `AccessibilityNodeInfo`/TalkBack,
  iOS VoiceOver, Web ARIA. Mapping and lifetime are 9G's; the *intent* table in §10 is not
  an implementation.
- Screen-reader behaviour verification, device testing, and assistive-technology
  conformance claims — none is possible in this sandbox.
- Text shaping and theme values (`GRAPHICS_TYPOGRAPHY.md`).
- New source properties. **No role, focus-order, checked/expanded, hint, or live-region
  property is added**; every one of those would be an additive §4.7 change plus sema work in
  frozen stages, and is recorded as an open question (§13).
- Navigation, animation (9F), and any implementation.

### 1.3 Ownership boundary

| Concern | Owner | 9E's relationship |
|---|---|---|
| Semantics IR model, role vocabulary, derivation rules, focus model | **9E (this document)** | Owned here. |
| Scene attachment of semantics, focus as a paint input, hit testing | 9D (`RENDERING_ARCHITECTURE.md` §§5.2, 8, 9) | 9E fills the semantics the scene carries. |
| Layout IR | 9C | **Untouched**; no a11y field is added (§4). |
| Font scale → metrics table → relayout | 9E + 9C interface | 9E defines the scale ladder and its identity (§7). |
| Platform a11y mapping, keyboard event sources, IME | 9G | 9E defines the abstract model 9G projects. |
| Preview a11y dumps and lints (P-series) | Phase 10 | Consumer of the Semantics IR. |

---

## 2. Requirements

- **A11Y-R-01 (Completeness).** Every interactive node MUST have a semantic node with a
  role, a resolved label, its state, and a defined focus order. *[Decided: NFR-A11Y-01.]*
- **A11Y-R-02 (Stable identity).** Semantic nodes MUST be keyed by the same `NodeId` used by
  layout, the scene, and dispatch; no second identity space is introduced.
  *[Proposed; follows `RENDERING_ARCHITECTURE.md` RND-INV-7.]*
- **A11Y-R-03 (Derived by default).** Semantics MUST be derivable from element kind and
  committed props alone, because no source a11y property exists beyond `a11y_label`.
  *[Proposed; `UI_LANGUAGE.md` §4.7.]*
- **A11Y-R-04 (No layout effect).** Semantics and focus MUST NOT change geometry: no
  relayout on focus change, and a11y data is not a layout input.
  *[Proposed; follows NFR-LAY-01/02 and RND-INV-10.]*
- **A11Y-R-05 (Deterministic order).** Focus order and semantic-node order MUST be
  deterministic functions of the committed tree. *[Proposed; NFR-COR-03.]*
- **A11Y-R-06 (Visible focus).** Keyboard focus MUST be visibly indicated on every
  focusable node. *[Decided: `PREVIEW_ARCHITECTURE.md` §2 "visible focus indicator";
  Proposed: the display-list mechanism in §6.4.]*
- **A11Y-R-07 (Scalable text).** Text MUST scale with the user's font-size setting without
  clipping or overlapping, and without silently changing measured geometry.
  *[Decided: NFR-A11Y-01 context, `PREVIEW_ARCHITECTURE.md` §5 font scale presets;
  Proposed: the mechanism in §7.]*
- **A11Y-R-08 (Contrast).** Default themes MUST meet the contrast targets in §8 for
  text-on-surface pairs, and high contrast MUST be available.
  *[Decided in substance: `PREVIEW_ARCHITECTURE.md` §3 WCAG AA contrast lint; Proposed: the
  numeric targets and the high-contrast theme.]*
- **A11Y-R-09 (No colour-only meaning).** *[Decided: NFR-A11Y-02.]*
- **A11Y-R-10 (Honest gaps).** A missing label, an unsupported role, or an unverified
  platform behaviour MUST produce a diagnostic or an explicit non-claim, never a silent
  assumption. *[Proposed; NFR-COR-05.]*

**Non-requirements.** Screen-reader pass rates, platform-conformance claims, localisation of
announcements, and any a11y performance figure. None is claimed anywhere in this repository
today, and nothing here creates one.

---

## 3. Data model: Semantics IR v1

### 3.1 Shape *[Proposed]*

```text
SemanticsIr {
  version:      u32,               // 1; owned by 9E
  layout_version: u32,             // provenance: the LayoutIr::model_version it accompanies
  viewport_dir: Ltr | Rtl,
  root:         SemanticNode,
  diagnostics:  [SemanticDiagnostic],
}

SemanticNode {
  id:       NodeId,                // exactly the layout/scene identity
  role:     SemanticRole,          // §3.2
  label:    Option<String>,        // resolved text alternative (§5)
  hint:     Option<String>,        // always None in v1: no source property; NOT MVP 4 (§3.5)
  value:    Option<String>,        // TextField content; resolved per ADR-0051 (build_semantics_with_values)
  state:    SemanticState,
  focusable: bool,
  focus_order: Option<u32>,        // preorder index over focusable nodes (§6)
  children: [SemanticNode],        // pruned tree, committed order
}

SemanticState {
  disabled: bool,
  focused:  bool,                  // from the renderer's focus input, not from state
  checked:  Option<bool>,          // NOT MVP 4 — no primitive can express it (§3.5)
  expanded: Option<bool>,          // NOT MVP 4 — ditto
  busy:     Option<bool>,          // NOT MVP 4 — ditto
}
```

Rules:

- The tree is the committed tree **pruned** to semantic nodes: geometry-only containers are
  removed, their semantic descendants attached to the nearest surviving ancestor. `Scroll`
  survives as a container so a platform can announce a scrollable region (§3.4).
- `Fragment` never appears (flattened by 9C).
- Every field is a deterministic function of (committed tree, `dir`, focus input, theme
  scale) — no clock, locale, or platform read (A11Y-R-05).
- `SemanticsIr` is a **value**, produced by a pure function, like the Scene:

```text
build_semantics(committed, layout_ir, dir, focus, metrics_id) -> SemanticsIr
```

### 3.2 Role vocabulary v1 *[Proposed — resolves OQ-RND-08]*

A closed set for MVP 4. Roles are neutral identifiers; the platform projection is 9G's.

| Role | Derived from | Notes |
|---|---|---|
| `button` | `Button` | Activatable; carries `disabled`. |
| `text_input` | `TextField` | Editable; carries `value`; the only focusable text entry. |
| `text` | `Text` | Static text; `label` is the content. |
| `heading` | `Text` with `role: Heading` | Heading semantics; **level 1** in v1 (no level vocabulary exists — §13). |
| `image` | `Image` | `label` from `a11y_label`; an unlabelled image is a diagnostic. |
| `scroll_view` | `Scroll` | Container; announces a scrollable region. |
| `container` | — | **Reserved**: not emitted for geometry-only nodes; emitted exactly once as the root-anchor structural wrapper — the single exception below. |

**The one exception (root anchor, recorded by 9E-impl 2026-12-19).** When pruning leaves
top-level survivors with no surviving ancestor — the committed root is a
`Column`/`Row`/`Stack`/`Spacer`/`Fragment` and semantic nodes exist beneath it —
`SemanticsIr.root` is the committed root's own `NodeId` carrying this reserved
`container` role as a purely structural wrapper: `label`/`hint`/`value` `None`, not
focusable, children = the survivors in committed order. This keeps A11Y-INV-2 (every id
exists in the Layout IR and scene), the single-root schema of §3.1, and §3.4 paint order
intact without inventing a primitive, a property, or a label. `container` is emitted
nowhere else in MVP 4. *(Test: `t_a11y_root_anchor_column_wrapper_exception` in
`runtime/nexa-ui/src/a11y/tests.rs`.)*

Unknown element kinds produce a diagnostic and no semantic node (fail-visible, A11Y-R-10).
Adding a role is an additive `version` change to this IR.

### 3.3 Derivation per primitive

| Primitive (`UI_LANGUAGE.md` §4.7) | role | label | state | focusable |
|---|---|---|---|---|
| `Column` / `Row` / `Stack` | — (pruned) | — | — | no |
| `Scroll` | `scroll_view` | — | — | no |
| `Spacer` | — (pruned) | — | — | no |
| `Text` | `text` or `heading` | the text content | — | no |
| `Button` | `button` | `a11y_label` else `label` | `disabled = !enabled` (absent = enabled) | `enabled` |
| `TextField` | `text_input` | `placeholder` (or diagnostic) | `disabled = false` (no `enabled` property exists) | yes |
| `Image` | `image` | `a11y_label` else diagnostic | — | no |

Three structural facts are worth stating because they are limitations, not oversights:

1. **`TextField` cannot be disabled**: `UI_LANGUAGE.md` §4.7 gives it no `enabled`
   property. A disabled state is therefore always `false` in v1. **Not MVP 4** (§3.5,
   OQ-A11Y-02).
2. **`checked`/`expanded`/`busy` have no source trigger**: there is no checkbox, switch,
   disclosure, or progress primitive. The fields exist so the model does not have to change
   when one arrives; they are always `None` in MVP 4 (§3.5, OQ-A11Y-01).
3. **`hint`, live regions, and heading levels above 1 have no source trigger** either: there
   is no description/summary mapping, no announcement primitive, and no level vocabulary.
   **Not MVP 4** (§3.5, OQ-A11Y-01).

### 3.5 MVP 4 scope of the vocabulary (decided 2026-12-19, 9E-followup)

The 9E-design pass left one question open: does the source language gain accessibility
properties so every field in this IR has a trigger (option **a**), or are the fields without a
trigger declared out of MVP 4 scope (option **b**)? **Option (b) is adopted.** No parser, sema,
or HIR change is made, and no accessibility semantics are invented to fill the gaps.

The fields stay in the schema so the model does not churn when a trigger arrives; the table
below is the scope statement, and it is the list a reader should consult before claiming a
field is implemented.

| Field / capability | MVP 4 status | Why it has no trigger | Revisit criteria | Gate |
|---|---|---|---|---|
| `role`, `label`, `focusable`, `focus_order`, `disabled` (Button), `value`/`focused` | **Emitted** | Derivable from `UI_LANGUAGE.md` §4.7 primitives | — | — |
| `checked` | **Not MVP 4** — always `None` | No checkbox/switch/toggle primitive; `Button` carries no selected state | A checkable or selectable primitive ships, or a `checked` source property is approved | Language increment (see below) |
| `expanded` | **Not MVP 4** — always `None` | No disclosure/expander primitive and no list/tree semantics | A disclosure primitive ships (likely with 9F lists/trees) | Language increment |
| `busy` | **Not MVP 4** — always `None` | No progress/loading primitive | A progress primitive ships, or async action state becomes observable | Language increment |
| `hint` | **Not MVP 4** — always `None` | No description/summary property; `a11y_label` is a label, not a hint | A form-heavy screen needs both label and hint, or localisation needs a second string | Language increment |
| Live regions / announcements | **Not MVP 4** — not in the IR at all | No announcement primitive, no politeness vocabulary, and 9G's mapping is unwritten | A screen must announce an update (usually with async actions, 9F) | Language increment + 9G |
| Heading level > 1 | **Not MVP 4** — level is 1 | `TextRole` has `Heading` but no level; adding levels is a style/vocabulary change | A document-like screen needs an outline | Language increment |
| `TextField` `disabled` | **Not MVP 4** — always `false` | §4.7 gives `TextField` no `enabled` property | Forms need to disable input while validating | Language increment (OQ-A11Y-02) |
| Container/group labels (`container` role) | **Not MVP 4** — pruned; **one exception**: the root-anchor structural wrapper of §3.2 carries `container` with no label | No primitive can label or group a container | Grouping is needed for a real screen | Language increment |

**The deferred increment (recorded, not adopted).** If a revisit trigger fires, the increment
is a `UI_LANGUAGE.md` §4.7 addition — one property at a time, each with a Compact and a Pro
surface and an equivalence pair (`STATE_MODEL.md` §17), sema validation, and probably HIR
property lowering. Those stages are **frozen**: the increment needs explicit approval before a
single line is written, and none of it is proposed here. The ordering that follows from the
table is `a11y_hint`/`heading level` first (they serve existing primitives), then the state
fields (they need primitives that do not exist).

**What this decision does not do.** It does not declare the fields forbidden, does not remove
them from the IR, and does not weaken NFR-A11Y-01: every node MVP 4 can express still carries
role, label, state, and focus order; the absent values belong to nodes that cannot exist in the
MVP 4 vocabulary. It also does not invent any semantics for the missing fields — for example
`busy` stays a tri-state that is always `None` rather than being guessed from async state.

### 3.4 Ordering

Semantic nodes appear in the **committed preorder** of the surviving nodes, which is the same
order the display list paints (`RENDERING_ARCHITECTURE.md` RND-INV-5). Screen-reader
traversal order is therefore the visual order, with no separate sort key. A platform that
reorders by geometry (some do) may differ; that is 9G's mapping and is outside the claim.

---

## 4. Where the data lives (resolves OQ-RND-02)

### 4.1 Decision

**Accessibility data lives in a separate, versioned Semantics IR, keyed by `NodeId` — not
inside the 9C Layout IR.** *[Proposed; ADR-0027 decision 1.]*

### 4.2 Why not inside the Layout IR

`NFR-A11Y-01` said "every interactive UI node **in Layout IR**", but:

1. The 9C v1 schema (`runtime/nexa-ui/src/layout/ir.rs`) has no a11y field, and the Layout IR
   is deliberately a *geometry* data model (`LAYOUT_ENGINE.md` §1.1, §4).
2. **OQ-LAY-15 (resolved)** makes 9C the schema owner and 9D/Phase 10 lossless consumers;
   9D and 9E may not add a field. A v2 with an `a11y` field is a 9C decision with golden-byte
   consequences (`V-LAY-C` asserts exact JSON bytes) and a Phase 10 schema-freeze impact
   (`ROADMAP.md` gate 4).
3. Semantics change for reasons geometry does not (role vocabulary, focus, platform
   mapping) and should version independently — the same argument that put Scene and display
   list *beside* the IR in 9D (ADR-0024).
4. Nothing in the requirement's *substance* depends on co-location: the requirement is that
   every interactive node carries role, label, state, and focus order, and that it is mapped
   to the platform. A sibling IR keyed by the same identity satisfies that, and it is
   producible and testable without touching 9C.

### 4.3 The NFR revision (documented, not silent)

`NFR-A11Y-01` is reworded so that its requirement is unchanged in substance and its
location is explicit: every interactive UI node must carry the semantics in the **Semantics
IR keyed by that node's `Layout IR` identity**, rather than "in Layout IR". The revision is
recorded in the requirement itself with a dated rationale, and `ADR-0027` records the
alternatives. Nothing is weakened: completeness, state, and focus order remain mandatory,
and the mapping obligation stays.

If a future 9C decision *does* put a11y fields in a Layout IR v2, the Semantics IR survives
as the projection layer and the join becomes cheaper; no 9E design element is invalidated.

### 4.4 What 9E does not touch

- The Layout IR and its `model_version` (stays 1).
- The `TextMetrics` interface (except the additive provenance question, OQ-TXT-01, which is
  9C's).
- The 9D scene/display-list model. The scene already carries `Semantics`
  (`RENDERING_ARCHITECTURE.md` §5.2); the Semantics IR is the canonical, prunable form that
  the scene's semantic fields project into.

---

## 5. Labels and text alternatives

### 5.1 Resolution order *[Proposed]*

| Primitive | Order |
|---|---|
| `Button` | `a11y_label` → `label` |
| `Image` | `a11y_label` → none (diagnostic) |
| `TextField` | `placeholder` → none (diagnostic) |
| `Text` / heading | the text content (never empty: an empty `Text` is a diagnostic) |

### 5.2 Diagnostics

A missing or empty label on a *semantic* node is a diagnostic, not silence
(`PREVIEW_ARCHITECTURE.md` §3 already lints "missing `a11y` labels on interactive
controls"). **No code is allocated here** — the preview lint series is `P####` and UI
warnings use `W1xxx` (OQ-LAY-12 precedent).

### 5.3 Cautions

- A label equal to the role name ("button", "image") is a SHOULD-level lint: it is
  technically a label and practically useless.
- Labels are user-visible text and MUST NOT be machine-translated, concatenated, or
  truncated by the engine (NFR-I18N-03 keeps strings externalised, and no localisation
  layer exists).
- Label text is not shaped by the engine for accessibility purposes; the platform speaks it.
  Whether a platform announces the label as written is 9G's contract and is unverified.

---

## 6. Focus and keyboard navigation

### 6.1 Focusable set *[Proposed]*

`Button` when enabled, and `TextField`. These are the only interactive primitives in
`UI_LANGUAGE.md` §4.7.

### 6.2 Order *[Proposed — resolves OQ-RND-03]*

- Traversal order is the **preorder of focusable nodes** in the scene, i.e. the same order as
  paint and semantics (§3.4). `focus_order` is that index.
- **Derived, not declared**: no focus-order property exists in §4.7, and adding one is a
  §4.7 + sema change (OQ-A11Y-01).
- Traversal wraps at the ends (Tab from the last focusable node goes to the first).
- Behaviour with nested scroll regions and lists is undefined in v1: no scroll event or list
  semantics exist (OQ-RND-07).

### 6.3 Initial focus, loss, and restoration

- Initial focus: **none** (§6.5).
- Focus is presentation state owned by the renderer/host, passed into the display list and
  the Semantics IR; it never changes geometry (A11Y-R-04).
- If the focused node unmounts, focus is cleared to none for that frame. Restoration to a
  nearest previously focused ancestor is **not** specified (OQ-A11Y-03).
- Focus and identity: because focus is keyed by `NodeId`, a keyed list reorder keeps focus on
  the same item; an identity change loses it (deterministic, matches §4.6 of
  `UI_LANGUAGE.md`).

### 6.4 Visible focus

- The focused node MUST be visibly indicated (`A11Y-R-06`): a `FocusIndicator` display-list
  command (`RENDERING_ARCHITECTURE.md` §6.2) drawn with the theme's `focus_ring` token, inset
  within the frame.
- A focus ring MUST NOT be the only cue that an element is interactive; that is design
  guidance, checked by review, not by the engine.
- High-contrast themes use a `focus_ring` value that meets §8.

### 6.5 Keyboard mapping *[Proposed]*

| Key | Effect |
|---|---|
| `Tab` / `Shift+Tab` | Move focus to next/previous focusable node |
| `Enter` / `Space` | Activate the focused node (collapse to `ClickEvent`, `UI_LANGUAGE.md` §7.2) |
| `Escape`, arrows, accelerators, shortcuts | **Undefined in UI-2027** — no vocabulary, no event types; 9F/9G territory |

Keyboard input is a 9G source; 9D normalises it to `Click`/`Focus` inputs and this document
defines what "focused" means. **A11y activation and pointer activation of a focused element
are the same event** (`UI_LANGUAGE.md` §7.2).

---

## 7. Scalable text (resolves OQ-RND-09)

### 7.1 Decision

**A font-scale change selects a different metrics table and therefore relays out.** It is
not a paint-time scale. *[Proposed; ADR-0025 decision 4 / this document.]*

Why: paint-time scaling would let glyphs grow outside the frames that layout computed, which
breaks the frame-agreement invariant (`RND-INV-3`) and makes every text frame wrong at scale
— exactly the failure NFR-LAY-01 exists to prevent. Because the source has no fixed heights
(`UI_LANGUAGE.md` §4.7 has no `height`), scaled text simply makes containers taller; overflow
of a *bounded* parent is reported through the existing `overflow` flag
(`LAYOUT_ENGINE.md` §7.5).

### 7.2 Ladder *[Proposed]*

| Step | Multiplier |
|---|---|
| default | 1.0× |
| large | 1.5× |
| extra-large | 2.0× |

The three steps match the preview's font-scale presets (`PREVIEW_ARCHITECTURE.md` §5), so a
preview can exercise exactly the states a device can. Arbitrary continuous scaling is
allowed only if it produces a distinct `metrics_id`; the engine does not interpolate.

### 7.3 Identity and parity

- Scaling changes the typography table (role sizes) and so changes `metrics_id`
  (`GRAPHICS_TYPOGRAPHY.md` §10). Metrics, shaped runs, and layout are all recomputed.
- A parity claim MUST name the metrics identity; two hosts at the same scale are comparable,
  two hosts at different scales are not. This keeps NFR-LAY-01 meaningful rather than
  weakened (the note in `NON_FUNCTIONAL_REQUIREMENTS.md` §5 says the same).
- Line height scales with size through the same rational factor, so the
  `line_height ≥ ascent + descent` invariant (`GRAPHICS_TYPOGRAPHY.md` §8.2) holds at every
  step.

### 7.4 Clipping at scale

The engine does not clip text to a smaller box "to fit" — that would hide content from users
who need the larger scale, and would be an accessibility regression. If a bounded parent
overflows, `overflow = true` reports it and the overflow lint applies (OQ-LAY-12 allocation).

---

## 8. High contrast and colour

### 8.1 Targets *[Proposed]*

| Pair | Default (light/dark) | High contrast |
|---|---|---|
| Body/heading text on its surface | ≥ 4.5:1 (WCAG AA) | ≥ 7:1 (WCAG AAA) |
| Button label on button fill | ≥ 4.5:1 | ≥ 7:1 |
| Focus ring against adjacent surface | ≥ 3:1 | ≥ 4.5:1 |
| Border/outline against surface | ≥ 3:1 | ≥ 4.5:1 |
| Disabled text on disabled surface | Exempt from AA (standard practice), still ≥ 3:1 | ≥ 4.5:1 |

The AA figure matches the contrast lint already planned in `PREVIEW_ARCHITECTURE.md` §3. The
check is performed on **token values** (`GRAPHICS_TYPOGRAPHY.md` §13.3), so it can run in CI
without rendering and without a device (T-GFX-CONTRAST there).

### 8.2 High-contrast themes

- `nexa-high-contrast-light` and `nexa-high-contrast-dark` are built-in themes with the same
  token names and stricter values. They change paint only — no geometry, no relayout, no
  metrics change (`GRAPHICS_TYPOGRAPHY.md` §13.4).
- The host signals the high-contrast preference (9G); the engine never reads OS settings
  (NFR-LAY-02's purity rule applied to configuration).

### 8.3 Colour is never the only signal

- Errors, disabled states, and focus MUST pair colour with a non-colour cue (text, glyph,
  shape, or the focus ring's geometry) — NFR-A11Y-02 for diagnostics, `GFX-R-06` for UI.
- With no source style vocabulary (ADR-0026), an author cannot currently use colour to carry
  meaning anyway; the rule binds the *theme* and future style increments.

---

## 9. Touch targets and hit areas

- The 48×48 dp minimum remains a **lint**, not a layout rule (`LAYOUT_ENGINE.md` §7.9,
  `PREVIEW_ARCHITECTURE.md` §3 `P0101`). Enforcement in layout is OQ-LAY-08, owned by 9C.
- Hit testing uses the painted area and the node frame
  (`RENDERING_ARCHITECTURE.md` §8.2); the engine does not silently expand a hit area beyond
  the frame, because that would be geometry the layout did not compute (GFX-R-01).
- A future "expand the touch target, not the visual" rule is a layout property and therefore
  OQ-LAY-04/OQ-LAY-08 territory, not an a11y-model decision.

---

## 10. Platform mapping (intent only — 9G implements)

| Semantics IR | Android (intent) | iOS (intent) | Web (intent) |
|---|---|---|---|
| `button` | clickable button node | button trait | `role="button"` |
| `text_input` | editable text node | text-field trait | `role="textbox"` |
| `text` / `heading` | static text / heading | static-text / header trait | `role="text"`/`<h1>`-style |
| `image` | image + content description | image trait + label | `role="img"` + `alt` |
| `scroll_view` | scrollable container | scroll view | `role="region"` labelled scroll |
| `disabled`, `focused`, `value` | node state / description | trait state | `aria-disabled`, `aria-invalid`, `value` |
| `focus_order` | traversal order hint | same | DOM order |

This table is **intent**, not a contract: no mapping has been implemented or verified, no
platform behaviour is claimed, and Android verification requires a device or emulator
(Tier 2) while iOS requires a runner that does not exist (Tier 3). NFR-COR-05 applies: none
of these is "supported" until a test exists.

---

## 11. Determinism and verification obligations

### 11.1 Invariants

| ID | Invariant |
|---|---|
| A11Y-INV-1 | **Determinism.** `build_semantics` output is byte-identical for identical inputs. |
| A11Y-INV-2 | **Identity.** Every semantic node's `id` exists in the scene and the Layout IR; no synthetic ids (§3.1, A11Y-R-02). |
| A11Y-INV-3 | **Completeness.** Every interactive node has a semantic node with a role and a non-empty label, or a diagnostic (A11Y-R-01/R-10). |
| A11Y-INV-4 | **Order.** Semantic preorder equals paint order; `focus_order` is a strictly increasing subsequence over focusable nodes. |
| A11Y-INV-5 | **No geometry.** Focus or semantic changes alter no frame, LU value, or scene geometry (A11Y-R-04). |
| A11Y-INV-6 | **Scale identity.** A font-scale change alters `metrics_id` and re-runs layout; a theme/contrast change alters neither (§7.3, §8.2). |

### 11.2 Required tests for 9E-impl

| ID | Test | Proves |
|---|---|---|
| T-A11Y-DUMP | Golden Semantics IR dumps for a fixture tree (button, text field, text, image, scroll, pruned containers) | A11Y-INV-1/2/3 |
| T-A11Y-ORDER | Preorder and `focus_order` across nested containers and keyed lists | A11Y-INV-4 |
| T-A11Y-LABEL | Label resolution order and diagnostics for each missing/empty case | §5 |
| T-A11Y-FOCUS | Tab/Shift+Tab traversal, wrap, focus loss on unmount, focus retained across keyed reorder | §6 |
| T-A11Y-NOGEO | Focus and theme changes leave scene/display-list geometry byte-identical | A11Y-INV-5 |
| T-A11Y-SCALE | 1.0×/1.5×/2.0×: distinct `metrics_id`, relayout, no clipping below the frame, line-height invariant holds | §7 |
| T-A11Y-CONTRAST | Token pairs meet §8.1 targets in all four built-in themes | §8 |
| T-A11Y-PURITY | Review gate: `build_semantics` reads no clock, locale, platform API, or `State<T>` | A11Y-INV-1 |

Device-level screen-reader tests are **not** in this list because no device or emulator is
available; they belong to the Android verification work and would be labelled Tier 2 when
they exist.

---

## 12. What is not claimed

- No screen-reader behaviour, announcement quality, or platform-conformance claim.
- No accessibility certification (WCAG conformance statement, VPAT, or equivalent).
- No claim that the *source language* can express a custom role, level, focus order, hint,
  or live region — it cannot, and this document does not add any (§13).
- No claim that high contrast or scalable text has been seen on a device.
- No performance claim (a11y tree construction cost is unmeasured).

---

## 13. Open questions

| ID | Exact question | Why it is open (evidence) | Blocks | Recommendation (not a decision) | Owner |
|---|---|---|---|---|---|
| **OQ-A11Y-01** | Does the source language gain a11y properties — role override, heading level, focus order, hint, live region, checked/expanded — and in which increment? | `UI_LANGUAGE.md` §4.7 provides only `a11y_label` (Button, Image); every other field would be an additive §4.7 property validated in sema (frozen), with Compact/Pro equivalence pairs (`STATE_MODEL.md` §17). | Author-declared semantics beyond labels; headings above level 1; custom grouping. | **DECIDED 2026-12-19 (9E-followup): option (b) — not MVP 4.** Every field without a source trigger is declared out of MVP 4 scope in §3.5 with per-field revisit criteria, and the deferred language increment (§3.5 "The deferred increment") is recorded but **not adopted**: no parser, sema, or HIR change, no invented semantics. Option (a) (an additive `UI_LANGUAGE` property set) becomes the increment of record only when a revisit trigger fires, and it needs explicit approval because those stages are frozen. | UI language owner |
| **OQ-A11Y-02** | Can a `TextField` be disabled, and what is its value at semantics-build time? | `UI_LANGUAGE.md` §4.7 gives `TextField` no `enabled` property, and its `value` is a `State<String>` handle that the render/commit path must resolve (OQ-RND-05, 9B/9G). | Disabled-input semantics; the `value` field. | **DECIDED 2026-12-19 (9E-followup): not MVP 4** — `disabled` stays `false` and `value` stays `None` (§3.5); revisit when forms must disable input during validation, or when the host resolves the `value` handle (resolved 2026-12-26 by ADR-0051: with-values builders; default stays `None`). No property is invented. | 9B + 9G + language owner |
| **OQ-A11Y-03** | On unmount of the focused node, is focus cleared or restored to a nearest surviving focusable node? | No document defines focus lifetime; the scene model (9D §6.1) makes focus a paint input with no history. | Predictable keyboard navigation across conditional branches and list reorders. | Clear to none (simple, deterministic) in MVP 4; revisit with 9F navigation, which will need restoration anyway. | 9F + 9G |
| **OQ-A11Y-04** | Do announcements, numbers, and dates need locale formatting, and where does the locale come from given that layout may not read locale? | NFR-I18N-03 keeps strings externalised with ICU-style hooks but no implementation exists; NFR-LAY-02 forbids reading locale in layout; no locale input is defined for the a11y layer. | Localised announcements and formatted values. | A11y/locale formatting takes an explicit locale input at the platform boundary (9G), never in layout; defer until a localisation increment exists. | 9G + i18n |
| **OQ-A11Y-05** | Which accessibility behaviours are verified, on which device/API level, and with what evidence label? | A CI emulator and a physical device now exist (OQ-3 resolved 2026-12-19; API 35 x86_64 emulator run + owner-reported manual device install) but **no TalkBack session has ever been run**; NFR-COR-05 forbids unbacked support claims. | Any "supported" a11y statement. | Tier 2 verification with a recorded device/API level and a TalkBack scenario list; keep the honest "unverified" label until then. | QA + 9G |

Unchanged and untouched here: OQ-RND-04 (native leaf set), OQ-RND-07 (scroll
offset/events), OQ-RND-10 (image assets), OQ-LAY-08 (intrinsic sizes and
48 dp enforcement), OQ-LAY-06/10–14, OQ-UI-20/21, 9B.1g, and the Core debts.
`OQ-RND-05` was resolved 2026-12-26 by ADR-0051: hosts that resolve bound
`TextField` slots (`UiRuntime::resolved_text_values`) and call
`build_semantics_with_values` get `value: Some(s)`; the default builder is
unchanged (`value: None`). OQ-A11Y-02 (`disabled` / `enabled`) stays
DECIDED not-MVP-4 — resolving OQ-RND-05 does not reopen it.

---

## 14. Relation to other documents and handoff

- `NON_FUNCTIONAL_REQUIREMENTS.md` — NFR-A11Y-01 reworded per §4.3 (substance unchanged,
  location explicit); NFR-A11Y-02 unchanged; NFR-LAY-01/02 unchanged (no layout input).
- `RENDERING_ARCHITECTURE.md` §5.2, §8, §9 — the 9D scene already carries `Semantics` and a
  `SemanticsTree`; this document is the canonical model behind it. Focus remains a paint
  input (9D §6.1), which is what makes A11Y-INV-5 hold.
- `ADR-0024` — unchanged. `ADR-0025` supplies the font-scale/metrics-identity half of §7.
  `ADR-0026` supplies the theme tokens and contrast values of §8. `ADR-0027` records the
  placement decision of §4.
- `UI_LANGUAGE.md` §4.7 — **untouched**: no a11y property is added. OQ-A11Y-01 is decided as
  "not MVP 4" (§3.5); the additive property set is recorded there as the deferred increment and
  is not adopted. No parser, sema, or HIR change.
- `PREVIEW_ARCHITECTURE.md` §§3, 5 — contrast lint, focus indicator, font-scale presets, and
  the SIMULATED label policy are reused rather than redefined.

| Handoff item | Status | Gated on |
|---|---|---|
| Semantics IR v1 model, roles, derivation, ordering | **Complete** | — |
| OQ-RND-02 / OQ-RND-03 / OQ-RND-08 / OQ-RND-09 | **Resolved** | Acceptance of ADR-0025/0027 |
| Focus and keyboard model | **Complete** for MVP 4 | OQ-A11Y-03 (restoration) |
| High contrast and scalable text design | **Complete** | 9E-impl theme tables and font scale |
| 9E-impl a11y work | **Unblocked** (model is decidable; OQ-A11Y-01/02 decided as not MVP 4 per §3.5) | OQ-RND-05 resolved 2026-12-26 by ADR-0051 (`build_semantics_with_values`; default builds unchanged) |
| Platform a11y mapping and device verification | **Not started** | 9G, and a Tier 2 runner |

No implementation is part of this design. See `reports/PHASE_09_9E_DESIGN_REPORT.md`.
