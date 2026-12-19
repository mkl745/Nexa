# Phase 09 9E-design — Graphics, Typography, and Accessibility Design Report

- **Date:** 2026-12-19
- **Branch:** `arena/86268be1-nexa`
- **Base:** `3f63bd57e7426ab161e89f4aae0376b4fc88868d` (merge of PR #41; 9C-impl included)
- **Type:** Design only. No code, no runtime, no test, no compiler change, no font or
  shaper added.
- **Status:** **DESIGN COMPLETE — PROPOSED.** The designs are written in
  `docs/ui/GRAPHICS_TYPOGRAPHY.md` and `docs/ui/ACCESSIBILITY.md`; the three model
  decisions are ADR-0025, ADR-0026, and ADR-0027 (all Proposed, acceptance pending a user
  decision). The 9D-impl blockers OQ-LAY-02, OQ-RND-01, and OQ-RND-02 are **resolved**.
- **Scope:** 9E only. No 9E-impl, no 9D-impl, no 9F/9G/9H, no 9B.1g, no Core-debt work, and
  no parser, sema, or HIR change.

## 1. Summary

9E had to unblock 9D-impl and give Phase 09 a coherent graphics, typography, and
accessibility model. Three blockers were named; all three are resolved, and each resolution
was chosen from existing evidence rather than invented:

| Blocker | Resolution | Where |
|---|---|---|
| **OQ-LAY-02** — must the host draw text with the engine's measured advances and breaks? | **Yes.** One embedded HarfBuzz pipeline measures *and* produces drawable glyph runs; the renderer draws exactly those and may not re-shape, re-wrap, or re-position. | ADR-0025; `GRAPHICS_TYPOGRAPHY.md` §§3–10 |
| **OQ-RND-01** — where do paint/style attributes come from? | **Runtime theme tokens; no source syntax in MVP 4.** The source language gains no colour/font/radius property; the scene keeps token identities and one theme table resolves them. | ADR-0026; `GRAPHICS_TYPOGRAPHY.md` §§12–13 |
| **OQ-RND-02** — Layout IR or beside it for a11y data? | **Beside it.** A versioned Semantics IR keyed by `NodeId`; the 9C schema is untouched and NFR-A11Y-01's wording is revised (substance unchanged) with a dated annotation. | ADR-0027; `ACCESSIBILITY.md` §§3–4 |

Also resolved at the model level: **OQ-RND-03** (focus order is derived preorder),
**OQ-RND-06** (the text port carries engine glyph runs), **OQ-RND-08** (closed v1 role
vocabulary), and **OQ-RND-09** (font scale selects a metrics table and relays out; theme
and contrast are paint-only).

Four findings are recorded rather than smoothed over:

1. **Measurement provenance is missing from the Layout IR.** Reproducing measured line
   breaks needs the request that produced them — in particular the `max_width`, which is not
   recoverable from the frame width. The design asks 9C for an **additive measurement-log
   output** (no schema change, no golden-byte churn); the Layout IR v2 fallback is recorded
   but not adopted (OQ-TXT-01).
2. **The shaper's delivery mechanism cannot be decided from evidence here** — no crates.io
   (ADR-0016), a path-only workspace dependency table, `unsafe_code = "forbid"`, a mobile
   `.so` budget that explicitly *excludes* HarfBuzz, and no Android NDK (OQ-3 still
   blocked). The semantic decision (one implementation everywhere) is made; the delivery and
   size decision is a bounded experiment in 9E-impl (OQ-TXT-02).
3. **MVP 4 apps cannot brand themselves.** With no source style vocabulary and runtime
   themes only, every button looks the same within a theme. That limitation is stated in the
   ADR and the design rather than implied away.
4. **Several NFR-A11Y-01 fields have no source trigger.** `checked`/`expanded`/`busy` (no
   checkbox/switch/disclosure/progress primitive), `hint`, live regions, heading levels
   above 1, explicit focus order, and a disabled `TextField` (no `enabled` property) cannot
   be expressed. The model carries the fields, always at their defaults, and records the
   source additions as deferred and needing approval (OQ-A11Y-01/02).

## 2. Preconditions and baseline

### Toolchain

Rust 1.97.0 from the documented PyPI wheels `arena-rust-toolchain[all]==1.97.0` (no rustup):
`rustc 1.97.0 (2d8144b78 2026-07-07)`, `cargo 1.97.0 (c980f4866 2026-06-30)`,
`rustfmt 1.9.0-stable (2d8144b788 2026-07-07)` — identical to the 9C and 9D sessions.

### Untouched-tree baseline

Command: `cargo test --workspace --offline --no-fail-fast` (log `/tmp/s_9e_baseline.log`).

| Non-doc aggregate | Result |
|---|---:|
| Test binaries | **73** |
| Passed | **840** |
| Failed | **0** |
| Ignored | **0** |

**Matches `reports/PHASE_09_9D_DESIGN_REPORT.md` §2 exactly**, so the pre-condition gate
passed and no STOP was required. The command still exits 101 because this toolchain has no
`rustdoc`; the same 28 doctest targets cannot launch, as the 9C report accepted. No doctest
success is claimed. Only documentation changed in this session.

## 3. Deliverables

| File | Status | Content |
|---|---|---|
| `docs/ui/GRAPHICS_TYPOGRAPHY.md` | **New, 773 lines** | Text pipeline (bundled font stack, itemisation, UAX #9 bidi, HarfBuzz shaping at integer LU scale, UAX #14 greedy wrapping), the `TextMetrics` provider rules, the measurement-provenance handoff, `ShapedText`/glyph-run schema for the 9D text port, digest `MetricsId`, caching, graphics (colour model, inset decoration, primitive scope, images/vector assets), theme table and token set, invariants `TXT-INV-1..6`/`GFX-INV-1..4`, verification obligations, `OQ-TXT-*`/`OQ-GFX-*`. |
| `docs/ui/ACCESSIBILITY.md` | **New, 524 lines** | Semantics IR v1 (nodes, roles, state, focus order), derivation per primitive, placement decision + NFR wording revision, label resolution and diagnostics, focus/keyboard model, scalable-text mechanism, high-contrast targets, touch-target lint boundary, platform mapping intent (9G), invariants `A11Y-INV-1..6`, tests, `OQ-A11Y-*`. |
| `ADR-0025-shared-harfbuzz-text-pipeline.md` | **New, 119 lines** | Resolves OQ-LAY-02 and the typography parts of OQ-LAY-07; one shaping pass for measure+draw; digest metrics identity; font scale is a relayout; measurement log; delivery open. Alternatives and consequences recorded. |
| `ADR-0026-runtime-theme-tokens-no-source-style-syntax.md` | **New, 100 lines** | Resolves OQ-RND-01: token indirection, built-in themes, paint-only theme changes, inset decoration, deferred language increment with its sema scope. |
| `ADR-0027-semantics-ir-and-a11y-requirement-wording.md` | **New, 107 lines** | Resolves OQ-RND-02 (and OQ-RND-03/08/09 at the model level); records the NFR-A11Y-01 wording revision and why it changes location, not substance. |
| `NON_FUNCTIONAL_REQUIREMENTS.md` | **Revised (documented)** | NFR-A11Y-01 reworded with a dated rationale; NFR-I18N-01 parity-path scope note; NFR-LAY-02's "pending 9E" note updated to "decided, implementation pending"; the 9D scope note extended with the paint/font-scale split. |
| `ROADMAP.md` | **Additive notes** | 9E design status and a gate-5a update: metrics source decided, OQ-LAY-02 resolved, text parity still unverified. |
| `LAYOUT_ENGINE.md` | **Surgical status edits** | §8.5 OQ-LAY-02 marked RESOLVED with the resulting obligations; §12 preamble and row updated; §16 handoff updated. Schema and rules unchanged. |
| `RENDERING_ARCHITECTURE.md` | **Additive notes** | §7.2 port now specified by 9E; §10.1 OQ-LAY-02 resolved (two-branch table retained as history); §13 status block for resolved OQ-RND rows; §15 handoff row updated. No 9D decision was altered. |
| `docs/decisions/README.md` | **Index rows** | ADR-0025/0026/0027 listed as Proposed. |
| `reports/PHASE_09_9E_DESIGN_REPORT.md` | **New** | This report. |

## 4. Decisions

"Decided" rests on an existing normative document; "Proposed" is this design's choice and
needs acceptance.

| # | Decision | Label | Where |
|---|---|---|---|
| D1 | The host draws exactly what the engine measured (glyph ids, positions, line breaks); a port that cannot honour them errors rather than substituting. | **Proposed** (ADR-0025 dec. 1; resolves OQ-LAY-02) | GT §9, TXT-R-03 |
| D2 | One shaping pass yields both `TextResult` and `ShapedText`; `shape(req).metrics == measure_text(req)` is a tested invariant. | **Proposed** (ADR-0025 dec. 2) | GT §8.3, TXT-INV-5 |
| D3 | One shaper (embedded HarfBuzz) on every host, at an integer LU scale, no system fonts in the parity path. | Decided (ADR-0023 dec. 5, NFR-LAY-02, LAY-R-03); Proposed (integer-scale and no-system-font rules) | GT §§4, 6 |
| D4 | `metrics_id` is a SHA-256 digest over shaper version/variant, font digests in fallback order, shaping config, algorithm versions, typography table, and font scale. | **Proposed** (ADR-0025 dec. 4) | GT §10, TXT-INV-4 |
| D5 | Font scale selects a different metrics table and relays out; theme/contrast are paint-only. | **Proposed** (ADR-0025 dec. 5, ADR-0027 dec. 7; resolves OQ-RND-09) | GT §13.4; A11Y §7 |
| D6 | Bundled font stack covers Latin/Greek/Cyrillic, Arabic/Persian/Urdu, Hebrew, Devanagari, Thai; emoji and CJK are out of MVP 4 and take the labelled unsupported-text path. | **Proposed** (OQ-TXT-03 keeps the coverage decision open for product) | GT §4.1 |
| D7 | Wrapping is greedy UAX #14, break-then-shape per line (`wrap_strategy = v1`); no hyphenation, justification, max-lines, or truncation (no vocabulary exists). | **Proposed** (resolves the typography parts of OQ-LAY-07) | GT §7 |
| D8 | Paint values come from a runtime theme table with token indirection; the source language gains no style syntax. | **Proposed** (ADR-0026 dec. 1; resolves OQ-RND-01) | GT §§12–13, GFX-R-02/03 |
| D9 | Built-in themes only (`nexa-light`, `nexa-dark` and their high-contrast variants), selected by the host; the default palette is a labelled placeholder. | **Proposed** (ADR-0026 dec. 3/6) | GT §13.3–13.4 |
| D10 | All decoration is inset within the node's Layout IR frame; paint never extends geometry. | **Proposed** (ADR-0026 dec. 5) | GT §12.2, GFX-INV-3 |
| D11 | Primitive set v1: rect, rounded rect, clip, glyph run, image placeholder, inset border, focus ring. Paths, gradients, elevation, transforms, and bitmaps are reserved, not implemented. | **Proposed** (ADR-0026; OQ-GFX-04) | GT §12.3 |
| D12 | Accessibility data lives in a Semantics IR v1 keyed by `NodeId`; the Layout IR and its `model_version` are untouched. | **Proposed** (ADR-0027 dec. 1/2; resolves OQ-RND-02) | A11Y §§3–4 |
| D13 | NFR-A11Y-01 is reworded so its location is explicit; completeness and mapping obligations are unchanged. | **Proposed** (ADR-0027 dec. 3) | NFR §5; A11Y §4.3 |
| D14 | Semantics are derived from element kind and committed props; roles are a closed v1 set (`button`, `text_input`, `text`, `heading`, `image`, `scroll_view`); missing labels and unknown kinds are diagnostics. | **Proposed** (ADR-0027 dec. 4/6; resolves OQ-RND-08) | A11Y §§3.2–3.3, 5 |
| D15 | Focus order is the preorder of focusable nodes, identical to paint order; wrap at the ends; focus is presentation state and never geometry. | **Proposed** (ADR-0027 dec. 5; resolves OQ-RND-03) | A11Y §6 |
| D16 | Contrast targets: ≥4.5:1 default (AA), ≥7:1 high contrast (AAA) for text; focus ring ≥3:1/≥4.5:1; checked on token values in CI. | **Proposed** (extends the AA lint in `PREVIEW_ARCHITECTURE.md` §3) | A11Y §8 |
| D17 | The 48 dp touch target remains a lint, not a layout rule; hit areas are not silently expanded beyond the frame. | Decided (LAYOUT_ENGINE §7.9, OQ-LAY-08); Proposed (no-expansion rule) | A11Y §9 |
| D18 | Diagnostic codes for text/graphics/a11y lints are **not** allocated here; the `P####` preview and `W1xxx` UI-warning families own them. | **Proposed** (OQ-LAY-12 precedent) | GT §15 |

## 5. Open questions

Exact questions in `GRAPHICS_TYPOGRAPHY.md` §17 and `ACCESSIBILITY.md` §13.

| ID | Question (short) | Blocks | Owner |
|---|---|---|---|
| OQ-TXT-01 | Additive 9C measurement log, or Layout IR v2 provenance field? | All text-bearing rendering; 9D-impl full | 9C |
| OQ-TXT-02 | HarfBuzz delivery: vendored C++ + thin `unsafe` wrapper vs a pure-Rust equivalent; which budget absorbs the size? | 9E-impl start; the `.so` size claim | 9E-impl + budget owner |
| OQ-TXT-03 | Are emoji (colour fonts) and CJK in the MVP 4 bundled stack? | Script-coverage claim; font payload | 9E-impl + product |
| OQ-TXT-04 | NFC-normalise runtime strings before shaping? | Measurement of canonically equivalent text | 9E |
| OQ-TXT-05 | Fixed shaping language, or a later explicit language input? | Localisation beyond direction | 9E + i18n |
| OQ-GFX-01 | Is a source-level style vocabulary ever added; with what syntax and sema scope? | App branding | UI language owner |
| OQ-GFX-02 | How does an app supply a custom brand theme (format, loading, validation)? | Branded apps | 9G + 9E |
| OQ-GFX-03 | Image asset pipeline: formats, density buckets, decode cache, `Image.source` resolution | `Image` beyond a placeholder | 9G + 9E |
| OQ-GFX-04 | Gradients, paths, elevation, wide-gamut, transforms as display-list primitives? | Custom visuals | 9D + 9E |
| OQ-A11Y-01 | Source-level a11y properties (role, heading level, focus order, hint, live region, checked/expanded) — which increment? | Author-declared semantics | UI language owner |
| OQ-A11Y-02 | Can a `TextField` be disabled, and what is its value at semantics-build time? | Disabled-input semantics; `value` | 9B + 9G + language owner |
| OQ-A11Y-03 | On unmount of the focused node: clear focus or restore to a nearest survivor? | Predictable keyboard navigation | 9F + 9G |
| OQ-A11Y-04 | Locale-sensitive announcements/formatting, and where the locale comes from | Localised a11y | 9G + i18n |
| OQ-A11Y-05 | Which a11y behaviours are verified, on which device/API level, with what evidence label? | Any "supported" a11y claim | QA + 9G |

Unchanged and untouched: OQ-LAY-03/04/06/08/10–14, OQ-UI-20/21, 9B limitations, 9B.1g, the
Core debts, and OQ-RND-04/05/07/10. OQ-LAY-07 is resolved only for what this design owns
(sizes, line height, wrapping, BiDi order); max-lines/truncation/justification stay open.

## 6. Parity (NFR-LAY-01/02)

| Claim | Status after this design |
|---|---|
| Box-model geometry bit-identical across hosts | Required, unchanged from 9C (verified on this host only). |
| **Text geometry** bit-identical across hosts | **Now architecturally possible and required**: one shaper, one font stack, integer LU output, digest identity. **Unverified** — 9E-impl and an Android runner are needed; iOS is Tier 3. |
| No platform measurement anywhere in the geometry path | Required and preserved; the shaper is engine-side, and the interface has no path for a host measurement. |
| Paint values identical for a theme identity | Required (token equality). |
| Pixel/glyph appearance | **Not claimed** (ADR-0008 decision 3). |
| Native-leaf interior text | **Not claimed** (9D §4.4, GT §9.3). |
| Font scale | Any claim names the metrics identity; different scales are not comparable (ADR-0025, ADR-0027). |

The NFR edits scope these claims; **no requirement was weakened**. NFR-A11Y-01's revision
moves a location, not an obligation, and is annotated in place with its rationale.

## 7. Verification of this session

| Check | Result |
|---|---|
| Baseline non-doc aggregate | **840 / 0 / 0 across 73 harnesses** — matches the 9D report exactly. |
| Code changes | **None.** Documentation only (`git diff --stat` at the design commit). |
| `git diff --check` | Passed (no whitespace errors). |
| Targeted test re-run after edits | Not run: docs only, no build input changed, so the 840/0/0 baseline still applies. |
| Doctests | Not run; the 28 `rustdoc`-less targets remain the accepted limitation. |
| Device, shaper build, fonts, rendering, benchmarks | Not run. **No font is bundled, no shaper is built, and no size, timing, parity, or a11y claim is made.** |

## 8. Handoff

### Is 9E-impl unblocked?

**The design is complete; implementation is blocked on exactly two decisions, both
bounded.**

| 9E-impl slice | Unblocked now? | Gate |
|---|---|---|
| Theme tables + token set + contrast check (data only) | **Yes** | — |
| Semantics IR + role/label/focus derivation + golden dumps | **Yes** (no device needed) | OQ-A11Y-02 for `TextField` `value`/`disabled` |
| Font scale ladder + metrics identity plumbing | **Yes** | OQ-TXT-03 for exact coverage |
| Text pipeline: font stack, itemisation, bidi, shaping, wrapping, `TextMetrics` provider, `ShapedText` | **No** | OQ-TXT-02 (shaper delivery + size budget), OQ-TXT-01 (measurement-log handoff) |
| Glyph-run drawing on a real host | **No** | 9G, and a Tier 2 runner |

### After 9E-impl, is 9D-impl-full unblocked?

**Yes, conditionally.** With a production `TextMetrics` provider and `ShapedText`, the two
inputs 9D was missing — real glyph runs and resolved paint values — exist, so `DrawText`,
`FocusIndicator`, and real paint can be implemented. The remaining conditions are process,
not design: OQ-TXT-01 must land as a 9C interface addition (otherwise 9D cannot reproduce
measured line breaks), OQ-RND-04 must fix which Android leaves are native, and OQ-RND-05
must fix how a `TextField`'s value reaches semantics. None of those is blocked on an
unresolved *rendering* question any more.

### Recommended next session: **9E-impl, phase A (bounded shaper decision), then phase B**

1. **Phase A (bounded experiment):** satisfy OQ-TXT-02 — build the candidate delivery
   (vendored HarfBuzz C++ with a confined `unsafe` wrapper, versus a pure-Rust equivalent),
   measure the stripped `.so` and font payload, confirm an offline build works for host and
   (if the NDK becomes available) `aarch64-linux-android`, and take the size-budget decision.
   This is the only gate on the whole text stack, and it is measurable rather than arguable.
2. **Phase B:** the `TextMetrics` provider + `ShapedText` + theme tables + Semantics IR,
   with the golden-test harness (T-TXT-GRID, T-A11Y-DUMP). This is the work that unblocks
   9D-impl full.
3. **In parallel, unblocked today:** theme tables with the contrast check, and the
   Semantics IR with its golden dumps — neither needs the shaper.

## 9. Explicit non-handoff

This session did not start 9E-impl or 9D-impl, did not build or bundle a shaper or a font,
did not allocate diagnostic codes, did not add source properties or builtins, did not touch
the parser, sema, or HIR lowering, did not change the Layout IR schema, and did not resolve
OQ-UI-20/21, OQ-LAY-15, 9B limitations, 9B.1g, or any Core debt.
