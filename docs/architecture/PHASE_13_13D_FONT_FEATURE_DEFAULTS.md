# Phase 13D — Web text port: font-feature defaults record (13D-impl-2)

**Status:** Normative for the 13D web text port (v0.1). Obligation: design §15.1 item 1 and the ADR-0060/PD-37 contract ("font-feature defaults documentation obligation in 13D-impl-2"). Companion to `docs/architecture/PHASE_13_13D_WEB_RENDERER_DESIGN.md` and ADR-0060; it documents, does not change, the shaping identity.

The web painter never re-shapes: it draws the engine's per-cluster codepoint strings with `fillText` (ADR-0060 drawing rule). The browser then shapes each cluster string with **its own** OpenType defaults. For the supported subset (Latin/Greek/Cyrillic, `ltr`, bidi level 0) those defaults are expected to coincide with the engine's, because cluster-local shaping of those scripts is context-free for the default feature set. This record pins exactly what "default" means on the engine side, so drift can be recognised as drift — never absorbed silently (design §15.1: any drift discovered ⇒ the affected run class moves to the placeholder, fail-closed).

## 1. Identity strings (what `metrics_id` actually covers)

The §10.1 canonical bytes hash, among other inputs (see `runtime/nexa-ui/src/text/typography.rs`, `metrics_id`):

| canonical line | value |
|---|---|
| `shaper=` | `rustybuzz/0.20.1` (vendored, see below) |
| `delivery=` | `adr-0028-vendored-path` |
| `features=` | `rustybuzz-defaults` |

Changing the shaper, its delivery variant, or its feature configuration changes `metrics_id` — by design (TXT-R-05); the web goldens shift with it and must be regenerated in the same change. No user-supplied OpenType features exist anywhere in v0.1; the `features` identity line is the honest whole of the web-port feature contract.

## 2. Source of truth (vendored shaper)

`vendor/text-shaper/rustybuzz/src/hb/ot_shape.rs` — `hb_ot_shape_planner_t::collect_features` (and the surrounding planner), byte-exact at this commit; line numbers drift, the tags do not. Direction `Ltr` (the only admitted direction) is horizontal. The default OpenType feature set for an admitted run is:

| Tag(s) | Map flag (as written in source) | Engaged by default |
|---|---|---|
| `abvm` | `F_GLOBAL` | yes — baseline-origin adjustment marks |
| `blwm` | `F_GLOBAL` | yes — baseline-origin adjustment marks (below) |
| `ccmp` | `F_GLOBAL` | yes — glyph composition/decomposition |
| `locl` | `F_GLOBAL` | yes — localised forms |
| `mark` | `F_GLOBAL_MANUAL_JOINERS` | yes — mark attachment |
| `mkmk` | `F_GLOBAL_MANUAL_JOINERS` | yes — mark-to-mark attachment |
| `rlig` | `F_GLOBAL` | yes — required ligatures |
| `calt` | `F_GLOBAL` | yes — contextual alternates |
| `clig` | `F_GLOBAL` | yes — contextual ligatures |
| `curs` | `F_GLOBAL` | yes — cursive attachment (inert for Latin/Grek/Cyrl; present in the map) |
| `dist` | `F_GLOBAL` | yes — cursive/indic distance (inert for the subset; present in the map) |
| `kern` | `F_GLOBAL_HAS_FALLBACK` | yes — kerning (with fallback handling) |
| `liga` | `F_GLOBAL` | yes — standard ligatures (e.g. `ffi`) |
| `rclt` | `F_GLOBAL` | yes — required contextual alternates |
| `rvrn` | enabled unconditionally (`F_NONE`) | yes — required variation alternates |
| `ltra`, `ltrm` | `enable_feature` for `Ltr` direction | yes (Ltr runs) — LTR alternates/forms; the RTL twins (`rtla`/`rtlm`) are not enabled for Ltr runs |
| `trak` | `F_HAS_FALLBACK` (dummy) | mapped to allow disabling AAT `trak` |
| `frac`, `numr`, `dnom` | added, non-global | mapped but not globally enabled; engaged only through the planner's fraction handling |
| `rand` | `F_RANDOM`, value = max | AAT-only randomisation (not engaged by the OpenType path for the subset) |
| `Harf` / `HARF`, `Buzz` / `BUZZ` | enabled unconditionally | HarfBuzz-internal dummy tags (required/discretionary) |

The `mark`/`mkmk` manual-joiner flag means the feature is global but joiner handling is manual; it does not change which runs are admitted.

Explicitly **not** engaged for the admitted subset: the complex-script shapers (`ot_shaper_arabic.rs`, `ot_shaper_hebrew.rs`, `ot_shaper_indic.rs`, `ot_shaper_hangul.rs`, …) are selected per script and apply only to `Arab`/`Hebr`/Indic/Hangul runs — all outside the v0.1 supported set and rendered as placeholders by the painter (rejection fixtures 9–11). Discretionary ligature/alternate features beyond the above (`salt`, `ssXX`, `cvXX`, `tnum`/`pnum`/`onum`, …) are **not** in the default map; they never engage.

## 3. Browser side of the contract

The painter registers the artifact's bundled faces via `FontFace` (bytes from the artifact, byte-verified with Web Crypto against the manifest SHA-256 before any paint — ADR-0060 amendment clause 1) and draws each admitted cluster string at engine-computed LU÷64 positions. The browser shapes each cluster with whatever its OpenType engine considers default. For Latin/Greek/Cyrillic cluster strings the expectation (design §15.1 item 1) is exact coincidence with the table above — cluster-local shaping with default features is context-free in these scripts.

Residual risk is documented, not discharged:

- platform OpenType default drift (e.g. a browser enabling a discretionary feature by default) would silently change glyph choice inside an admitted cluster;
- no web-pixel parity is claimed anywhere in v0.1 (PD-38: font rasterization is never pixel-asserted);
- any observed drift ⇒ the affected run class moves to the placeholder (fail-closed), never silently adapted. There is no fallback face and no re-shaping in the painter; `measureText` never feeds geometry (ADR-0060 decision 5).

## 4. Change control

- Any change to the vendored shaper, its configuration, or the bundled faces changes `metrics_id` (face digests are hashed per §10.1) and therefore regenerates the committed fixtures and the T-TXT goldens in the same commit — by design (TXT-R-05).
- Adding a script or a feature requires a new ADR extending ADR-0060's closed set; this record is updated in that change or the claim is withdrawn.
- `docs/ui/WEB_RENDERER.md` (13D-impl-4) carries the user-facing subset statement; this record is the engine-side feature-defaults annex it links to.
