# Phase 13F — 13F-impl-2 Implementation Report (swash text slice: vendored GitHub closure, closed Latin/Greek/Cyrillic subset, sha256 startup face gate)

**Date:** 2026-12-31 (UTC)
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Base:** `15229c38d3ce5d92ba54fc4c66881ee801135687` · **Head at report time:** `89a9564` (this report: docs-only commit on top)
**Commission:** PHASE 13 — 13F-impl-2 (continue): vendor swash 0.2.11 + closure crates via GitHub (**Option a, strict provenance** — owner decision 2026-12-31; (b) crates.io hold rejected — codeload reachable; (c) placeholder-only rejected — ADR-0063 scope; (d) regress to swash v0.2.6 rejected — tags stop there and it moves backward).
**Status:** **PASSED_WITH_DOCUMENTED_LIMITATIONS** — every scoped item landed; CI observed green at `89a9564` (both Nexa CI event runs and both Release Gates runs, plus Android 9G; `13F desktop (headless X11 smoke) — xvfb-run` success in both Nexa CI runs). Limitations in §9 — the material ones: **no pixel/text-rasterization parity claim** and **complex scripts remain labelled placeholders** (F3 default). 13F is **not closed**; 13F-impl-3/4 remain; PR #49 owner-only.

## 2. Primary status (honest, Contract §15)

13F-impl-2 delivered: (1) the docs-first PD-46 + ADR-0063 amendments (`36d734e`); (2) the **vendored swash 0.2.11 text stack** with strict per-crate provenance — 19 new path entries, zero crates.io, `Cargo.lock` additive path-only (+149 lines, **zero** `source =`) (`b89fdc4`); (3) the **ADR-0063 text pipeline** in `runtime/nexa-desktop`: closed Latin/Greek/Cyrillic LTR subset rasterized with vendored swash (outline coverage, `.hint(false)`, integer pen positions, no re-shaping, no substitution), fail-closed labelled placeholder + `desktop-unsupported-script` counter for everything else (frame proceeds), sha256 **startup face gate** (drift ⇒ startup refusal), metrics-id equality and structural-failure frame refusals (`89a9564`). The committed golden was **regenerated with an explicit reviewed act** (§7). Claims are limited to what CI observed (PD-38).

## 1. Baselines (re-verified at `89a9564`)

| Suite | Result |
|---|---|
| `cargo test --locked -p nexa-desktop --lib --tests` (local 1.97.0; also CI 13F buffer gate) | **21 passed / 0 failed** (impl-1: 14) |
| `cargo clippy --offline -p nexa-desktop --all-targets -- -D warnings` (local 1.97.0) | **exit 0** |
| fmt scoped gate (first-party, non-frozen, non-vendored crates; CI policy) | **exit 0** (bare `cargo fmt --all` failure pre-exists at HEAD — `vendor/libc/Cargo.toml [workspace] members`; CI uses the scoped gate; recorded, not introduced here) |
| Doctests | not executed locally (1.97.0 wheel ships no rustdoc — documented); CI green |
| `python3 tools/security/unsafe_inventory.py --check` | **106 sites / 39 crates — OK** (`vendor/` not a scanned root; `nexa-desktop`: 0 sites, Δ0) |
| `python3 tools/verify/framebuffer_check.py <dump>` | **golden match** (new golden, 320×480 RGBA8, 614,400 bytes) |
| Frozen stages vs base (`compiler/nexa-parser|nexa-sema|nexa-hir`) | **0 files** (filtered diff `15229c3..HEAD`) |
| `Cargo.lock` vs `6498ddf` (13F-impl-1 head) | **+149 lines, all additive path entries; zero `source =` lines added** (PD-7 holds); slice commit `89a9564` touched no lock entry |
| Leg A (`node --test`) | exercised by CI (13D legs green at `89a9564`); no desktop-specific delta |
| Fixtures (`tests/web/fixtures/`) | untouched |
| Toolchains | local 1.97.0 PyPI wheel (with rustfmt/clippy); CI 1.100.1 (OQ-1, 13F job) + 1.97.0 MSRV |

