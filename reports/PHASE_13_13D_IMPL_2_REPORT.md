# Phase 13D — 13D-impl-2 Implementation Report (Web text port: per-cluster `fillText` over the supported subset)

**Date:** 2026-12-30 (UTC)
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Base:** `15229c38d3ce5d92ba54fc4c66881ee801135687` · **Implemented head at report time:** `59f38d5` (this report: report commit on top)
**Commission:** PHASE 13 — 13D-impl-2 (web text port, design §12 impl-2 row; ADR-0060 + its 2026-12-30 amendment; PD-37). Design + ADR-0058/0059/0060 (amendment) normative for impl-2 scope only.
**Status:** **PASSED_WITH_DOCUMENTED_LIMITATIONS** — the impl-2 scope landed and CI at `59f38d5` is fully green (see §6: both `Sanitizers (generated-C ASan/UBSan/LSan harnesses)` runs green, `13D web (pixel smoke, CI-authoritative)` green, MSRV floor and OQ-1 green). No §15 completion for 13D; 13D-impl-3/4/5 **not started** (STOP, §13). One local environment-flake anomaly recorded (§8), not smoothed over.

## 2. Primary status (honest, Contract §15)

13D-impl-2 delivered exactly its commissioned scope: the artifact-side faces manifest + `faces_license` (additive, `artifact_version` stays 1, `list_version` unchanged), the engine §6.5 additive extension (per-run absolute-UTF-8 `span`, `DrawText.size_lu`; additive only), the artifact-internal structural gates (metrics_id == viewport; `size_lu` range; ordered in-bounds spans), the capability flip (`draw_text: per-cluster-filltext-subset`), the JS per-cluster painter with the closed-subset classifier and the fail-closed placeholder, FontFace loading from artifact bytes with Web Crypto SHA-256 verification (any failure refuses the frame — 10.5i posture), the `__nxa_faces_loaded` CI observability marker, four new verify fixtures (ligature, Arabic rejection, Devanagari placeholder, BiDi rejection), the CI pixel smoke widened to scenarios 1, 2, 6, 4, 8, 9, 10, 11, and the font-feature defaults record obliged by design §15.1. Claims are limited to what CI observed at `59f38d5` (and to local runs where CI cannot reach, e.g. the JS recording-shim suite and the Rust host-side tests, both of which CI also runs). **No pixel-parity claim, no cross-browser claim, no accessibility claim, no release claim of any kind.**

## 1. Baselines (re-verified this session; before → after)

| Suite | Before (`515c6e1`, impl-1 final) | After (`59f38d5`) | Reconciliation |
|---|---|---|---|
| `cargo test --offline --workspace --locked` (1.100.1, bfd RUSTFLAGS/RUSTDOCFLAGS recipe + `CARGO_TARGET_DIR`) | **1389 passed / 0 failed** (179 groups) — re-verified by building `515c6e1` in a detached worktree (rc=0; removed after measurement) | **1396 passed / 0 failed** (179 groups) — rc=0 | **+7, exact:** `crate:nxr-web` lib 0 → 4 (new `faces.rs` unit tests), `artifact_contract` 13 → 16 (+3 new contract tests). Zero deletions, zero weakened assertions. One transient local failure recorded in §8. |
| `nexa-ui --lib` (text/shaping) | 158/0 | **158/0** | unchanged suite (span/size_lu additive) |
| feature suites (1.100.1) | reactor 84/0 · ws 134/0 · tls 89/0 · tls+ws+reactor 158/0 | same | carried unchanged: `git diff --name-only 581c964..HEAD` is empty for `nexa-tls|nexa-http|nexa-reactor|nexa-db` (verified) |
| `python3 tools/security/unsafe_inventory.py --check` | 104 sites / 38 crates OK | **104 / 38 — OK** | Δ0 (PD-39/PD-40; zero new unsafe sites; `faces.rs` is safe Rust) |
| `cargo run -p nxr-web --example dump_fixtures -- --check` | green (7 fixtures) | **green (11 fixtures)** | `committed_fixtures_are_byte_identical_to_regeneration` + `committed_fixture_set_matches_registered_scenarios` green |
| Frozen stages vs base `15229c38` (parser/sema/hir) | 0 files | **0 files** | held (`git diff --name-only` empty) |
| `Cargo.lock` | +binding impl-1 member change only | **0 lines in this slice** (`git diff 0208087..HEAD` empty) | PD-7 holds; zero new registry deps |
| Leg A (`node --test tests/web/painter.test.mjs`) | 13/13 | **24/24** | zero-dep node; committed in CI (`13D web (recording-shim)`) |
| Leg B (`runtime/nxr-web/tests/artifact_contract.rs`) | 13/13 | **16/16** | CI runs `cargo test --workspace` |
| Toolchains | unchanged | unchanged | 1.97.0 MSRV via CI; local 1.100.1 PyPI `rustc-bin` bfd recipe (no rustfmt/clippy locally — both gates iterated via CI annotations, §6); wasm32 via CI rustup |

