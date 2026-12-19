# Phase 09 9D-design — Rendering Architecture Design Report

- **Date:** 2026-12-19
- **Branch:** `arena/86268be1-nexa`
- **Base:** `3f63bd57e7426ab161e89f4aae0376b4fc88868d` (merge of PR #41; 9C-impl included)
- **Type:** Design only. No code, no runtime, no test, no compiler change.
- **Status:** **DESIGN COMPLETE — PROPOSED.** The architecture is written in
  `docs/ui/RENDERING_ARCHITECTURE.md`; the model decision is `ADR-0024` (Proposed,
  acceptance pending a user decision). Nothing is implemented.
- **Scope:** 9D only. No 9E, 9F, 9G, 9H, 9B.1g, or Core-debt work was started, and no
  parser, sema, or HIR change was made.

## 1. Summary

The design defines seven separated stages over the 9C Layout IR: UI description
(committed tree) → layout (9C, unchanged) → **render tree / Scene** → **display list** →
platform renderer → event/input handling → accessibility semantics. The two new stages are
pure functions; the Scene is an immutable value per commit, not a mutable retained tree;
the display list is platform-agnostic and is what Android, TUI, SVG, and the Web viewer
consume. Rendering stays **hybrid** as ADR-0008 decided, with one new hard rule: a native
platform view may be *presented* inside an engine-computed frame but may never determine
geometry (NFR-LAY-02).

Three findings shaped the design, and all three are recorded rather than papered over:

1. **The Layout IR carries geometry only.** It has no text content, no a11y fields, no
   paint. The scene therefore joins the committed tree and the Layout IR on `NodeId`, and
   the design adds a staleness check because `LayoutIr` has no commit epoch.
2. **The source language has no style vocabulary** (`UI_LANGUAGE.md` §1.3: "no styling
   language, selector system, theme DSL"). Paint values have no defined source, so the
   design carries opaque token references and records the question as `OQ-RND-01`.
3. **NFR-A11Y-01 says a11y data is "in Layout IR", but the 9C v1 schema has none**, and
   9D may not extend it (OQ-LAY-15). The design puts semantics beside the IR keyed by
   `NodeId` and records the location question as `OQ-RND-02` instead of editing either
   document.

OQ-LAY-02 remains **OPEN**. The design does not resolve it; it defines what the text port
must be able to carry so that either answer can be implemented without redesign, and it
defers all text-bearing rendering to 9E.

## 2. Preconditions and baseline

### Toolchain

Rust 1.97.0 provisioned from the documented PyPI wheels
`arena-rust-toolchain[all]==1.97.0` (no rustup):

- `rustc 1.97.0 (2d8144b78 2026-07-07)`
- `cargo 1.97.0 (c980f4866 2026-06-30)`
- `rustfmt 1.9.0-stable (2d8144b788 2026-07-07)`

Provisioning note for the next session: the published `arena-rust-toolchain` 1.97.0 wheel
declares extras `data1`–`data3`, but its `_install.install()` helper also requires a
`arena_rust_toolchain_data4` package that does not exist for this version, and the sandbox
has no `zstd` binary. The three published parts were concatenated and stream-decompressed
with the `zstandard` Python package instead; the result is the same toolchain the 9C
report recorded. No sandbox limitation affected the outcome.

### Untouched-tree baseline

Command: `cargo test --workspace --offline --no-fail-fast` (log
`/tmp/s_9d_baseline.log`).

| Non-doc aggregate | Result |
|---|---:|
| Test binaries | **73** |
| Passed | **840** |
| Failed | **0** |
| Ignored | **0** |

This matches `reports/PHASE_09_9C_IMPL_REPORT.md` §5 final count exactly, so the
pre-condition gate passed and no STOP was required. The overall command still exits 101
only because this toolchain has no `rustdoc`: the same 28 doctest targets cannot launch,
as the 9C report already accepted. No doctest success is claimed.

Only documentation changed in this session, so the code baseline is unchanged at the
design commit.

## 3. Deliverables

| File | Status | Content |
|---|---|---|
| `docs/ui/RENDERING_ARCHITECTURE.md` | **New, 878 lines** | Normative design: requirements `RND-R-01..11`, layer model and allowed edges, hybrid strategy and trade-offs, Scene data model and build rules, display list and command set, device conversion, renderer interface, text/graphics port requirements from 9E, event/input contract, a11y foundation, text deferral, parity scoping, invariants `RND-INV-1..11`, test obligations, failure policy, `OQ-RND-01..10`. |
| `docs/decisions/ADR-0024-render-tree-and-hybrid-presentation.md` | **New, 136 lines** | Proposed decision: value-based Scene + display list, hybrid presentation with native leaf slots, text deferred to 9E, paint as opaque tokens, semantics attached to the scene, scoped parity. Alternatives, consequences, verification obligations. |
| `docs/specification/NON_FUNCTIONAL_REQUIREMENTS.md` | **Additive note** (+2 lines) | 9D rendering parity scope note under §5: geometry parity unchanged; NFR-LAY-02 applies to every rendering stage; visual/pixel parity not claimed; native leaves excluded; text deferred to 9E; density/font-scale must not change geometry. |
| `docs/specification/ROADMAP.md` | **Additive note** (+2 lines) | 9D design status next to gate 4: architecture recorded, no Layout IR schema change, structural 9D-impl unblocked, text/visual gated on 9E, `OQ-RND-01..10` recorded. |
| `docs/decisions/README.md` | **Index row** (+1 line) | ADR-0024 listed as Proposed. |
| `reports/PHASE_09_9D_DESIGN_REPORT.md` | **New** | This report. |

No existing normative decision was rewritten: ADR-0008 and ADR-0023 are unchanged, and
`LAYOUT_ENGINE.md`, `UI_LANGUAGE.md`, `STATE_MODEL.md`, and `UI_ARCHITECTURE.md` were not
edited.

## 4. Decisions made in this design

"Decided" means the choice rests on an existing normative document; "Proposed" means this
design chose it and it needs acceptance.

| # | Decision | Label | Where |
|---|---|---|---|
| D1 | Seven stages with one-way data flow; layout ends geometry, structure ends at the Scene, commands end at the display list, dispatch ends at the runtime call. | Decided (Workstream 4 separation; NFR-LAY-01/02); Proposed (wording) | RA §3 |
| D2 | Render tree is a **pure value per commit** (`build_scene`), not a mutable retained tree; platform handles stay in the host keyed by `NodeId`. | **Proposed** (ADR-0024 dec. 1) | RA §5; ADR-0024 |
| D3 | Display list is a pure function of the Scene plus the focused identity; focus is a paint input and never geometry. | **Proposed** (ADR-0024 dec. 1) | RA §6 |
| D4 | Hybrid presentation with `PresentNativeLeaf`; a native leaf never determines geometry and may not be resized by the platform. | Decided (ADR-0008 dec. 2; NFR-LAY-02); **Proposed** (the "presentation-only leaf" narrowing, ADR-0024 dec. 3) | RA §4, §7.1; ADR-0024 |
| D5 | Visual and pixel parity are not claimed; native leaves are excluded from visual parity; text is outside parity until 9E. | Decided (ADR-0008 dec. 3) | RA §4.4, §11.1 |
| D6 | Scene joins committed tree and Layout IR on `NodeId` (which is derived from `Context`, the runtime's dispatch identity), and refuses a mismatched pair. | **Proposed** (ADR-0024 dec. 2) | RA §5.2, §5.4 |
| D7 | One scene node per Layout IR box; paint order is committed preorder; clip is the exact integer intersection of ancestor clips; empty clip culls the subtree; `overflow` is never turned into a clip. | **Proposed** | RA §5.3, §6.3 |
| D8 | Hit testing follows the **painted** area in reverse paint order, innermost interactive node; disabled targets are dropped before dispatch; no bubbling. | **Proposed** (dispatch rules themselves Decided: `UI_LANGUAGE.md` §7.5, `STATE_MODEL.md` §7.1) | RA §8.2 |
| D9 | Device conversion is integer-only: per-edge `floor(lu * density_num / (64 * density_den))`, size = edge difference clamped at 0; density is a renderer input, never a scene input. | **Proposed** | RA §6.4 |
| D10 | Accessibility semantics are attached to the Scene, projected to a `SemanticsTree` keyed by `NodeId`, derived from element kind and existing props, with a diagnostic for an unlabelled interactive node. | **Proposed** (foundation only; model and mapping are 9E's) | RA §9 |
| D11 | Text drawing is delegated to a 9E text port that receives the layout-measured result; text-bearing rendering is **deferred to 9E**, with a labelled structural mode meantime. | **Proposed** (ADR-0024 dec. 4); OQ-LAY-02 stays Decided-OPEN | RA §10 |
| D12 | Paint is an opaque token reference; no colour/radius values, and no source-level style vocabulary, are introduced. | **Proposed** (ADR-0024 dec. 5) | RA §5.2, §7.3 |
| D13 | Scene and display list carry their own `scene_version`/`list_version` (1) and copy the Layout IR `model_version` as provenance; the Layout IR schema is untouched. | **Proposed** (ADR-0024 dec. 1) | RA §5.2, §6.1 |
| D14 | Failure is explicit: input mismatch, unknown kind, absent paint, unsupported script, missing capability, and un-honourable native frame each produce a typed error or a labelled placeholder; no silent frames. | **Proposed** (NFR-COR-05; `PREVIEW_ARCHITECTURE.md` §4 placeholder policy) | RA §12 |
| D15 | RTL: geometry mirrors only through the Layout IR; rendering layers must not re-mirror. | Decided (`LAYOUT_ENGINE.md` §6, INV-7); Proposed (rendering wording) | RA §11.3 |

**What the design deliberately did not do:** it did not choose a paint palette, a font, a
role enum, a focus-order syntax, a native-control set, or a text-drawing obligation. Each
is either another phase's ownership or a question the evidence cannot answer.

## 5. Open questions

Full text, evidence, blockers, and recommendations are in
`RENDERING_ARCHITECTURE.md` §13. All are `OPEN`; none was resolved or assumed.

| ID | Question (short form) | Blocks | Owner |
|---|---|---|---|
| OQ-RND-01 | Where do paint/style attributes come from, given the source language has no styling vocabulary? | All visual output; the value of `PaintRef` | 9E |
| OQ-RND-02 | Do a11y semantics live in the Layout IR (v2, by 9C) or beside it keyed by `NodeId`? NFR-A11Y-01 says "in Layout IR"; 9C v1 has no such fields. | Where a11y is produced and versioned | 9C + NFR owner |
| OQ-RND-03 | Is focus order derived (preorder) or declared in source? No focus-order property exists. | Assistive traversal fidelity | 9E |
| OQ-RND-04 | Which primitives are native leaf slots on Android MVP 4 versus custom-painted? | Visual-parity scope; IME plumbing | 9D-impl + 9G |
| OQ-RND-05 | How does rendering obtain a `TextField`'s current text without reading `State<String>`, and who writes the bound state before `on_input`? | `TextField` content, a11y value, input ordering | 9B + 9G |
| OQ-RND-06 | Must `DrawText` carry engine-measured line structure, or may the port shape freely? (renderer-side form of OQ-LAY-02) | All text-bearing rendering | 9E + 9C owner |
| OQ-RND-07 | How does a scroll offset reach layout with no scroll event type, and who owns it? (OQ-LAY-06) | Content that actually scrolls | 9C + 9E |
| OQ-RND-08 | What is the semantic role vocabulary and who owns its platform mapping? | Normative a11y dumps | 9E |
| OQ-RND-09 | Does font scaling / high contrast change the metrics table (relayout) or paint-scale (breaking frames)? | Accessible text scaling; parity scope | 9E |
| OQ-RND-10 | How are image assets resolved, decoded, and cached; what does the MVP 4 placeholder show? | `Image` beyond an empty placeholder | 9E + 9G |

Unchanged and still open: **OQ-LAY-02** (text drawing obligation — the explicit blocker
carried from 9C), OQ-LAY-03/04/06/07/08/10–14, OQ-UI-20/21, 9B limitations, 9B.1g, and the
Core debts. OQ-LAY-01/05/09/15 keep their 9C resolutions.

## 6. Parity scoping (NFR-LAY-01/02)

Layout parity and visual parity are kept strictly distinct, as the brief required:

| Claim | Status |
|---|---|
| Layout geometry bit-identical across hosts (NFR-LAY-01) | Required, unchanged from 9C. Verified on this host only; iOS is Tier 3 and unverified. |
| No platform layout/text-metric API anywhere in the pipeline (NFR-LAY-02) | Required, extended to every 9D stage; enforceable by review + capability design (no API exposes a measurement). |
| Same scene structure, identity, order, semantics for identical inputs | Required by this design (RND-INV-1/2/3); to be proven by 9D-impl golden tests. |
| Same colours, radii, glyph pixels, native-control chrome | **Not claimed.** Native leaves are explicitly outside visual parity. |
| Text line-break agreement between measurement and drawing | **Not claimed** — OQ-LAY-02 is OPEN; a text-faithful renderer cannot be specified before it is answered. |
| Device density independence of geometry | Required; density is a renderer input only (RND-INV-10). |
| Font scale / high contrast | Policy OPEN (OQ-RND-09); the design requires that geometry never changes silently and that any claim names its metrics identity. |

The additive NFR note records exactly this scoping and does not alter either requirement.

## 7. Verification of this session

| Check | Result |
|---|---|
| Baseline non-doc aggregate | **840 passed / 0 failed / 0 ignored across 73 harnesses** — matches the 9C-impl final count. |
| Code changes | **None.** `git diff --stat` at the design commit lists documentation only. |
| `git diff --check` | Passed (no whitespace errors). |
| Targeted test re-run after the edits | Not run: documentation only, and no build input changed. The 840/0/0 baseline therefore still applies. |
| Full workspace doctests | Not run; the 28 `rustdoc`-less targets remain the accepted environment limitation. |
| Android/iOS runs, benchmarks, rendering | Not run. No parity, pixel, or performance claim is made anywhere in the design. |

## 8. Handoff

### Is 9D-impl unblocked?

**Partially, and in a well-defined way.**

| 9D-impl slice | Unblocked now? | Gate |
|---|---|---|
| Scene construction (all kinds, structure only), staleness check, canonical serialization | **Yes** | — |
| Display list with rects, clips, text placeholders, image placeholder, native slots | **Yes** | OQ-RND-04 affects which leaves are native, not whether the model works |
| Hit testing + dispatch through `UiRuntime::event_dispatch`; disabled handling; focus identity | **Yes** | OQ-RND-05 for `TextField` value ordering only |
| `SemanticsTree`, labels, roles, state, focus order | **Yes** (provisional vocabulary) | OQ-RND-08/OQ-RND-03 to make it normative |
| `DrawText`, real glyphs, real paint values, focus-ring visuals | **No — deferred to 9E** | OQ-LAY-02/OQ-RND-06, OQ-RND-01 |
| Scroll interaction | **No — deferred** | OQ-LAY-06/OQ-RND-07 |
| Android host presentation | **No — deferred** | 9G, and Exp 9A (ADR-0014, OQ-3) |

### Recommended next session: **9E-design**, with 9D-impl (structural slice) schedulable in parallel

Reasoning, in order of weight:

1. **Every real screen is text-bearing.** `Text`, `Button.label`, and `TextField` all need
   the text port. A structural-only renderer can be proven correct (goldens, hit tests,
   a11y dumps) but cannot show a screen, so it cannot close the Phase 09 UI acceptance
   criterion by itself.
2. **Three of the interfaces 9D-impl would otherwise stub are 9E-owned**: the text port
   (with OQ-LAY-02's answer), the paint/token table (OQ-RND-01), and the semantic role and
   focus vocabulary (OQ-RND-03/08). Building against stubs would mean rebuilding them.
3. **OQ-LAY-02 is a design question, not an implementation question.** Only 9E-design can
   settle the drawing obligation together with the shaper that makes it feasible, and
   until then the 9D text interface has two possible shapes (RA §10.2).
4. **The structural slice is genuinely low-risk and de-risks 9E.** It forces the 9E
   interface to become concrete (what a text item must carry, what a token must resolve
   to) and produces the golden-test harness Phase 10 needs. If scheduling prefers parallel
   work, start it — but do not treat it as "9D done".

If instead the priority is a visible end-to-end demo, the cheapest honest path is
**9E-design → 9E text/paint core → 9D-impl text-bearing slice**, with 9D-impl structural
work interleaved. Both paths keep the same interfaces; neither requires a Layout IR change.

### Explicit non-handoff

This session did not start 9E-design or 9D-impl, did not allocate diagnostic codes, did
not add source properties or builtins, did not touch the parser, sema, or HIR lowering, and
did not resolve any open question in any series.