## 3. Owner decision & docs-first (commit `36d734e`)

- **PD-46 amendment (append-only):** source substitution (crates.io/Codeberg → GitHub `codeload.github.com`; reachable per `docs/tooling/SANDBOX_RUST_SETUP.md`); mandatory provenance per vendored crate (source URL, commit SHA **or** tag — never a floating branch, download date, sha256 of downloaded tarball, sha256 of vendored tree, SPDX); **revisit criterion** (if/when crates.io becomes reachable, verify the pinned swash commit against the crates.io-published `swash 0.2.11` — or record the divergence in `docs/release/PHASE_13_DECISIONS.md`); crates.io remains the intended pin posture for a future re-vendor. ADR-0063 impl-2 acceptance note recorded (tags stop at v0.2.6 upstream; swash 0.2.11 is a commit-SHA pin, not a tag). Resonances recorded: the option-(a) rationale, and that the substitute posture is environmental (recorded 2026-12-31), not a preference change.
- Frozen stages untouched; PD-7/PD-9/PD-17/PD-25/PD-31 untouched; RC tag `v0.1.0-rc.1` unmoved; PR #49 untouched.

## 4. Reachability matrix BEFORE vendoring (2026-12-31, `codeload.github.com`, curl `--retry`; full tarball GET per URL)

| Crate (path target) | Upstream repo / ref | HTTP | Tarball sha256 (2026-12-31) |
|---|---|---|---|
| swash 0.2.11 | `dfrg/swash` @ commit `4c467b70` (`main` tip at pin; no tags beyond v0.2.6) | 200 | `68c5c3d4…` |
| zeno 0.3.3 | `dfrg/zeno` @ commit `334a74a7` | 200 | `f12a6d2d…` |
| yazi 0.2.2 | `dfrg/yazi` @ commit `e5af2b62` | 200 | `d73fd89c…` |
| skrifa 0.50.0 / read-fonts 0.47.0 / font-types 0.12.7 | `googlefonts/fontations` tag `skrifa-v0.50.0` → commit `73fab693` | 200 | `e5b3ded2…` |
| yoke 0.8.4 / yoke-derive 0.8.4 / zerofrom 0.1.8 / zerofrom-derive 0.1.8 | `unicode-org/icu4x` @ commit `6628de5c…` | 200 | `21652432…` |
| stable_deref_trait 1.2.0 | `Storyyeller/stable_deref_trait` tag `1.2.0` → commit `66f9d8a1` | 200 | `b33b27cf…` |
| synstructure 0.14.0 | `mystor/synstructure` @ commit `30cfafe3` (no tags upstream) | 200 | `23e715ce…` |
| proc-macro2 1.0.113 | `dtolnay/proc-macro2` tag `1.0.113` | 200 | `7cde755e…` |
| quote 1.0.47 | `dtolnay/quote` tag `1.0.47` | 200 | `1802670f…` |
| syn 3.0.14 | `dtolnay/syn` tag `3.0.14` | 200 | `d66a9126…` |
| syn 2.0.119 | `dtolnay/syn` tag `2.0.119` | 200 | `78ca3ac0…` |
| foldhash 0.2.0 | `orlp/foldhash` tag `v0.2.0` | 200 | `99de2b5c…` |
| once_cell 1.21.4 | `matklad/once_cell` tag `v1.21.4` | 200 | `1e95519b…` |
| bytemuck 1.23.2 (derive member; same tarball as 9E vendor) | `Lokathor/bytemuck` tag `v1.23.2` | 200 | `b7304333…` (**byte-identical to the 9E record** — gzip byte-stability cross-check passed for this repo) |

**Every required crate was reachable; no a-partial/c-partial decision was needed and none was taken.** The full reachability result is environmental (as of 2026-12-31) and is recorded in `vendor/DESKTOP_TEXT.md`; crates.io/Codeberg remain unreachable (TLS EOF) and were used nowhere. codeload gzip is **not byte-stable** in general (a re-download of the identical swash snapshot hashed differently the same day), so identity is pinned by commit SHA/tag + **vendored-tree digest**; tarball sha256 is recorded with its download date and is informational.

