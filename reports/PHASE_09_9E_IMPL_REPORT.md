# PHASE 09 — 9E-impl report

**Phase:** 09 · **Step:** 9E-impl (graphics primitives, text pipeline, accessibility)
**Branch:** `arena/fde08554-nexa` (base `6f92beab`)
**Status:** **COMPLETE** — all four steps landed, one commit per hard-gate step
(code + tests + report section): `90f48d6` (text), `f6994bf` (graphics),
`6f2e6a4` (a11y), plus the docs/final-pass commit this revision belongs to.

Normative inputs: `docs/ui/GRAPHICS_TYPOGRAPHY.md` (GT), `docs/ui/ACCESSIBILITY.md` (A11Y),
`docs/ui/RENDERING_ARCHITECTURE.md` (RA), `docs/ui/LAYOUT_ENGINE.md` §8, ADR-0023/0025/0026/0027/0028,
`reports/PHASE_09_9E_DESIGN_REPORT.md`, `reports/PHASE_09_9E_FOLLOWUP_REPORT.md`.

---

## 1. Status and scope delivered so far

| Step | Content | State |
|---|---|---|
| 0 | Pre-condition gate + baseline capture | **Done** (§2) |
| 1 | Shaper delivery wiring + bundled font stack + text pipeline (GT §§3–11) + T-TXT-* tests | **Done** (§3, §4) |
| 2 | Graphics primitives: colours, themes/tokens, shapes, images/vector assets (GT §§12–13) + T-GFX-* | **Done** (§5) |
| 3 | Accessibility: labels/roles/focus/keyboard/high-contrast/scalable text per resolved NFR-A11Y-01 (A11Y §§3–8) + T-A11Y-* | **Done** (§6) |
| 4 | Regression re-run, KNOWN_LIMITATIONS + GT/A11Y dated notes, release determinism, final report pass | **Done** (§7) |

Out of scope, unchanged: 9D-impl, 9F, 9G/9H, 9B.1g, Core debts, parser/sema/HIR (frozen),
MIR additive-only, OQ-UI-20/21 and other OPEN OQs.

## 2. Pre-condition gate and baseline

- **Pre-condition: PASSED.** Non-doc aggregate of `cargo test --workspace --offline
  --no-fail-fast` on base `6f92beab` = **849 passed / 0 failed / 0 ignored**, matching
  `reports/PHASE_09_9E_FOLLOWUP_REPORT.md` final count 849. Loose-grep count 75 = 73 strict
  harness lines + the 2 `test result_string_*` test names (counting method of the followup);
  28 rustdoc-limited doctest targets fail to launch (`rustdoc` absent in this environment) —
  the accepted environment limitation, not a test failure. Log: `/tmp/s_9e_impl_baseline.log`.
- Toolchain: Rust 1.97.0 (`/tmp/arena-rust-installed`), `CARGO_HOME=/tmp/cargo-home`, builds
  and tests run `--offline` throughout.

## 3. Shaper delivery + font payload (size delta)

### 3.1 Shaper (ADR-0028, OQ-TXT-02 — already resolved; wired here)