## 3. What landed (13D-impl-2 scope, all committed)

- **Step 1 — `59821db`** (docs-only): ADR-0060 amendment — the impl-2 slice is accepted (PD-37/PD-36 posture unchanged; no new ADR; no carryover beyond this slice). Amendment pins: literal "the frame artifact ships the bundled faces" (`faces` + `faces_license` top-level fields); §6.5 payload extension (`size_lu` on the `draw_text` command, per-run `span`); the closed supported subset (Latin/Greek/Cyrillic, ltr, level 0, combining marks excluded); `metrics_id` equality at three independent gates; the four new fixtures; the Compact/Pro twin-equivalence disposition (deferred to impl-3 per ADR-0058 clause 9; nothing claimed for impl-2 — `list_version` byte-identity is asserted). `docs/release/KNOWN_LIMITATIONS.md` gained the additive impl-2 addendum.
- **Step 2 — `0208087`** (engine, non-frozen): `GlyphRun` gains `span: Range<usize>` (absolute UTF-8 bytes; used for cluster slicing); `ShapedText` carries `size_lu` internally; `write_lines_json` emits `span`; the `draw_text` command emits `size_lu` (`list_version` stays 1/2). T-TXT byte goldens updated in the same commit (additive, not weakened).
- **Step 3 — `9b5cdf3`** (nxr-web + fixtures + Leg A, committed as one atomic coupling): hand-written base64 codec; artifact envelope gains `faces` (10 entries, `{index, slot, weight, sha256, family, bytes}`; sequential indices; sha256 lowercase hex-64; weight 100..=900) and `faces_license` (OFL-1.1 text verbatim); artifact-internal structural gates (draw_text `metrics_id` == viewport `metrics_id`; `size_lu` ∈ 0..=1,000,000; per-run span ordered, in-bounds); capability flip `draw_text: per-cluster-filltext-subset`; verify fixtures **8–11** (`text-ligature` "office" Ltr; `text-arabic-rejection` RTL; `text-devanagari-placeholder`; `text-bidi-rejection` mixed Ltr/Hebrew); `ALL = [Scenario; 11]`; `dump_fixtures` regenerated all 11; 4 new `faces.rs` unit tests; 3 new `artifact_contract.rs` tests (command-only metrics tamper refused pre-painter; faces+OFL embedded; ligature cluster assertions). JS side: `painter.mjs` implements the closed-subset gate (printable ASCII, Latin-1/Ext-A/Ext-B letters, Greek, Cyrillic + U+2013/2014/2018/2019/201C/201D/2026; `ltr` only; script ∈ {Latn, Grek, Cyrl}; level 0; contiguous non-empty cluster slices) — admitted runs draw **per cluster** via `fillText` at engine-computed LU÷64 positions with the bundled face (`fontPx = size_lu/64`, `textBaseline="alphabetic"`, zero `measureText` feedback); ligature clusters draw the full cluster string; everything else renders the visible magenta placeholder + `{kind:"draw_text_placeholder", reason:"web-unsupported-script"}`. `recording_canvas.mjs` gains `font`/`textBaseline` accessors; `painter.test.mjs` rewritten to the impl-2 contract (24/24).
- **Step 4 — `ad40ce7`** (verify page + CI + docs): `faces.mjs` (new) parses the manifest, decodes bytes, **byte-verifies each face with Web Crypto `subtle.digest("SHA-256")` against the manifest digest before any paint**, registers one `FontFace` per face with `document.fonts`; any failure throws a `[faces]` diagnostic and the frame is refused — never a per-node substitution, never system fonts. `host.js` wires faces-load before paint and exports `window.__nxa_faces_loaded` for CI observability; `index.html` documents the gate; `pixel_check.mjs` asserts flat-token pixels (never glyph rasterization, PD-38), additionally asserting the magenta placeholder + diagnostic on scenarios 9/10/11, admission (no placeholder) on 1/4/8, and `faces_loaded === 10` on scenarios 1 and 4; `ci.yml` pixel-smoke step name lists the 8 scenarios (no job added/removed; pins unchanged). **`docs/architecture/PHASE_13_13D_FONT_FEATURE_DEFAULTS.md`** (new): the per-engine OpenType feature-defaults record obliged by design §15.1 item 1 / ADR-0060 (D4), pinned to the vendored rustybuzz 0.20.1 source (`COMMON_FEATURES`/`HORIZONTAL_FEATURES`/`rvrn`/`ltra`/`ltrm`/fraction mapping; `features=rustybuzz-defaults` in the §10.1 identity; complex-script shapers noted as inert here; change control via `metrics_id` regeneration in the same commit, TXT-R-05).
- **Close-outs — `be6fa5e`, `4122b7b`, `c000c1b`, `43969c8`, `59f38d5`** (CI-driven): local PyPI `rustc-bin` carries no rustfmt/clippy, so the fmt and clippy gates were iterated via CI annotations (Hygiene-2 pattern, same as impl-1). Round 1 applied `artifact_contract.rs`+`faces.rs` deltas; round 2 applied `faces.rs` deltas; round 3 applied `artifact.rs`+`fixtures.rs` deltas (one hunk in round 3 was an inverted read, corrected in round 4); round 4 (before any green CI on that hunk) reverted the `fixtures.rs` arm to the single line rustfmt actually emits; **`59f38d5` fixed the sole clippy finding** (`manual_is_multiple_of`); at `59f38d5` both gates are green (§6).

