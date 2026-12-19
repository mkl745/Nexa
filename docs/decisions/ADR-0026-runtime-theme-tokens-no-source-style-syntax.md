# ADR-0026: Runtime Theme Tokens and No Source-Level Style Syntax (MVP 4)

- **Status:** **Proposed** — design recorded 2026-12-19 (Phase 09 9E); acceptance pending a
  user decision. No language, parser, sema, or HIR change is proposed for implementation.
- **Date:** 2026-12-19
- **Resolves:** **OQ-RND-01** (where paint/style attributes come from).
- **Related:** ADR-0024 (scene carries opaque paint tokens; unchanged), ADR-0008 decision 3
  (no pixel parity; theme tokens promised, styling syntax not), ADR-0027 (semantics; same
  "data beside the language" philosophy), `UI_LANGUAGE.md` §1.3 (styling is a non-goal) and
  §4.7 (no style property), `STATE_MODEL.md` §17 (Compact/Pro equivalence).
- **Design document:** `docs/ui/GRAPHICS_TYPOGRAPHY.md` §12–§13.
- **Report:** `reports/PHASE_09_9E_DESIGN_REPORT.md`.

## Context

9D's scene carries `PaintRef` token identities and no values, because nothing in the existing
documents says where a colour comes from (`RENDERING_ARCHITECTURE.md` OQ-RND-01). The evidence
is unusually one-sided:

- `UI_LANGUAGE.md` §1.3 lists "No styling language, selector system, theme DSL" among the
  language's explicit non-goals; §4.7's primitive table has no colour, font, weight, radius, or
  background property, and treating `colour:` as a property is already a diagnostic (E1011).
- The parser, sema, and HIR lowering are **frozen**. Any style property is a §4.7 signature
  change validated in `compiler/nexa-sema`, i.e. a frozen-stage change requiring separate
  approval, plus Compact/Pro equivalence pairs (`STATE_MODEL.md` §17).
- `UI_ARCHITECTURE.md` §1 promises "theme tokens" as an outcome but never promises
  source-level styling syntax.
- Meanwhile something must be drawn: 9D's display list needs a colour for every fill, glyph,
  border, and focus ring.

The decision is therefore not "should apps be able to brand themselves" but "what resolves
paint values now, without a frozen-stage change and without inventing a syntax the language
has explicitly excluded".

## Decision

1. **Paint values come from a runtime theme table; the UI source language gains no style
   syntax in MVP 4.** The scene and display list keep carrying token identities (ADR-0024),
   one table resolves them, and the theme is selected by the host.
2. **Token indirection is mandatory.** No colour literal appears in the scene, the display
   list, or a component. Tokens are semantic (`surface`, `on_surface`, `primary`,
   `on_primary`, `outline`, `focus_ring`, `disabled_*`, `error`), never raw palette slots.
3. **Built-in themes only:** `nexa-light`, `nexa-dark`, `nexa-high-contrast-light`,
   `nexa-high-contrast-dark`. Theme and mode are host inputs (platform dark mode, high-contrast
   preference), never program decisions and never read inside layout or shaping.
4. **Theme changes are paint-only.** A theme or contrast change alters paint values and no
   geometry; a font-scale change alters the typography table and `metrics_id`, and therefore
   *does* relayout (ADR-0025 decision 5). The two are deliberately distinct so an
   accessibility setting can never silently move boxes.
5. **Decoration is inset.** Fills, corner radii, borders, and focus rings are drawn inside the
   node's Layout IR frame; nothing draws outside it, because outside-frame decoration would be
   geometry layout did not compute (NFR-LAY-02).
6. **The default palette is a placeholder, not a design deliverable.** Values exist so
   something can be drawn and contrast-checked; they carry no brand claim, and replacing them
   changes only the theme identity.
7. **A source-level style vocabulary is a later, separately approved increment.** If one is
   ever required, the smallest coherent shape is a single additive token-reference property on
   primitives (for example `style: Option<ui::StyleToken>`), designed as a §4.7 increment with
   Compact and Pro pairs and an explicit approval gate for the sema work. **No property is
   proposed for implementation here**; the question stays open (OQ-GFX-01).

## Alternatives considered

| Alternative | Verdict | Reason |
|---|---|---|
| **Language-level style properties now** (colour/font/radius props on primitives) | Rejected for MVP 4 | Requires §4.7 signature changes, sema validation in a frozen stage, HIR property lowering review, and Compact/Pro equivalence pairs — for a Phase 9 whose acceptance criteria do not mention styling. Revisitable as an additive increment (decision 7). |
| **A theme DSL or selector system** (CSS-like cascade) | Rejected | Explicit non-goal in `UI_LANGUAGE.md` §1.3, and a cascade would make "what colour is this node" a search problem rather than a lookup, undermining deterministic scene output. |
| **Hard-coded palette in the renderer** | Rejected | No theme, no dark mode, no high contrast, and paint values would leak into 9D/9E code where they cannot be contrast-checked in one place. |
| **Theme as a program value** (a library `Theme` object or `ui::theme(..)` builtin) | Rejected for MVP 4 | A builtin is a sema change; a library type would need a way to pass it to primitives, i.e. a property — the same language change by another name. |
| **Runtime theme table with token indirection (chosen)** | **Selected** | Needs no syntax, no frozen-stage change, preserves Compact/Pro equivalence trivially, makes contrast checkable on one table, and keeps every paint claim scoped to a theme identity. |
| **Built-in themes only, with no extension point ever** | Rejected | Custom brand themes are a foreseeable product need; the table is already data, so a loading surface can be added without a model change (format stays open: OQ-GFX-02). |

## Consequences

- **Positive.** Zero language churn, zero sema risk, and a single place where colours,
  contrast, and dark/high-contrast variants are defined and testable in CI without a device.
  Theme identity gives every paint claim a name, and the scene/display-list model does not
  change at all.
- **Negative.** **An app cannot brand itself in MVP 4.** Every button looks the same within a
  theme; emphasis has to come from structure, text content, and the three text roles. This is
  a real product limitation and must be stated in any demo, rather than implied away. Custom
  theme loading has no format yet, and adding source styling later will require the frozen-stage
  approval this ADR deliberately avoided.
- **Risks.** (a) A product need for brand colour could arrive before the language increment, in
  which case the host theme table (OQ-GFX-02) is the only route and it needs a format. (b)
  Placeholder palette values could be mistaken for a design decision; the document labels them
  as placeholders and the theme identity names them.
- **Frozen stages.** No parser, sema, or HIR change; no new property; no new builtin; no
  Layout IR or display-list change.

## Verification obligations

- Every token used by the scene/display list resolves in every built-in theme; an unresolved
  token is a diagnostic, not a default.
- Contrast targets met on token pairs for all four built-in themes (checked on values, in CI,
  without rendering).
- A theme or contrast switch leaves scene and display-list geometry byte-identical.
- No draw command extends outside its node's frame (inset rule).
- No source-level style property exists: `colour:`, `style:`, `background:` and similar remain
  E1011 at every primitive (regression test against accidental property creep).