- `runtime/nexa-ui` now depends on the vendored stack through `[workspace.dependencies]`
  path entries: `rustybuzz` 0.20.1 (ADR-0028's twelve-crate closure) **plus** the UAX #9
  implementation `unicode-bidi` 0.3.18 and UAX #14 `unicode-linebreak` 0.1.5 that GT §5.2/§7.1
  require, and `unicode-script` 0.5.7 (already in the closure) for §5.3 itemisation.
  No registry access, no C toolchain; `cargo build --workspace --offline` green.
- **Delivery result vs ADR-0028: unchanged** — still vendored pure-Rust path dependencies, no
  platform stack, ADR-0018 not invoked, first-party crates keep `unsafe_code = "forbid"`.
- **Size delta (Measured):** ADR-0028's numbers stand (Δ `.text` **+561,132 B** size-optimized,
  **+719,985 B** default release, x86-64, font bytes excluded). Two additions this step:
  - **Font payload (new, Measured):** 10 subsetted Noto faces = **776,368 B** embedded via
    `include_bytes!` (originals 2,078,556 B; design estimate 0.8–2.0 MiB *before* subsetting —
    actual 1.98 MiB, inside the band). This lands in `.rodata`, not `.text`.
  - Two extra crates (`unicode-bidi` 301 KiB + `unicode-linebreak` 1.5 MiB including data files)
    of source; compiled contribution is folded into any future re-measurement of §3.1 tables —
    the followup's harness (`tools/oq-txt-02`) measures only the shaper closure and is not
    re-run here (its numbers are ADR-0028's record).
- `vendor/text-shaper/README.md` updated: 14-crate pinned table (with codeload tarball
  sha256 for the two new crates), patches 5–6 (bidi manifest de-registry; linebreak std-only
  generator + committed generated `tables.rs`), license rows, `unsafe` audit
  (400 → **401** items: +1 `unicode-bidi` `repr(transparent)` transmute at `level.rs:207`;
  `unicode-linebreak` audits at 0), and the warning inventory (7 cosmetic
  `mismatched_lifetime_syntaxes` in `ttf-parser`, 1 dead trait fn in `rustybuzz` — both
  pre-existing upstream; the bidi `unexpected_cfgs` warnings were eliminated by declaring the
  removed optional features as inert no-ops).
- `unicode-linebreak`'s generated `src/tables.rs` was produced by the std-only patched
  `gen-tables/` and **passes the crate's official conformance test**
  (`test_lb_default` vs Unicode's `LineBreakTest.txt`, run 2026-12-19). `LineBreak.txt`,
  `gen-tables/`, and `tests/` are kept as a deliberate exception to the strip-tests
  convention (provenance + conformance evidence), recorded in the README.

### 3.2 Bundled font stack (`vendor/fonts/`, new)

- 10 faces from `notofonts/noto-fonts` commit `ffebf8c1ee449e544955a7e813c54f9b73848eac`
  (`hinted/ttf/…`), subsetted with `fonttools` to the MVP 4 script ranges (OQ-TXT-03
  recommendation implemented: Latin/Greek/Cyrillic, Arabic, Hebrew, Devanagari, Thai —
  emoji/CJK stay out), OFL-1.1 license kept (`vendor/fonts/noto/OFL.txt`), digests and a
  deterministic regeneration script recorded in `vendor/fonts/README.md`.
- Subset determinism verified byte-for-byte (two runs identical). Faces are selected by
  content digest, weight (exact → nearest-lower → nearest-higher), then fixed stack order —
  the §4.1 rules 1–2.
- **Typography table adjustment (sanctioned, §13.2 "provisional"):** the design's provisional
  line-height rationals (Body 3/2, Heading/Caption 4/3) violate the §8.2 invariant
  `line_height ≥ ascent + descent` for the bundled faces — worst case Noto Naskh Arabic at
  1.703 em (Body needs 1743 LU, 3/2 gives 1536). 9E-impl ships **7/4 for every role**
  (Body 28 dp, Heading 42 dp, Caption 21 dp), which fits all ten faces at 1.0×/1.5×/2.0×.
  The table stays a metrics-table input; `metrics_id` covers it; a regression test pins the
  would-be violation so the reason cannot be forgotten.

## 4. Text pipeline (step 1 — code + tests)

### 4.1 What was built (`runtime/nexa-ui/src/text/`)

| Module | Contents |
|---|---|
| `mod.rs` | `TextPipeline` (the production `TextMetrics` provider + `shape()`), stages ②–⑧ of GT §3, greedy UAX #14 `plan_lines` (wrap v1), bounded cache (capacity 1024, clear-on-full, §11), `TextShapeError` + `placeholder_label()` (TXT-R-08), 9C error mapping (interface unmodified). |
| `fonts.rs` | Embedded 10-face stack, digests, weight/coverage selection, `primary_face` for the §8.2 baseline. |
| `typography.rs` | Scaled typography table (FontScale 1.0/1.5/2.0 exact rationals), §8.2 invariant check at build (startup error), §10.1 `metrics_id` = `nexa-hb/1:` + hex(sha256(canonical bytes)) over the five fixed-order inputs. |
| `shaped.rs` | §9.1 schema `ShapedText/ShapedLine/GlyphRun/Glyph`, `to_text_result()` (TXT-INV-5 projection), canonical `to_json()` for goldens. |
| `sha256.rs` | In-tree FIPS 180-4 SHA-256 (no new dependency; standard vectors tested). |

Contract points implemented exactly: integer LU everywhere (TXT-R-07 — HarfBuzz `em_scale`
rule applied engine-side as `i64` trunc-toward-zero, since rustybuzz exposes no scale API;
same integers HarfBuzz emits at that scale — recorded as an implementation location choice,
not a value deviation); base direction only from the request (TXT-R-09); no system font ever
(TXT-R-01/02); `\n` mandatory breaks, `\t` = one space (§6); empty string → 0/0/0/0;
`width/line advance` clamped to `max_width` when bounded while glyph positions stay true
(the §9.1 rule and `validate_text_result` contract); `cluster` = absolute UTF-8 byte offset
into the request text.

### 4.2 Interpretations recorded (no OQ needed; design-consistent)

1. **Common/Inherited contextual attachment ("ctx-common-v1"):** ZWJ/ZWNJ, marks, and spaces
   attach to the neighbouring non-common script and (when covered) face, so joining sequences
   (Devanagari conjuncts, Arabic) are not split; `\n` is a hard barrier. GT §5.3's literal
   boundary rule is applied after this resolution step; the policy string is part of
   `metrics_id` (§10.3 shaping configuration).
2. **Unsupported text:** GT §15/TXT-R-08's "labelled placeholder + diagnostic" is delivered as
   a typed error from `shape()`/`measure_text()` (reusing 9C's `UnsupportedCharacter`/
   `UnsupportedControl` variants — no interface change) plus `placeholder_label()`, the exact
   string 9D feeds to `TextPlaceholder { reason }` (RA §6.2) with its diagnostic. No system
   font, no bare `.notdef`, no silent substitution — asserted in tests.
3. **Line counting (UAX #14):** production counts `linebreaks()` segments; a trailing `\n`
   does **not** add an empty line (the `linebreaks` end-of-text break deduplicates with the
   `\n` break), while mid-text newlines match the 9C stub's counting. GT §7.1 makes UAX #14
   normative, so the production provider follows it; the difference from `LatinTableMetrics`'s
   +1-per-`\n` loop is recorded here rather than papered over.
4. **Baseline face:** §8.2's `face_ascent_units` is read as the role's `sans-latin` face
   (the §13.2 face slot) — its ascent defines `baseline_lu` for every line of the request.
5. **Bidirectional display order** comes from the pinned `unicode-bidi`'s
   `visual_runs()` (L1 + L2 per line); within a visual run my finer (face, script) pieces are
   emitted in byte order for even levels and reversed for odd levels (L2 at run granularity),
   and rustybuzz's RTL output is already visual left-to-right — verified empirically before
   implementation (Hebrew `שלום` → clusters 6,4,2,0; `hello אב` → `hello בא`).

### 4.3 Tests added (step 1): 23 new (nexa-ui lib 98 → **121**; workspace 849 → **872**, 0 failed)

| Obligation | Test(s) |
|---|---|
| T-TXT-EQ / TXT-INV-5 | `t_txt_eq_measure_equals_shape_metrics` — 10-string corpus (Latin, Arabic, Hebrew, Devanagari, Thai, empty, `\n`, tab, over-wide, mixed-direction) × 3 roles × bounded/unbounded: `measure_text == shape().to_text_result`. |
| T-TXT-DET / TXT-INV-2 | `t_txt_determinism_bytes_and_cache_transparency` (fresh pipeline → byte-identical JSON; cache clear transparent), `t_txt_grid_goldens` repeat runs, `sha256_matches_standard_vectors`. |
| T-TXT-ID / TXT-R-05 | `metrics_id_changes_with_every_identity_input` (font scale, line-height rational), `stack_loads_ten_faces_with_expected_digests`, `t_txt_grid_goldens` pins `nexa-hb/1:068a7fe6171947efd7e27f14277dd557b337875ee84f1ed0bf32f914077a48c9`. |
| T-TXT-BIDI / §5 | `t_txt_rtl_runs_are_visual_with_descending_clusters`, `t_txt_bidi_mixed_paragraph_hand_derived`, golden cases 1–3 (Hebrew/Arabic visual order, levels, L1 trailing-space split). |
| T-TXT-WRAP / §7 | `t_txt_wrap_greedy_and_overwide_word` (greedy fit, §7.3 over-wide unit not split, clamp + true glyph positions), `t_txt_wrap_mandatory_breaks_count_lines_like_uax14`. |
| T-TXT-UNSUP / TXT-R-08 | `t_txt_unsup_yields_labelled_placeholder_and_no_substitution` (emoji, CJK, `\r`, C0 — typed errors + label, measure path agrees). |
| T-TXT-GRID / TXT-R-04 | `t_txt_grid_goldens` — 4 frozen `ShapedText::to_json()` byte goldens (Latin, Hebrew, Arabic, mixed+bounded) under the frozen `metrics_id`. |
| §8.2 metrics | `t_txt_baseline_and_height_follow_table`, `t_txt_empty_string_convention`, `t_txt_latin_single_glyph_advance_is_hand_derived` (`H` = 741×1024/1000 → **758 LU**, hand-derived from hmtx), `invariant_holds_for_every_role_and_face_at_1x_and_scale`, `provisional_3_over_2_would_fail_the_invariant`. |
| §6 controls | `t_txt_tab_advances_as_one_space`, `t_txt_metrics_id_mismatch_is_typed` (mismatch + negative max width → `Overflow`, mirroring the 9C stub). |

- **T-TXT-INT (no floating point):** review obligation — the metrics path after table
  construction is integer-only (`i64` scale/rounding, integer wrap fit, integer baseline);
  the only floats are the table's exact `F32`→`LU` role-size conversion (permitted by
  TXT-R-07's own wording) inside `TypographyTable::built`, executed once at startup.
- **T-TXT-DET across debug/release:** debug runs are green; a `--release` confirmation run
  is recorded in §7 of the final pass.

## 5. Graphics primitives (step 2 — code + tests)

### 5.1 What was built (`runtime/nexa-ui/src/graphics/`)

| Piece | Contents |
|---|---|
| Colour model (§12.1) | `Rgba8` (sRGB, 8 bpc, straight alpha; `#RRGGBB` const parsing); no wide-gamut/HDR (OQ-GFX-04 out of scope). |
| Token identity (GFX-R-02) | `TokenId` string newtype (9E owns the value side per RA §5.2/OQ-RND-01); `color_tokens` = the exact nine §13.3 names; `shape_tokens` = `corner_radius`, `border_width` (§13.2's map keys). |
| Themes (§13.2–13.4) | `Theme { id, mode, colors, shapes }` with the four built-ins (`nexa-light`, `nexa-dark`, `nexa-high-contrast-light`, `nexa-high-contrast-dark`); `Theme::builtin` rejects unknown ids (no silent fallback, OQ-GFX-02 stays open); `Theme::color/shape` are pure lookups returning `PaintDiagnostic` on miss (GFX-INV-1, §15's distinct "unresolved paint" — never a default). |
| §8.2 `typography` column | Delivered as `text::TypographyTable` (module docs record why: identical across built-in themes, scale is a separate A11Y §7 input). |
| Inset decoration (§12.2) | `inset_rect` (saturating, provably inside the frame — GFX-INV-3), `focus_ring_rect` (A11Y §6.4 geometry), `PAINT_ORDER` canonical stage list for 9D. |
| Images/vector (§12.5) | `image_placeholder()` — every MVP 4 image resolves to a token-filled placeholder + `AssetDiagnostic` (GFX-R-08; no decoding, OQ-GFX-03); vector assets remain build-time raster sources — no runtime parser implemented or required. |
| Contrast (§8) | `contrast_ratio` (WCAG 2.1) — a data lint for token values and a preview helper; **not** in the metrics path (TXT-R-07 is scoped to text metrics). |

### 5.2 Palette conflict resolved (GFX-R-05 vs §13.3 placeholders)

A11Y §8 requires the **default** themes to meet its targets (GFX-R-05 is a MUST); the §13.3
placeholder pair `disabled_on_surface` fails it as written: light `#8C8C8C` on `#E8E8E8` =
**2.74:1**, dark `#6E6E6E` on `#2A2A2A` = **2.81:1** (target ≥3:1). 9E-impl ships
**`#808080`** (3.22:1) and **`#757575`** (3.12:1) respectively — the minimum change that
satisfies the MUST; the palette is explicitly a "labelled placeholder … not a design
deliverable", so the requirement wins over the placeholder datum (ledger D-10). Every other
given pair passes as written (light primary 6.73:1, focus 6.39:1, outline 5.10:1; dark
focus 10.9:1, …).

High-contrast values were authored by 9E (§8.2 fixes the names and the targets, not the
data) to clear AAA: HC-light `#000000` on `#FFFFFF` (21:1), HC-dark `#FFFFFF` on `#000000`
(21:1), button pairs ≥7:1, focus/border ≥4.5:1 — all asserted by the tests below.

### 5.3 Tests added (step 2): 9 new (nexa-ui lib 121 → **130**, 0 failed)

| Obligation | Test(s) |
|---|---|
| T-GFX-TOK / GFX-INV-1 | `t_gfx_tok_every_token_resolves_in_every_builtin_theme` (9 colour + 2 shape tokens × 4 themes), `t_gfx_tok_unresolved_token_is_a_distinct_diagnostic` (unknown token → `PaintDiagnostic`, never a default). |
| T-GFX-CONTRAST / GFX-R-05 | `t_gfx_contrast_default_pairs_meet_aa` (5 §8 pairs × light/dark ≥4.5/3/3), `t_gfx_contrast_high_contrast_pairs_meet_aaa` (5 pairs × both HC ≥7/4.5/4.5), `t_gfx_colour_model_round_trip` (21:1 anchor + light primary ≥4.5). |
| T-GFX-INSET / GFX-INV-3 | `t_gfx_inset_decoration_never_leaves_the_frame` (frames incl. degenerate/negative-origin × 4 widths; saturation; focus ring inside; §12.2 `PAINT_ORDER` pinned). |
| GFX-R-04 / GFX-INV-2 | `t_gfx_token_equality_across_hosts_is_the_same_lookup` (two loads of each built-in agree; unknown theme ids rejected). |
| GFX-INV-4 / A11Y-INV-6 | `t_gfx_inv4_theme_change_alters_no_lu_value` (theme identity changes touch no text input; shaping byte-identical). |
| GFX-R-08 | `t_gfx_image_placeholder_is_labelled_never_blank` (placeholder + diagnostic with reason and source). |

## 6. Accessibility (step 3 — code + tests + doc note)

### 6.1 What was built (`runtime/nexa-ui/src/a11y/`)

| Piece | Contents |
|---|---|
| Semantics IR v1 (§3.1) | `SemanticsIr { version, layout_version, viewport_dir, root, diagnostics }`, `SemanticNode`, `SemanticState`, `SemanticDiagnostic` — exactly the §3.1 field list and order, canonical `to_json` pinned by goldens. |
| `build_semantics(committed, layout_ir, dir, focus, metrics_id)` | The §3.1 pure function: pruning to semantic nodes (geometry-only containers removed, `Fragment` flattened), committed-preorder children (§3.4), identity via `NodeId::from_context` — the same id space as layout/scene/dispatch (A11Y-R-02, A11Y-INV-2, asserted against the Layout IR box ids). Reads no clock/locale/platform API and never touches `PropValue::State` (T-A11Y-PURITY review gate — the signature admits nothing else). |
| Roles (§3.2) | `button`, `text_input`, `text`, `heading` (level 1 by absence of a level field), `image`, `scroll_view`; `container` **only** as the root-anchor wrapper (§6.2). Unknown kinds → diagnostic, no node (A11Y-R-10). |
| Labels (§5) | §5.1 resolution order implemented verbatim: Button `a11y_label` → `label`, TextField `placeholder`, Image `a11y_label`, Text/heading = content; missing/empty after the order → `None` + a code-free diagnostic (§5.2; no `E####`/`P####`/`W1xxx` allocated, D18). |
| State (§3.3/§3.5) | Button `disabled = !enabled` (absent = enabled); TextField `disabled` always `false`; `focused` from the focus input only; `checked`/`expanded`/`busy`/`hint`/`value` **always `None`** — option (b) honoured, no invented triggers (OQ-A11Y-01/02). |
| Focus model (§6) | Focusable set = enabled `Button` + `TextField` (§6.1); `focus_order` = preorder index (§6.2, A11Y-INV-4); pure `next_focus`/`prev_focus` with wrap at both ends, `resolve_focus` (clear-to-none on unmount, §6.3 / OQ-A11Y-03 — never restore); initial focus `None` (§6.3). Tab/Shift+Tab map to these transitions; Enter/Space → activation is the same event as pointer click (`UI_LANGUAGE.md` §7.2) and is a 9D/9G input contract — 9E ships no event code (D-19). |
| High contrast (§8) | Built-in HC themes + §8.1 pair targets asserted in step 2 (T-A11Y-CONTRAST ≡ `t_gfx_contrast_*`, same table); step 3 adds `t_a11y_high_contrast_is_a_host_input` (availability, same token names, focus-ring ≥4.5:1, host-id selection — no OS read). |
| Scalable text (§7) | Ladder 1.0×/1.5×/2.0× = `FontScale::{One,OneAndAHalf,Two}`; distinct `metrics_id`s, relayout (text-box heights strictly grow), §8.2 invariant runs inside `TypographyTable::built` at every step, §7.4 no-silent-clipping (overflow reported instead) — all asserted in `t_a11y_scale_ladder_relayouts_without_clipping`. |

### 6.2 The root-anchor exception (user decision, recorded)

When pruning leaves top-level survivors with no surviving ancestor, `SemanticsIr.root` =
the committed root's `NodeId` carrying the reserved `container` role as a purely
structural wrapper (label/hint/value `None`, not focusable, survivors attached in
committed order). Recorded as the **one** explicit exception in `ACCESSIBILITY.md` §3.2
(paragraph after the role table) and §3.5 (container row amended); implemented in
`build_semantics`; asserted by `t_a11y_root_anchor_column_wrapper_exception` (Column-root
MVP 4 fixture: root id = committed root, role `container`, 9 survivors under it in
committed order) together with its complement — a semantic committed root (Button) gets
**no** wrapper.

### 6.3 Tests added (step 3): 10 new (nexa-ui lib 130 → **140**, 0 failed)

| Obligation | Test(s) |
|---|---|
| T-A11Y-DUMP (A11Y-INV-1/2/3) | `t_a11y_dump_golden_and_determinism` — byte-exact 3.5 KB golden Semantics IR of the fixture (button, heading, disabled button, text field, labelled + unlabelled image, scroll with nested column, empty text, empty-label button, pruned Column/Spacer), built twice for determinism; `t_a11y_inv2_every_semantic_id_exists_in_layout_ir` (INV-2). |
| T-A11Y-ORDER (A11Y-INV-4) | `t_a11y_order_preorder_and_focus_indices` — committed preorder of survivors pinned id-by-id; focusables `save=0, query=1, more=2, ghost=3`, strictly increasing; disabled Button excluded. |
| T-A11Y-LABEL (§5) | `t_a11y_label_resolution_and_diagnostics` — all §5.1 orders (a11y_label wins, label-only, placeholder, content, image present/absent) + exactly the three fixture diagnostics in committed order with stable messages. |
| T-A11Y-FOCUS (§6) | `t_a11y_focus_traversal_wrap_and_loss` — Tab/Shift+Tab enter points, wrap both ends, disabled excluded, unmount → `resolve_focus` = none (OQ-A11Y-03 clear), keyed reorder retains focus by `NodeId`. |
| T-A11Y-NOGEO (A11Y-INV-5) | `t_a11y_nogeo_focus_changes_no_geometry` — Layout IR bytes identical across runs; semantics differ **only** in `focused` flags (recursive field-by-field compare). |
| T-A11Y-SCALE (A11Y-INV-6, §7) | `t_a11y_scale_ladder_relayouts_without_clipping` — three distinct metrics ids, §8.2 construction check at each step, text-box heights strictly grow, fixed viewport overflows at 2.0× and reports `overflow` (§7.4), never shrinks text. |
| T-A11Y-CONTRAST (§8) | Discharged by `t_gfx_contrast_*` (same §8.1 pairs) + `t_a11y_high_contrast_is_a_host_input`. |
| §3.5 / OQ-A11Y-01/02 | `t_a11y_not_mvp4_fields_stay_unset` — hint/value/checked/expanded/busy `None` everywhere, TextField never disabled, exactly one heading. |
| Root-anchor exception | `t_a11y_root_anchor_column_wrapper_exception`. |
| T-A11Y-PURITY | **Review gate** (§11.2): `build_semantics`'s inputs are `(committed, layout_ir, dir, focus, metrics_id)` only; the module contains no `std::time`, locale, platform, or `State` read (the one `PropValue::State` path is explicitly not taken — `value` stays `None`). |

Regression: workspace **891 passed / 0 failed** (849 baseline + 23 + 9 + 10), 73 strict
harness lines, 28 rustdoc-limited targets unchanged; log `/tmp/s_9e_impl_step3.log`.
Baseline suites untouched (no 9C/9A/9B file modified in any step).

## 7. Regression, sanitizers, final verification

| Check | Result |
|---|---|
| Debug workspace (`cargo test --workspace --offline --no-fail-fast`) | **891 passed / 0 failed** = 849 baseline + 23 (step 1) + 9 (step 2) + 10 (step 3); 73 strict harness lines (75 loose, counting method of the followup), 28 rustdoc-limited targets unchanged and accepted. Log: `/tmp/s_9e_impl_step3.log`. |
| Release-mode determinism (`--release --no-fail-fast`) | **891 passed / 0 failed — identical to debug**, including every byte-golden (T-TXT-GRID 4 goldens, T-A11Y-DUMP, T-PAR-* unchanged); 73 strict / 75 loose / 28 rustdoc as in debug. Opt level changes no result (the pipeline and IRs are integer-deterministic by construction). Log: `/tmp/s_9e_impl_release.log`. |
| Baseline suites unchanged | `git diff 6f92beab..HEAD -- runtime/nexa-ui/src/layout runtime/nexa-engine tests` is **empty**: no 9C/9A/9B test or source file was modified; `lib.rs` gained only the three module registrations (`text`, `graphics`, `a11y`). The 849 baseline tests all still pass inside the 891. |
| 9C golden vectors / active suites | V-LAY-C and the engine goldens untouched (byte-goldens re-verified in both profiles). |
| ASan + LSan | **Not applicable to 9E**: the phase adds no C or runtime paths — rustybuzz, unicode-bidi, unicode-linebreak, ttf-parser are pure Rust, fonts are data, and no `cdylib`/FFI surface changed (ADR-0018 not invoked). The engine/C sanitizers remain as previously reported by their phases. |
| Doc updates | `GRAPHICS_TYPOGRAPHY.md`: dated 7/4 typography note (§13.2) + palette-adjustment note (§13.3). `ACCESSIBILITY.md`: root-anchor exception in §3.2 (paragraph) and §3.5 (container row). `KNOWN_LIMITATIONS.md`: new "Phase 09 9E" section (parity unverified, no platform stacks, placeholder palette, no device a11y claims, images never decode, …). `vendor/text-shaper/README.md`, `vendor/fonts/README.md` shipped with their trees. Module rustdocs on all three new modules. |
| Pre-condition re-check | Followup count still the acceptance record (849); the post-phase count is 891 with every delta attributable to a listed new test — no unexplained drift. |

## 8. Decisions and deviations ledger (accumulating)

| # | Item | Resolution |
|---|---|---|
| D-1 | Typography line-height 3/2 + 4/3 violates §8.2 with bundled faces (Naskh 1.703 em) | Ship **7/4** for all roles (provisional table, §13.2); regression test pins the violation; `metrics_id` covers it. |
| D-2 | rustybuzz has no scale API (design says "shaper configured with integer scale") | Apply HarfBuzz's exact `em_scale` integer rule engine-side (`i64`, trunc toward zero) — same integers; recorded as location, not value, deviation. |
| D-3 | GT §5.3 literal run boundary would split ZWJ/marks/joining | Contextual Common/Inherited attachment (`ctx-common-v1`) before boundary computation; policy in `metrics_id`. |
| D-4 | Trailing-`\n` line count (UAX #14) vs 9C stub loop | Production follows UAX #14 (GT §7.1 normative); mid-text behaviour agrees; difference recorded. |
| D-5 | TXT-R-08 mechanism (GT speaks of placeholder+diagnostic, schema has no slot) | Typed error + `placeholder_label()` → 9D `TextPlaceholder { reason }` + diagnostic; no interface change. |
| D-6 | `TextMeasureError` doc comments name the Latin stub | Production reuses the variants (semantics fit: no face covers the character); messages unchanged to avoid touching 9C goldens. |
| D-7 | unicode-linebreak ships no `src/tables.rs` | std-only patched generator run once; generated table committed; official LineBreakTest conformance passes; provenance files kept (documented exception). |
| D-8 | TextField `value` = `None` always in MVP 4 (OQ-A11Y-02 DECIDED) | §3.5 row saying `value` "Emitted" conflicts with §13 — documentation discrepancy recorded here; the row is not edited (step 3). |
| D-9 | §13.2 `Theme` structure contains a `typography` column | Delivered as `text::TypographyTable` (identical for every built-in theme; font scale is a separate A11Y §7 host input) — recorded in `graphics/mod.rs` docs; no semantic change to the table's contents. |
| D-10 | §13.3 `disabled_on_surface` placeholders fail A11Y §8 (`#8C8C8C`=2.74:1, `#6E6E6E`=2.81:1 < ≥3:1) | Ship `#808080`/`#757575`; GFX-R-05 (MUST) outranks the explicitly-placeholder datum (§5.2 above). |
| D-11 | §13.2 `shape` map keys and values unspecified | Keys `corner_radius`/`border_width`; placeholder values 4 dp / 1 dp (consistent with D9's placeholder palette). |
| D-12 | HC theme values unspecified (§8.2 fixes names + targets only) | Authored by 9E to clear AAA (§5.2); asserted by T-GFX-CONTRAST. |
| D-13 | `TokenId` type undefined anywhere (RA defers values to 9E) | String newtype in `nexa-ui::graphics` — self-describing, reusable by OQ-GFX-02's future table without an engine change. |
| D-14 | MVP 4 images/vector assets | Always placeholder + diagnostic (GFX-R-08); no decoding (OQ-GFX-03); vector assets are build-time raster only — no runtime path parser exists or is required (§12.5). |
| D-15 | `contrast_ratio` uses `f64` | Test/preview data lint only; TXT-R-07's no-float rule is scoped to the metrics path and is unaffected. |
| D-16 | §3.1 names `SemanticDiagnostic` without defining its fields | Minimal `{ node: NodeId, message: String }` — identity-keyed (A11Y-R-02), code-free (D18/§5.2); shape pinned by the T-A11Y-DUMP golden. |
| D-17 | `build_semantics` takes `metrics_id` but §3.1's field list has no home for it | Accepted as the declared provenance input (the rules list's "theme scale"); no v1 field varies with it — semantics are presentation state, not measured geometry. |
| D-18 | Root-anchor `container` wrapper | User decision 2026-12-19: committed root's NodeId + reserved role when pruning strands top-level survivors; recorded in ACCESSIBILITY.md §3.2/§3.5 as the ONE exception; tested both ways (wrapper and no-wrapper). |
| D-19 | Keyboard scope | 9E ships pure focus transitions (`next_focus`/`prev_focus`/`resolve_focus`) and the Tab/Shift+Tab mapping; Enter/Space activation ≡ pointer click is a 9D/9G input contract — no event system in 9E (§6.5). |
| D-20 | Fixture inputs discovered by the engine | Scroll requires exactly one child + explicit `axis` + explicit scroll offset; TextField/Image require explicit intrinsic sizes (OQ-LAY-06/08) — test-fixture details, recorded so future fixtures comply. |
| D-21 | T-A11Y-CONTRAST / T-A11Y-PURITY discharge | CONTRAST ≡ step-2 `t_gfx_contrast_*` (identical §8.1 table) plus the availability test; PURITY is a review gate (§11.2 wording) discharged by the signature + source review noted in §6.3. |

## 9. Commits

| # | Content |
|---|---|
| 1 | Shaper wiring + vendored UAX #9/#14 + bundled font stack + text pipeline + T-TXT-* tests + this report §1–§4. |
| 2 | Graphics primitives: colour model, `TokenId`, four built-in themes, inset decoration, image placeholders, contrast helper + T-GFX-* tests + this report §5. |
| 3 | Accessibility: Semantics IR v1 + focus model + root-anchor exception (code, tests, ACCESSIBILITY.md §3.2/§3.5 note) + this report §6. |
| 4 | Docs + final pass: GT §13 dated notes, KNOWN_LIMITATIONS Phase 09 9E section, release-mode determinism run, this report §7–§11. |

## 10. Remaining gaps (updated each step)

- **Cross-host (Android/iOS) bit-identity (T-PAR-TXT, NFR-LAY-01/02) remains unverified**
  — no Android/iOS runner exists in this environment; the pipeline is byte-deterministic
  by construction, identical across debug/release, and pinned by goldens, which is exactly
  the precondition those runners need. Recorded in `KNOWN_LIMITATIONS.md`.
- **Device-level a11y (OQ-A11Y-05) and platform mapping (9G)** — no screen-reader or
  emulator claim is made (A11Y §12 non-claims stand); keyboard *sources* and activation
  events are 9D/9G inputs (D-19).
- **OQ-RND-05 (`TextField` value)** still blocks `value`/disabled text-field semantics —
  decided not-MVP-4 (OQ-A11Y-02), revisit with 9B/9G.
- **OQ-TXT-03 (emoji/CJK), OQ-GFX-02 (custom themes), OQ-GFX-03 (image decoding), OQ-GFX-04
  (wide-gamut colour)** — open by design; the engine surfaces each as a typed diagnostic or
  placeholder, never silence.
- **Performance unmeasured** — shaping/semantics/theme-lookup costs are not benchmarked; the
  bounded caches are correctness devices.
- Palette/font-scale/typography values remain **engine-authored placeholders** (D-9..D-12),
  replaceable without engine change (GT §13.2: a table is just data).

## 11. Handoff — is 9D-impl unblocked?

**Yes — 9D-impl is unblocked.** Everything the structural display-list slice consumes now
exists as tested, offline, deterministic API in `nexa-ui`:

| 9D need (RA) | 9E delivers |
|---|---|
| Measure text for layout bindings (RA §10.1, OQ-TXT-01 delivered) | `TextPipeline` as `TextMetrics` → `LayoutOutput { ir, text }` with the measurement log. |
| Draw glyph runs (RA §7.3, §10.2) | `ShapedText { metrics_id, base_dir, width, height, baseline, line_count, lines: [ShapedLine { baseline_y, advance, runs: [GlyphRun { face, script, level, glyphs: [{id,x,y,cluster}], advance }] }] }` — GT §9 contract, byte-goldened; integer LU throughout. |
| Paint values + tokens (RA §7.3, OQ-RND-01) | `TokenId`, `Rgba8`, `Theme::{color,shape}` with the four built-ins; unresolved → `PaintDiagnostic` (never a default). |
| Focus indication (RA §6.2, A11Y §6.4) | `focus_ring_rect` (inside the frame, GFX-INV-3) + `PAINT_ORDER` (background → children → border → focus ring) + `focus_ring` token values per theme. |
| Semantics on the scene (RA §9) | `SemanticsIr` + `build_semantics` (pure, keyed by the shared `NodeId`), `focus_order`/`next_focus`/`prev_focus`/`resolve_focus`, root-anchor wrapper. |
| Image placeholder (RA §6, GFX-R-08) | `image_placeholder()` with `AssetDiagnostic` — sized by layout, never blank. |
| Font scale / theme as inputs (RA §8) | `FontScale` ladder with distinct metrics ids (relayout) and paint-only themes (GFX-INV-4/A11Y-INV-6). |

What 9D must still bring itself: the display-list command set and its writer (RA §6 — 9E
supplies values and geometry helpers, never draws), the scene builder over the committed
tree, and the focus *input* plumbing (9G sources the keys; 9D normalises). No 9E gap
blocks the structural slice; the open OQs in §10 touch platform/verification work, not the
slice's data.

**Scope confirmation:** 9E-impl complete per the approved design docs + followup
resolutions; frozen surfaces untouched (parser/sema/HIR, MIR additive-only); out-of-scope
items (9D-impl, 9F, 9G/9H, 9B.1g, Core debts, OQ-UI-20/21) untouched. Stop here as
instructed — 9D-impl not started.