## 4. ADR amendment acceptance (docs-first)

ADR-0060 (impl-1 portion accepted 2026-12-29, owner) was amended for impl-2 in `59821db` — a docs-only commit landing **before** the code it authorizes, the impl-1 pattern. The amendment is the normative source for this slice; PD-36 (scope) and PD-37 (web text port contract) are unchanged, no new ADR was created, and no carryover beyond this slice exists. Nothing in impl-2 resolves or reopens: the DOM native-leaf overlay and event path (impl-3), the a11y projection and `docs/ui/WEB_RENDERER.md` (impl-4), closure/parity (impl-5), OQ-UI-20 (DEFERRED), OQ-INV-01 (DEFERRED/non-blocking; untouched), OQ-TXT-03 (emoji/CJK excluded), tag `v0.1.0-rc.1` (`9d9814b`, untouched), PR #49 merge (owner-only), or the recovery branch (untouched).

## 5. Contract §15 / PD posture

- **Unsafe:** Δ0. Current: **104 sites / 38 crates — `unsafe_inventory.py --check` green.** No new site; PD-3 dispositions unchanged; PD-11 (freeze), PD-14, PD-2, PD-25 preserved; PD-17/PD-19 (13B) untouched; `runtime/nxr-web` keeps its PD-43 scoped exception unchanged.
- **Frozen stages:** zero edits (parser/sema/HIR). No freeze-lift ADR needed or requested.
- **PD-7:** zero new crates.io deps; `Cargo.lock` untouched by this slice; hand-written base64 instead of a base64 crate.
- **PD-6/PD-1:** source-only; nothing published; verify page is same-origin, no network beyond same-origin wasm/fixture; no release/marketing/comparative claims anywhere.
- **Fail-before/pass-after:** the mismatch fixture work is fail-before (`draw_text_metrics_mismatch_is_refused_before_the_painter` rewrote two occurrences then landed; ligature/ Arabic/Devanagari/BiDi expectations moved with fixtures and failed before the painter admitted them — the impl-1 discipline).
- **Gates narrowed or removed:** **none.** Two CI jobs gained more assertion surface (pixel smoke + recording-shim unchanged in kind); the pixel job's step name was updated to list the 8 scenarios (command unchanged; no job added/removed; nothing runs with `continue-on-error`).

