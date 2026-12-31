# ADR-0063: Linux desktop text pipeline — 9E-measured shaped runs rasterized from the bundled faces; fail-closed subset; no parity claim (Phase 13F)

- **Status:** **Accepted — 13F-impl-1 and 13F-impl-2 scope** (2026-12-31, owner; PD-45 for impl-1; PD-46 amendment + impl-2 commission for impl-2). Impl-2's source substitution is recorded in PD-46 amendment: swash 0.2.11 is pinned to a GitHub codeload snapshot of upstream `dfrg/swash` at commit `4c467b703f42968ff7a5297c288a5fcba7a95e37` (no tags beyond v0.2.6 upstream; crates.io/Codeberg unreachable from the build environment) — exact provenance in `vendor/DESKTOP_TEXT.md`. If/when a crates.io-capable environment exists, verify the pinned commit against the published swash 0.2.11 or record the divergence (PD-46 amendment, revisit criterion). The subset rule, fail-closed placeholder, sha256 startup face gate, no-substitution rule and F3 default-placeholder posture are the binding contract for impl-2. No text claim of any kind existed at impl-1; impl-2 claims only what its CI smoke observes.
- **Date:** 2026-12-31 (UTC)
- **Related:** `docs/architecture/PHASE_13_13F_DESKTOP_RENDERER_DESIGN.md` (§5); ADR-0060 (web text port — same subset and fail-closed rule); ADR-0062 (backend); ADR-0025/ADR-0028 (HarfBuzz/rustybuzz; host-draws-measured-glyphs); `docs/ui/GRAPHICS_TYPOGRAPHY.md` (TXT-R-01/03/05/08); ADR-0058/0061/0062; PD-38
- **Resolves (proposed):** which bytes rasterize the engine-shaped glyphs on Linux desktop, and what is claimed about the result
- **Does not resolve:** an Arabic/BiDi/complex-script desktop UI (still fail-closed), emoji/CJK (OQ-TXT-03 unchanged), AT-SPI announcements (non-claim), system-font mode of any kind, hyphenation, any `metrics_id` change

## Context

- The engine shapes with vendored rustybuzz 0.20.1 (ADR-0028) over 10 bundled OFL faces (`vendor/fonts/noto/`, ≈796 KB, `include_bytes!`, fallback order fixed, sha256-bound metrics identity `nexa-hb/1:…`; web artifact ships the same bytes). `ShapedText` carries integer LU positions, per-run visual order, `Glyph{id, x, y, cluster}`. **Nothing re-shapes.**
- Web draws via Canvas `fillText` (per-cluster). Android draws via `Canvas.drawGlyphs` (API 31+). Desktop/Linux has neither; it needs a coverage rasterizer that reads the **same bytes** and the **same glyph IDs** the engine used, at the same integer pen positions.
- The web port admitted a closed Latin/Greek/Cyrillic LTR subset and failed closed to a labelled placeholder otherwise (ADR-0060). Keeping the identical admission rule on desktop maximizes honesty-reuse: one classifier, one diagnostic vocabulary, one placeholder contract.

## Decision (Proposed)