## 5. Vendoring (commit `b89fdc4`, 667 files)

- Full provenance (source URL, pin, tags/commits, download date, tarball sha256, **vendored-tree digest** method `LC_ALL=C find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum`, SPDX license per crate): `vendor/DESKTOP_TEXT.md`.
- **Assembly-only** (no behavioral/source changes): registry→path wiring; `[dev-dependencies]`/benches/examples/fuzz/nested `[workspace]`s/`[lints]`/`[profile.release]` dropped; workspace-inherited keys resolved (icu4x `Unicode-3.0`, fontations `MIT OR Apache-2.0`, `rust-version 1.85`); `serde`/`parking_lot`/`portable-atomic`/`critical-section`/`atomic-polyfill` deliberately **not** carried (Linux path unused); two `syn` copies (3.0.14 for icu4x line, 2.0.119 for bytemuck_derive); `vendor/text-shaper/bytemuck/derive/` added — assembly completion of the 9E bytemuck vendor (upstream's derive member), verbatim from the same `v1.23.2` tarball; read-fonts/skrifa `generated/` tables carried verbatim (`include!()` targets; missing them is a build break, observed and fixed — not patched around).
- All permissive licenses; no copyleft (Unicode-3.0, Zlib accepted by owner 2026-12-31, recorded in PD-46 amendment).
- **Cargo.lock:** +149 lines, all workspace **path** entries; **zero** `source =` lines; PD-7 intact. `cargo check --offline -p nexa-desktop` resolves the closure with zero network; `cargo tree --offline` reproduces exactly this set plus the pre-existing 9E/x11 trees.
- **Vendored-dep unsafe accounting:** existing precedent **confirmed** — `tools/security/unsafe_inventory.py` `SOURCE_ROOTS = ("compiler", "runtime", "backend", "tools")` excludes `vendor/`; vendored closure not counted; **106/39 held, Δ0** (raw-count reference only, in `vendor/DESKTOP_TEXT.md`; authoritative cap unchanged).

## 6. Implementation slice (commit `89a9564`)

**Architecture (ADR-0063 verbatim):** engine measures (rustybuzz, unchanged) → desktop draws the **same engine-shaped glyph runs** (`ShapedText`/`GlyphRun`/`Glyph`) from the **same bundled faces at the same indices** via vendored swash; **nothing re-measures, nothing re-shapes, nothing substitutes**; integer LU positions converted with the engine's `lu_to_px` (`div_euclid` floor at density); baseline = `device_y + lu_to_px(line.baseline_y)`; glyph pen = baseline + `lu_to_px(glyph.y)`; mask origin BottomLeft ⇒ `dst = (pen_x + placement.left, pen_y − placement.top)`; per-pixel coverage composited through the painter's integer source-over path with clip and permille opacity. `metrics_id` is **unchanged**; `ShapedText`/Layout IR/Scene/DisplayList v1+v2 **unchanged** — zero edits to `nexa-ui`, frozen stages, serialization, registry allowlist **NONE**.

**Subset admission (ADR-0060/0063 common rule), enforced before any pixel is written:** `shaped.base_dir == Ltr`; every run's script ∈ {`Latn`,`Grek`,`Cyrl`} and level == 0; every codepoint in the run span inside the closed set (printable ASCII, Latin-1/Ext-A/Ext-B letters, Greek, Cyrillic+Cyrillic Supplement, and `U+2013 2014 2018 2019 201C 201D 2026`); glyph cluster slices contiguous and **non-empty**, clusters non-decreasing. Any policy failure ⇒ **visible labelled placeholder + `desktop-unsupported-script` diagnostic; frame proceeds** (RND-INV-11). Structural failures — `metrics_id` mismatch vs the list viewport, run span out of bounds/invalid UTF-8, cluster out of order, face index outside the bundled stack, rasterization failure, mask payload drift — **refuse the frame** (`PaintError`), nothing presented. Empty canonical shape (`""` shaped to 0 lines) draws nothing, never a placeholder.

**Startup face gate (ADR-0063 §5):** `assert_faces_match_committed_record` compares each of the ten loaded faces' SHA-256 against the committed `vendor/fonts/noto` record (`EXPECTED_FACE_SHA256`, verbatim from `vendor/fonts/README.md`, spot-pinned by test); any drift ⇒ `FaceGateError` ⇒ **the process refuses to start**. The gate runs on every fixture/verify startup. A parse failure of a committed face is likewise a startup error (pre-existing `FontStack::bundled` behavior, now gated on digests too). **No font substitution, ever; missing face = startup error, never a per-node fallback.**

**Fixture & marker:** the verify scene is unchanged (title / Button(focused) / two labels / TextField slot); `Item 2 שלום` is retained and now exercises the fail-closed placeholder path on purpose. Marker:

```
NEXA_DESKTOP_OK nodes=6 dl_cmds=7 text_cmds=4 placeholders=2 focus_cmds=1 sema_diags=0
```
(impl-1: `placeholders=5`; 3 Latin texts now paint real ink, Hebrew label + TextField slot remain visible placeholders.)

**Hinting posture:** swash with `.hint(false)` — no grid-fitting, no hinting-program execution, default outline scaling. Recorded per ADR-0063 §8; the `metrics_id` is unaffected (shaping unchanged). No hinting/autohinting quality bar is claimed.

**Leg-A equivalent:** the host-independent suite (`tests/painter.rs`) carries everything CI can observe without an X server; the window leg is X11 under Xvfb (never faked locally).

## 7. Golden regeneration (explicit reviewed act; PD-47) — never silent

The impl-1 golden (`fnv1a64 f7b5955a3a8c61bd`) pinned a placeholder-only frame; real glyph ink invalidates it by definition. Regeneration was done as one reviewed edit inside `89a9564`, not smeared across commits:

- New golden `tests/framebuffer_golden.v1.json`: `fnv1a64 c23f0e9c79cdf1ee` · `sha256 89d5281cff1c130c643383bc07483d156e726a26ce5c817942751f22d84fe03a` · 320×480 RGBA8, 614,400 bytes · expected diagnostics `["desktop-unsupported-script", "desktop-native-leaf-placeholder"]` · `scope_note` rewritten (pins this build on this runner; **not** a parity, correctness, or text-rasterization claim of any kind; regeneration is an explicitly reviewed act).
- New frame carries real ink (~395 near-black pixels at this pin) plus one out-of-subset placeholder field and one native-leaf placeholder field (~7264 magenta-dominant pixels).
- Determinism re-verified byte-for-byte: two consecutive `--dump-framebuffer` runs produce identical bytes.
- **Mutation probe re-run after regeneration:** `PLACEHOLDER_FILL.a` `0x80 → 0x81` ⇒ `fixture_matches_committed_golden` **FAILED** with `golden FNV-1a drift (PD-47)` (as required); constant restored; full suite green again; `framebuffer_check.py` → `golden match`.

## 8. Verification evidence (this head, local)

- `cargo test --locked -p nexa-desktop --lib --tests` — **21 passed / 0 failed** (14 → 21; no test weakened or deleted; impl-1's golden mutation-probe protocol carried forward).
- `cargo clippy --offline -p nexa-desktop --all-targets -- -D warnings` — exit 0.
- `cargo tree --offline -p nexa-desktop` — closure resolves to `vendor/**` path deps (incl. `bytemuck_derive → ../syn-2`); zero crates.io.
- `python3 tools/security/unsafe_inventory.py --check` — **106 sites / 39 crates, all classified** (Δ0).
- Two fresh `--dump-framebuffer` runs — byte-identical.
- Frozen-stage filtered diff `15229c3..HEAD` — **0 files**.
- CI — see §11 (observed, not asserted).

New tests (+7): face gate accepts committed record; face gate refuses a drifted face (`FaceGateError::Drift` naming index/slot); Latin text paints visible ink; out-of-subset text paints labelled placeholder + `desktop-unsupported-script` and frame proceeds; `metrics_id` mismatch refuses frame; face index 250 refuses frame; canonical empty shape draws nothing.

## 9. Limitations (honest)

- **No pixel parity and no text-rasterization parity** vs Android/web/any host (ADR-0063 §8) — ink coverage differs by rasterizer; only pen positions agree by construction. The golden pins this build on the CI host only.
- **Subset is closed:** Latin (+Latin-1)/Greek/Cyrillic LTR only. Arabic, Hebrew, Devanagari, Thai (bundled faces and all) remain placeholders (F3 default), as do emoji and CJK (OQ-TXT-03), RTL/BiDi paragraphs and level ≥ 1 runs. The fixture's `Item 2 שלום` is permanent evidence of this posture.
- **Face gate pins committed bytes against the committed record** (`vendor/fonts/README.md`), not chain-of-custody vs upstream Noto.
- **No hinting** (`.hint(false)`); no grid-fit; no subpixel/gamma claim (GFX-R-07 line).
- **No AT-SPI/ATK projection** (owner-ratified F6); no keyboard/pointer dispatch yet (impl-3); resize relayout beyond the existing engine path untouched; MIT-SHM deferred (PD-45 item 3); Wayland absent; macOS/Windows `planned`-only; no packaging; no release claim; **13H deferred; 13E blocked; OQ-UI-20 / OQ-INV-01 deferred; 13C impl-3/4 deferred; PR #49 owner-only; RC tag unmoved.**
- **gethostname in-tree shim** from impl-1 unchanged (`vendor/DESKTOP_X11.md` deviation; revisit criterion stands).
- **`swfb_check.py` (design-session feasibility probe at `/tmp`, never committed) is superseded by the committed `tools/verify/framebuffer_check.py`** — same FNV-1a/64 + sha256 contract, CI-authoritative; recorded so the criterion wording's name resolves correctly.
- The reachability matrix is an **environment observation (2026-12-31)**; a future re-vendor must re-run it and must consult the revisit criterion (§3).

## 10. Scope conformance (F1–F14 → PD-45/46/47; ADR-0063; commission criteria)

| Commission criterion | Disposition |
|---|---|
| (i) PD-46 amendment + ADR-0063 amendment + design §5.13F-impl-2 normative, docs-first; ambiguity ⇒ STOP | **MET** — `36d734e` (PD-46 amendment; ADR-0063 impl-2 acceptance) lands before any code; no ambiguity encountered |
| (ii) All closure crates vendored, strict provenance (URL, SHA/tag, date, tarball sha256, tree sha256/digest, SPDX) | **MET** — `vendor/DESKTOP_TEXT.md`, per-crate table §4–§5 |
| (iii) Reachability check BEFORE vendoring; matrix reported; explicit a/c-partial if needed | **MET** — §4 matrix; all reachable; none downgraded |
| (iv) Vendored-dep unsafe counting follows precedent (verify; else STOP) | **MET** — precedent verified (`unsafe_inventory.py` roots); 106/39 Δ0 |
| (v) swash 0.2.11 pinned to commit SHA (not tag); revisit criterion recorded | **MET** — `4c467b70…` in `vendor/DESKTOP_TEXT.md` + PD-46 amendment revisit line |
| (vi) Text: Latin/Greek/Cyrillic subset; sha256 startup face gate; fail-closed placeholder + `desktop-unsupported-script`; no substitution; no re-shaping; `metrics_id` unchanged | **MET** — §6; gate refuses startup on drift; Hebrew label stays placeholder; `metrics_id`/`ShapedText` serialize identically (`nexa-ui` diff = 0) |
| (vii) Reuse 9E ShapedText / 9C Layout IR / 9D Scene+DisplayList v1+v2 | **MET** — zero engine edits; `emit_display_list`/`layout_committed` consumed as-is |
| (viii) Deterministic buffer verification FNV-1a + golden mutation probe per impl-1 §5 | **MET** — §7 (regenerated golden + re-run mutation probe; `framebuffer_check.py`) |
| (ix) Leg-A structural verification | **MET** — host-independent suite (21 tests); CI 13D Leg-A legs green at head |
| (x) Unsafe cap 106/39 held (Δ0 expected) | **MET** (Δ0) |
| (xi) CI 13F desktop/xvfb-run observed green (or honest BLOCKED-resource) | **MET** — §11 |
| (xii) Tests before→after reconciliation | **MET** — 14 → 21 (+7, none deleted/weakened) |
| (xiii) Report written | **MET** — this file |
| (xiv) One commit per step; push if reachable; never force-push; zero commits = BLOCKED; stop after report; no 13F-impl-3; frozen stages zero touches; no new external deps beyond the closure; no crates.io; PD-7 | **MET** — `36d734e` → `b89fdc4` → `89a9564` → this report commit; all pushed `origin arena/7debe82d-nexa`; tag unmoved; PR #49 untouched |

## 11. CI evidence at `89a9564` (observed, not asserted)

- **Nexa CI (PR, `52963701564`) — every job success**, incl. **`13F desktop (headless X11 smoke) — xvfb-run` success** (job `163982511739`, golden re-check after window leg), **MSRV 1.97.0 success** (`163982511485`), **OQ-1 1.100.1 success** (`163982511377`); PR checks: all pass.
- **Nexa CI (push, `52963695055`) — every job success**, incl. 13F desktop leg.
- **Nexa Release Gates (PR, `52963701493`) — success** (Reproducibility, SBOM, Sanitizers, Supply chain, Workflow hygiene). **Nexa Release Gates (push, `52963695043`) — success.**
- **Android 9G Integration (`52963701478`) — success** (all four API legs + builds).
- Vendoring-commit runs at `b89fdc4` (`52962508845`, `52962514124` / `52962508792`, `52962514116`, `52962514143`) were likewise all **success**, 13F desktop leg included.
- Note: the CI job *conclusion* is observed via the GitHub API; the job log download was refused by the sandbox network (EOF from `results-receiver.actions.githubusercontent.com`), so per-line marker output is **not** quoted from CI here — the marker line quoted in §6 is from the identical local invocation.
- Previous known-good head `6498ddf` had Nexa CI 3/3 green; `b89fdc4` and `89a9564` extend the 13F-leg streak (green at every observed head since `cb9a548`-era).

## 12. Open items handed to the owner

- PR #49 merge decision (owner-only); `v0.1.0-rc.1` tag unmoved.
- Revisit criterion execution when a crates.io-capable environment exists (verify swash/zeno/yazi pins against published artifacts; record divergence otherwise).
- 13F-impl-3 commission (input path) and 13F-impl-4 (DESKTOP_RENDERER.md, `planned` others) — **not started, by design**.
- F3 sub-decision (admit bundled complex-script faces on desktop) remains a recorded option, deliberately unexercised.
- Supply-chain / SBOM legs remain informational-only, never a release gate flip.

## 13. Sources

`docs/release/PHASE_13_DECISIONS.md` (PD-45/46/47 + amendment), `docs/decisions/ADR-0063-linux-text-pipeline.md` (impl-2 acceptance), `docs/architecture/PHASE_13_13F_DESKTOP_RENDERER_DESIGN.md` §5/§6, `vendor/DESKTOP_TEXT.md`, `vendor/DESKTOP_X11.md`, `vendor/fonts/README.md`, `vendor/text-shaper/README.md`, `docs/tooling/SANDBOX_RUST_SETUP.md`, `reports/PHASE_13_13F_IMPL_1_REPORT.md`, `tools/verify/framebuffer_check.py`, `.github/workflows/ci.yml` (13F desktop job), CI runs enumerated in §11.