## 6. CI evidence at the implemented head `59f38d5` (observed, not asserted)

Runs at `59f38d5` (push and `pull_request` events):

| Gate | push (`52736421674` / `52736421685`) | pull_request (`52736430439` / `52736430337` / `52736430438`) |
|---|---|---|
| **Nexa CI** (Docs/Links incl. unsafe inventory; MSRV floor 1.97.0 fmt/clippy/tests; OQ-1 1.100.1 fmt/clippy/tests/doctests; 13D recording-shim; 13D wasm32 build; 13D pixel smoke; wasm probe; feature-enabled 13B; interop) | success | success |
| **Nexa Release Gates** (Sanitizers generated-C ASan/UBSan/LSan; Reproducibility; SBOM; supply chain; hygiene) | **success — Sanitizers GREEN** | **success — Sanitizers GREEN** |
| **Android 9G Integration** | n/a (not triggered for push) | success |

- **Pixel posture (honest):** the pixel gate is **CI-authoritative only** (PD-38/D3); this sandbox cannot install Playwright browsers and made no local pixel claim. CI is green at `59f38d5` for **both** events, including scenarios 9/10/11 (magenta placeholder + `web-unsupported-script` diagnostic), 1/4/8 (admission), scenario 1/4 `faces_loaded === 10`, focus-ring and clip assertions, and the transparent-outside-clip check. Font rasterization is never asserted (PD-38); nothing here supports any parity or quality claim.
- **Sanitizers:** green at `43969c8` and `59f38d5` (push and pull_request). **No recurrence of the impl-1 `515c6e1` anomaly was observed in this slice.** That anomaly class (one failing Sanitizers execution on an identical tree; passing sibling runs) stays recorded in the impl-1 report §7 as an unexplained environment flake; it was not chased here and nothing is claimed beyond "green at the observed heads".
- **fmt/clippy iteration:** four fmt close-out commits and one clippy close-out (`§3`) were required — all hunks were CI-annotation-driven; the local toolchain lacks rustfmt/clippy by construction (1.100.1 PyPI wheels). Both gates green at `59f38d5`.
- Exact runs at earlier heads: `59821db`/`0208087` were pushed with the same workflows; `ad40ce7` produced the expected fmt failures (closed out in `be6fa5e`); intermediate heads `4122b7b`/`c000c1b`/`43969c8` each isolated the next fmt hunk; `59f38d5` is the first fully green head. Intermediate red runs are recorded as process fact, not hidden.
- `gh pr view 49` reports **100** commits (API page accounting — unchanged from impl-1 report; branch-vs-`origin/main` count is 174). PR #49 is **not merged**; merge decision is the owner's.

## 7. Regression tests before → after (per suite)

| Suite | Before | After | Delta |
|---|---|---|---|
| workspace (1.100.1) | 1389/0 | **1396/0** | +7 (nxr-web lib +4; `artifact_contract` +3); zero deletions, zero weakened assertions |
| `crate:nxr-web` lib | 0/0 | **4/4** | 4 new `faces.rs` tests (base64 codec, manifest shape, OFL, tamper rejection) |
| `nxr-web` Leg B | 13/13 | **16/16** | +3 (draw_text metrics tamper refused pre-painter; faces+license embed; size_lu/span/ligature contract) |
| `nexa-ui --lib` | 158/0 | **158/0** | unchanged |
| Leg A (node --test) | 13/13 | **24/24** | +11 (ligature positions, ligature tamper refusals, arabic/devanagari/bidi placeholders, decomposed-mark placeholder, precomposed admission, faces tamper throws) |
| `unsafe_inventory.py --check` | 104/38 | **104/38** | Δ0 |
| fixtures (committed byte-identical) | 7 | **11** | +4 (ligature, arabic-rejection, devanagari-placeholder, bidi-rejection) |
| frozen stages | 0 | 0 | held |

## 8. Open anomaly (not smoothed over): one local workspace-run flake