1. **Rasterizer: `swash 0.2.11` (pinned; Apache-2.0 OR MIT; dfrg) — accepted (PD-46 amendment: GitHub snapshot at commit `4c467b703f42968ff7a5297c288a5fcba7a95e37`, not a tag; tags stop at v0.2.6 upstream).** swash parses the bundled TTF bytes (same `ttf_parser`-era data the engine already vendors), rasterizes glyph outlines to 8-bit coverage bitmaps at the requested ppem, and applies no shaping of its own when used outline-only at absolute positions. swash consumes the **same `include_bytes!` face at the same face index** the engine measured with — zero substitution, byte-identical inputs.
2. **Drawing rule (identical integer math to web/Android):** pen starts at `(frame_x + line_run_x, line_origin_y + run_baseline_y + glyph.y)`; each glyph bitmap is blitted with the run's paint color at integer offsets; advances/positions are never re-derived (TXT-R-03). Subpixel pen positioning is **not** used in v0.1 (integer LU ⇒ integer px after density floor, identical conversion rule).
3. **Subset admission (unchanged from ADR-0060):** Latin, Greek, Cyrillic letters; ASCII digits/punctuation; U+0020, U+2018/2019/201C/201D, U+2013/2014, U+2026; `base_dir == Ltr`; every glyph's cluster maps to a contiguous nonempty codepoint slice; face index ∈ bundled stack. Any failure ⇒ the node renders the labelled `TextPlaceholder` command path with a diagnostic reason (`desktop-unsupported-script`), counted and surfaced; the frame otherwise proceeds (a text node is not frame-fatal).
4. **Complex scripts (Arabic/Naskh, Hebrew, Devanagari, Thai):** fail closed to the placeholder in v0.1 — **except** the admission is a *policy*, so if the owner prefers to admit the bundled Naskh/Thai faces at v0.1 (they are shaper-supported, unlike on web), that is F3's explicit sub-decision; this ADR records the default as placeholder and the alternative as a one-line classifier change at impl-2. RTL BiDi display remains **not admitted** v0.1 (no BiDi UI), regardless.
5. **Face identity gate:** on startup, parse each bundled face; sha256 mismatch vs the committed `vendor/fonts/noto` record ⇒ refuse to start (10.5i posture; same as web's Web Crypto face verification failing the frame).
6. **Font fallback:** none. No `fontconfig`, no system faces, no substitution, ever. A `missing-face` condition is a startup error, not a per-node fallback.
7. **A11y projection:** Linux AT-SPI/ATK/at-spi2-core is **documented non-claim v0.1** — see design §11. (Reason: headless CI cannot run a11y tooling meaningfully; GTK/ATK bindings would add an unsafe FFI surface; honesty requires the limitation be stated, not approximated.) Keyboard operability *within* the app (focus order, activation, visible indicator) is in scope and claimed only as far as the smoke tests observe it.
8. **Non-claims (explicit):** no pixel parity vs Android/web; no text-rasterization parity (swash ≠ Canvas ≠ `drawGlyphs` coverage); no hinting/autohinted quality bar claim (swash default outline scaling; hinting posture recorded at impl-2; the `metrics_id` is unchanged because shaping is unchanged); no kerning changes; ligature admission identical to ADR-0060 (cluster-whole draw is not applicable here — swash draws glyph IDs, so OpenType ligatures are *trivially correct* for the admitted subset: the shaper already produced the ligature glyph).
9. **`metrics_id`:** unchanged. No `ShapedText` or serialization change; the §6.5 additive glyph payload (13D-impl-1) is reused as-is if the artifact path is ever used; the in-process path reads engine memory directly.
10. **Frozen allowlist: NONE.** Runtime-layer text port only. **Unsafe: Δ0.**

## Alternatives considered

(A) **System FreeType via FFI (+ fontconfig for hinting)** — rejected: unsafe FFI + host-dependence (substitution risk — the bundled-bytes rule exists to prevent exactly this), C headers in CI; no measurement benefit (measurement stays in rustybuzz).
(B) **ab_glyph (0.2.x) for coverage only** — acceptable substitute for swash at impl-2 if swash's coverage posture disappoints (same PD-7 shape: one crate, MIT/Apache). Ranked below swash because swash reuses skrifa/ttf-parser-lineage shaping-adjacent code paths and is the established pairing with rustybuzz ecosystems; ab_glyph lacks sbix/color and is coverage-only (which is all we need). Kept warm, not chosen.
(C) **fontdue** — smaller; CFF-only-ish coverage quirks historically; vector semantics weaker for CFF-flavored faces; not preferred for OFL Noto (TrueType outlines) but not disqualifying.
(D) **tiny-skia text paths** — rejected in ADR-0062 (not a text rasterizer).
(E) **Placeholder-everything (zero-dep Option B, ADR-0062 Alternative F)** — legitimate, honest, reversible; Latin UI unreadable; only if owner declines all crate proposals.
(F) **Ship glyph atlases pre-rendered at design time** — rejected: explosion of ppem variants; defeats dynamic sizing/density; no.

## Revisit criteria

- **F3** admits the complex-script faces on desktop (then classifier extension + RTL BiDi presentation decision, own ADR).
- Coverage/rasterization quality observed broken on a target (then (B) re-evaluates, or hinting ADR).
- Emoji/CJK commission (OQ-TXT-03 reopen — new ADR; explicitly out).
- A11y commission (own ADR + at-spi2 integration; re-opens the §11 non-claim).
- Any `metrics_id` input change (ADR-0025/0028 scope — Phase-09-scale review).

## Consequences

- Latin/Greek/Cyrillic desktop UI text renders with the engine's exact glyph choices at engine-exact integer positions, from byte-identical faces, with zero substitution; everything else is a visibly-labelled placeholder (parity of *behavior*, not of pixels, with web).
- The same `vendor/fonts/noto` commit bytes the web artifact ships and the on-device Android stack shapes from are the rasterization source — one face corpus, three hosts.
- No system font dependency; the binary is self-contained for text.
- Linux desktop stays honest: no font substitution, no a11y claim, no BiDi UI, no complex-script claim.

## Frozen allowlist

**NONE.** `runtime/nexa-ui-desktop`-class crate + tests + CI smoke at impl time.