In the first full workspace run this session, `nexa-async --test async_runtime::many_tasks_run_to_completion_on_all_workers` failed once (`left: 1, right: 0`). The suite was green on the immediately following full workspace rerun (rc=0, **1396/0**) and green in **8/8** isolated `-p nexa-async --test async_runtime` reruns; the crate is untouched by this slice (`git diff --name-only 515c6e1..HEAD -- runtime/nexa-async/` is empty). Same class as the impl-1 Sanitizers observation: an unexplained timing-sensitive environment signature, **not** chased per commission; recurrence in CI ⇒ capture exact evidence and STOP → BLOCKED. No code, test, or gate was modified in response.

## 9. Commits (this slice, base `15229c3` → `59f38d5`)

`59821db` step 1: ADR-0060 amendment (docs-only) · `0208087` step 2: engine §6.5 additive payload (span/size_lu) · `9b5cdf3` step 3: nxr-web faces/capability/fixtures + Leg A painter (atomic coupling) · `ad40ce7` step 4: verify-page faces/host + CI pixel smoke (8 scenarios) + feature-defaults record · `be6fa5e` fmt close-out round 1 · `4122b7b` fmt round 2 · `c000c1b` fmt round 3 · `43969c8` fmt round 4 (revert of an inverted round-3 read) · `59f38d5` clippy close-out (`is_multiple_of`) · *(this report)* report commit.

HARD GATE: every step commit carries its code/tests/docs together; the report lands in its own commit on top; no force-pushes; nothing rewritten.

## 10. Preserved registers / non-claims (restated)

- **Non-claims:** no release/RC claim; no parity claim (Android stays the glyph-faithful reference); no pixel-parity claim (GFX-R-07; PD-38 — font rasterization is never pixel-asserted); no cross-browser claim; no BiDi/RTL support; no complex-script web rendering (placeholders by contract); no emoji/CJK claim (OQ-TXT-03); no accessibility claim (a11y projection is impl-4); no new OQ resolution (OQ-UI-20, OQ-INV-01 DEFERRED); no security review beyond the PD-3 records; no device claim; no performance claim; `v0.1.0-rc.1` untouched; PR #49 open (merge owner-only); recovery branch untouched.
- **Known limitations:** the impl-2 addendum in `docs/release/KNOWN_LIMITATIONS.md` stands as written (subset definition; combining-mark exclusion; placeholder contract; engine-computed positions, `measureText` never feeds geometry; no cross-engine drift guarantee beyond engine-computed positions; twin-equivalence deferral to impl-3). Feature-defaults contract documented at `docs/architecture/PHASE_13_13D_FONT_FEATURE_DEFAULTS.md`.
- **Residual risks (design §15, unchanged):** browser shaping drift within the subset is fail-closed (affected run class ⇒ placeholder); artifact grows (faces embed ~0.76 MB of TTFs + OFL; informational 8 MiB budget unaffected, measured smaller); `metrics_id` churn on any face/shaper bump (by design, TXT-R-05).
- **Handoff to 13D-impl-3** (input + DOM embedding): the artifact now carries faces (loaded and byte-verified by `tools/web/verify/faces.mjs`) and the admitted text path is painted; impl-3 was **not started** and no impl-3 decision was pre-made here.

## 11. STOP

Report complete. **13D-impl-3 (and impl-4/5) not started.** No tags moved, no PRs merged, no additional scope touched. CI at `59f38d5` is green across all three workflows and both events; the two honest limitations are the local environment flake (§8) and the CI-only posture of the pixel gate (§6) — nothing here is rounded up.

## Addendum (2026-12-30, post-`e8553ab`): CI observed at the report head

At the report head `e8553ab` (report-only commit; zero code changed since `59f38d5`), the check-runs completed: **all five runs green** — Nexa CI (push `52737456869`, pull_request `52737465101`), Nexa Release Gates (push `52737456851`, pull_request `52737465139`, both including the Sanitizers harnesses), Android 9G Integration (pull_request `52737465137`). Zero failures; zero skipped beyond the by-design OQ-3 opt-in. This closes the observation loop for the report commit itself; nothing is claimed beyond `e8553ab`. After this addendum commit, CI runs once more; this report makes no claims about the addendum head.
