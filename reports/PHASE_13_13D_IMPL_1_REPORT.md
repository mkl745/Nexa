# Phase 13D — 13D-impl-1 Implementation Report (Canvas 2D web renderer: wasm crate, verify page, CI legs)

**Date:** 2026-12-30
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Base:** `15229c38d3ce5d92ba54fc4c66881ee801135687` · **Final impl-1 head at report time:** `515c6e1` (this report: step "report" commit on top)
**Commission:** PHASE 13 — 13D-impl-1 (resumed from BLOCKED) and the 2026-12-30 recovery commission (owner Option 1). Design + ADR-0058/0059/0060 + PD-36..PD-43 normative for impl-1 scope only.
**Status:** **PASSED_WITH_DOCUMENTED_LIMITATIONS** — pixel gate MET in CI (both workflows, observed), wasm cdylib gate MET, MSRV/OQ-1/Leg-A/Leg-B all green; one Sanitizers execution on the identical tree failed and its sibling passed (§7); limitations enumerated in §11. No §15 completion for 13D; 13D-impl-2 not started.

## 2. Primary status (honest, Contract §15)

13D-impl-1 delivered its scoped items: the `runtime/nxr-web` wasm crate (safe-Rust pull boundary), the §6.5 additive glyph payload in `nexa-ui::render::display_list`, Leg-A structural verification (zero-dep node recording-shim) and Leg-B host-side unit tests, the deterministic frame-artifact pipeline with committed byte-identical fixtures, the web CI legs (Leg A, wasm cdylib build, CI-authoritative Playwright pixel smoke), and the owner-ratified lint exception (PD-43). Claims are limited to what CI observed. Nothing here closes 13D; closure is a separate owner-gated step after impl-2..5.

## 1. Baselines (re-verified at final head `515c6e1`, unless noted)

| Suite | Result |
|---|---|
| `cargo test --offline --workspace --locked` (1.100.1, bfd RUSTFLAGS/RUSTDOCFLAGS recipe + `CARGO_TARGET_DIR=/tmp/target-1100-final`) | **1389 passed / 0 failed** (181 `test result` groups; 38 doctest suites; rc=0). Delta vs 13D-design baseline **1376/0** = **+13** additive `nxr-web` Leg-B tests (`runtime/nxr-web/tests/artifact_contract.rs`); matches expectation exactly. Full log: `/tmp/ws_final.log` (sandbox-local). |
| feature suites (1.100.1; measured at `581c964`; **zero TLS/WS/reactor-relevant files changed since** — verified `git diff --name-only 581c964..HEAD` is empty for `nexa-tls|nexa-http|nexa-reactor|nexa-db`) | reactor **84/0**, ws **134/0**, tls **89/0**, tls+ws+reactor **158/0** |
| `python3 tools/security/unsafe_inventory.py --check` | **104 sites / 38 crates — OK** (repo + CI "Docs, Links & Phase 1-2 Spikes" `unsafe_inventory.py --check` step green at `515c6e1`; inventory regen `diff` = exactly 8 changed lines in the baseline: 7 line-drift refreshes + the `runtime/nxr-web` `forbid → deny` crates-map word) |
| Frozen stages vs base | **0 files** (`compiler/nexa-parser|compiler/nexa-sema|compiler/nexa-hir` — `git diff --name-only 15229c3..HEAD` filtered, count 0) |
| `Cargo.lock` | Added the workspace member `runtime/nxr-web` (+7 package lines; 55 packages; zero `source =` lines; PD-7 holds); no registry deps anywhere |
| Toolchains | 1.97.0 wheel **unavailable on PyPI** (CI MSRV job is the authoritative MSRV evidence: green at `515c6e1`: fmt + clippy `-D warnings` + unit/integration tests). 1.100.1 via PyPI `rustc-bin` wheels + bfd `-C link-arg=-fuse-ld=bfd` recipe (doctest-capable). wasm32 std via rustup per D2 — CI (`13D wasm32 toolchain probe`, `13D web — nxr-web wasm32 release build`) green; the local PyPI wheels carry **no** wasm std (probe re-verified this session). |

Baseline mismatch vs the 13D-design report: **none** (1376→1389 = the 13 additive Leg-B tests; 84/134/89/158; cap 104/38 after PD-40).

## 3. What landed (13D-impl-1 scope, all committed)

- **`runtime/nxr-web` crate** (new workspace member; `cdylib`+`rlib`; safe Rust only; zero crates.io deps (PD-7)): frame-artifact encode/validate/decode (hand-written canonical JSON, integer-only numbers), capability table (`draw_text: fail-closed-placeholder-until-impl-2`, `native_slots: false`, `v2_commands: true`), `metrics_id` gate (`nexa-hb/1:` prefix + `check_metrics_id` mismatch refusal), balanced-scope validation (clip/transform/opacity; v2 commands rejected in list v1; unknown commands rejected), `thread_local!` pull boundary (JS host pulls bytes before the next call; fail-visible publish path — unknown scenario id sets the error state, prior bytes untouched, recovery on valid selection), compiled-in verify fixtures for FillRect / ClipBalance (push/pop balance) / FocusIndicator / TextPlaceholder / draw-text placeholder / native-slot-fail-closed / v2 transform+opacity, committed byte-identical under `tests/web/fixtures/` (regeneration verified `dump_fixtures -- --check` rc=0).
- **§6.5 additive glyph payload** in `runtime/nexa-ui/src/render/display_list.rs`: `draw_text` gains `"lines":[…]` (same byte shape as `ShapedText::to_json`; built by shared `pub(crate) write_lines_json`); `list_version` unchanged (1); v1 lists stay legal; additive only (no frozen stage touched); existing goldens unaffected (no existing golden embeds draw_text JSON; grep-verified at impl time).
- **Leg A** — `tests/web/` zero-dep node recording-shim suite (`node --test`: **13/13**; painter fail-closed on unknown commands, unbalanced scopes, placeholder visibility, CJK/emoji fail-closed via surrogate-pair substitution, `draw_text_placeholder` diagnostic with reason `web-text-port-impl-2-pending`, zero `fillText` calls) and `tools/web/verify/{index.html,host.js,painter.mjs}` (verify page, `script-src 'self'`-compatible, no eval, fail-visible structural-error overlay, `window.__nxa_*` frame-done markers).
- **Leg B** — host-side Rust unit tests (`runtime/nxr-web/tests/artifact_contract.rs`, 13 tests passing): deterministic serialization across calls, metrics-id mismatch refusal, unbalanced-scope rejection, v2-in-v1 rejection, fixture-set sync with `ALL`, `committed_fixtures_are_byte_identical_to_regeneration`, CJK/emoji fail-closed **at the engine** (`TextShapeError::UnsupportedCharacter`, TXT-R-08; JS painter pinned script-agnostic in Leg A).
- **CI legs (PD-38, both `.github/workflows/ci.yml` jobs new in this slice)**: `13D web (recording-shim)` (node --test, zero npm deps, fixture byte-check), `13D web — nxr-web wasm32 release build` (rustup 1.100.1 + wasm32 target, release cdylib), `13D web (pixel smoke, CI-authoritative, PD-38/D3)` (Playwright lockfile-pinned Chromium; never continue-on-error; failure = UNMET, never silent green), `13D wasm32 toolchain probe` (pre-existing, still green). Two `cargo fmt`/CI close-out rounds and one clippy close-out were needed on freshly added code (`2086f89`..`3df0e7e`) — local PyPI `rustc-bin` ships **no** rustfmt/clippy; the 1.97.0 MSRV fmt gate and the 1.100.1 fmt/clippy gates were iterated via CI annotations (Hygiene-2 pattern); each round recorded in its commit message.
- **`tools/security/unsafe_baseline.json` + `docs/release/UNSAFE_INVENTORY.md`** — the 7 `extern_c` FFI export sites baselined in `760af51` (PD-40/PD-41), line-drift refreshed in `1d2f7f4` (PD-43); scanner `tools/security/unsafe_inventory.py` **byte-identical** to its committed pre-impl-1 state.

## 4. PD-40/PD-41/PD-42/PD-43 recorded (docs-first, honors "docs commit FIRST")

- **`4e08aaa`** — PD-40 (unsafe cap ratification 97/37 → **104/38**), PD-41 ("FFI export" class formalized; the 7 `nxr_web_*` exports carry bounded/accepted dispositions; per-site PD-3 records; JNI precedent), PD-42 (scanner refinement deferred as OQ-INV-01, DEFERRED/non-blocking) — all owner-approved 2026-12-30.
- **`48018cb`** — **PD-43** (this commission's Option 1): the Android-precedent lint exception for `runtime/nxr-web`; PD-40's "The crate keeps `#![forbid(unsafe_code)]`" sentence corrected as **additive errata** (no history rewrite). Design doc carries matching additive errata at the normative lines (boundary item 1, the PD-40 amendment line, §10.2 Leg B, §11.1, §15 item 12). **Numbering note (owner-requested):** PD-42 was already consumed by the committed OQ-INV-01 deferral, so the option-1 ratification lands as **PD-43** (one additive PD carrying ratification + errata, the PD-40 pattern); PD-42 untouched. Owner's "PD-42/43" wording was honoured per the additive-record convention, recorded in the PD-43 numbering note itself.
- **PD-41 dispositions unchanged** (owner decision 3): class bounded, disposition accepted, host pulls bytes before the next export call; only the crate lint **level** changed (`forbid → deny` + scoped `allow`). PD-11 preserved; PD-14 preserved; PD-2 wording preserved; PD-7 lockfile discipline held; zero frozen-stage edits; zero new unsafe **operations**; cap **104/38** unchanged; forbid-class crates **17/38 → 16/38**.

## 5. nxr-web lint exception applied (PD-43; byte-for-byte nexa-ui-android precedent)

CI proved the ratified PD-40 wording unbuildable: edition 2024 makes `#[unsafe(no_mangle)]` an unsafe attribute that `forbid(unsafe_code)` MUST reject (hard errors at `runtime/nxr-web/src/ffi.rs` sites; wasm cdylib gates failed exit 101 in runs on `2086f89`/`f429c2a`/`9e60f69`/`3df0e7e`). Applied (in `1d2f7f4`):

- `runtime/nxr-web/Cargo.toml` — crate-local `[lints.rust] unsafe_code = "allow"` (other workspace lints mirrored verbatim), with the same scoped-exception comment the Android crate carries ("scoped to THIS crate only … zero `unsafe {}` blocks and zero raw pointer dereferences … host pulls bytes before the next call"); **workspace `unsafe_code = "forbid"` unchanged** for every other member.
- `runtime/nxr-web/src/lib.rs` — `#![forbid(unsafe_code)]` → **`#![deny(unsafe_code)]`** with the Android-style hardening comment.
- `runtime/nxr-web/src/ffi.rs` — `#[allow(unsafe_code)]` on **exactly the 7 FFI export sites** (above each `#[unsafe(no_mangle)]`).
- `tools/security/unsafe_baseline.json` — `crates` map `runtime/nxr-web: forbid → deny`; the 7 `extern_c` records refreshed for **line drift only** (17→18, 25→27, 31→34, 37→41, 43→48, 49→55, 55→62; class/disposition/note byte-identical — the diff is exactly those 8 lines). `docs/release/UNSAFE_INVENTORY.md` regenerated: forbid-class **16/38**; `runtime/nxr-web` row `0/0/0/7 | deny`. `unsafe_inventory.py --check` green (1711→ this head: 104/38, all classified and dispositioned; gate is not weakened — the §5.3-item-1 status-change gate enforced the matching baseline update in the same commit).

## 6. CI evidence at final head `515c6e1` (observed, not asserted)

Runs: `52692513803` (Nexa CI — **success**), `52692513971` (Android 9G Integration — **success**), `52692504752` (Nexa Release Gates — **success**), `52692513779` (Nexa Release Gates — **failure**, §7). PR #49: **100 commits**.

| Gate | Result |
|---|---|
| Docs, Links & Phase 1-2 Spikes (incl. `unsafe_inventory.py --check`) | success |
| MSRV floor (1.97.0) — fmt, clippy `-D warnings`, unit+integration tests | success |
| OQ-1 Rust Toolchain Provisioning Gate (1.100.1; fmt/clippy/tests/doctests) | success |
| 13D web — nxr-web wasm32 release build (1.100.1) | success ×2 (both workflows) |
| 13D web (recording-shim) — node --test | success |
| 13D web (pixel smoke, CI-authoritative) | success ×2 (both workflows) |
| 13D wasm32 toolchain probe | success |
| Feature-enabled 13B (tls, ws, reactor) | success (gate unchanged) |
| Interop example; Build Nexa UI for Android; Build debug APK | success |
| Reproducibility (two clean builds, hash compare); SBOM; Supply chain (cargo audit + deny) | success |
| Sanitizers (generated-C ASan/UBSan/LSan harnesses) | one execution **failure**, identical sibling **success** — §7 |
| Workflow supply-chain hygiene (SHA pins) | success |
| OQ-3 Android NDK r30 (workflow_dispatch) | skipped (by design, unchanged) |

Earlier red rounds (recorded honestly): the `760af51` intermediate commit pushed the baseline before the crate landed in-tree → CI inventory gate red at `760af51` (fresh-clone repro: rc=1; root cause = untracked `runtime/nxr-web/`); fixed forward at `581c964` (gate green thereafter). Two CI-only fmt close-out rounds and one clippy close-out (`2086f89`, `5a11f27`, `f429c2a`, `9e60f69`, `b10fe03`, `3df0e7e`) matched freshly added code to the 1.97.0/1.100.1 gates — no semantic change; local rustfmt/clippy unavailable (PyPI `rustc-bin` ships neither; wasm `std` likewise absent).

## 7. Open anomaly (not smoothed over): one Sanitizers execution failed

`Sanitizers (generated-C ASan/UBSan/LSan harnesses)` — run `52692513779` (Nexa Release Gates), check-run `163072391377`, job step 4 "Generated-C sanitizer suites (nexa-codegen-c)", exit 101, **no diagnostic annotation** (this job carries no Hygiene-2 tail). On the **identical tree**, the sibling execution `163072363148` (started 25 s earlier) and `163072391932`-class duplicate jobs **succeeded**. 9/10 sanitizer executions on this branch passed; the diff at issue (`pixel_check.mjs`, CI YAML, nxr-web lint attributes, inventory line-number drift) touches **no** `nexa-codegen-c` input. GitHub refused the `gh run rerun --failed` request ("workflow file may be broken"), so no further evidence can be collected here. **Disposition: unexplained single-execution failure, environment-flake signature; not claimed green; not attributed to code; not blocking this report; flagged for the release-gate owner.** The workflow did not introduce this job or alter it.

## 8. Pixel smoke (both workflows observed green at `515c6e1`)

- Jobs: `163072363168` and `163072391770` (both workflows) — `completed success`; step 7 "Pixel smoke (scenarios 1, 2, 6, 4)" exit 0 on `node tools/web/pixel_check.mjs`, i.e. **10/10 assertions passed** (the script exits 1 on any failure; the failure tail is now annotated, see below).
- **What was asserted** (observed on real headless Chromium, fonts not rasterized): scenario 1 — fail-closed draw-text placeholder (MAGENTA `255,0,255,255`) at button-center pixel, untouched canvas region transparent, no page errors; scenario 2 — focus-indicator top-bar pixel equals `focus_ring` token (`0b57d0ff` → `[11,87,208,255]`); scenario 6 — placeholder visible inside clip, pixel far outside clip transparent; scenario 4 — `draw_text_placeholder` diagnostic present in `window.__nxa_diagnostics` (reason `web-text-port-impl-2-pending`), no page errors.
- **What was NOT asserted**: font rasterization/glyph metrics (out of scope, PD-38), CJK glyph correctness, any cross-browser parity, any a11y projection. These remain 13D-impl-2/3/4 territory. The pixel leg is **CI-authoritative** and was never executed locally (browser download hosts are unreachable from this sandbox); nothing in this report claims otherwise.
- **Recorded honestly:** the *first* pixel run (at `1d2f7f4`) failed 5/10 assertions with `got 255` / `alpha=undefined` — root cause was a nesting mistake in the *test harness* (`[[a], [b]]` bound scalars instead of `const [a, b]`/`const [bar]`), not the painter or the fixtures; fixed in `515c6e1`; expected values unchanged. The Hygiene-2 failure annotation (`9e60f69`-pattern, `532bbab`) is what made the exact failing assertions visible.

## 9. Regression tests before → after (per suite)

| Suite | Before (13D-design `7ce5feb`) | After (`515c6e1`) | Reconciliation |
|---|---|---|---|
| workspace (1.100.1) | 1376/0 (176 groups) | **1389/0** (181 groups) | +13 additive `nxr-web` Leg B tests; zero deletions; zero weakened assertions |
| `nexa-http --features reactor` | 84/0 | 84/0 | unchanged suite |
| `nexa-http --features ws` | 134/0 | 134/0 | unchanged |
| `nexa-http --features tls` | 89/0 | 89/0 | unchanged |
| `nexa-http --features tls,ws,reactor` | 158/0 | 158/0 | unchanged (no tls/ws/reactor file in `581c964..HEAD` diff) |
| nxr-web Leg B | (crate absent) | **13/13** | all new |
| Leg A (node --test) | (absent) | **13/13** | all new |
| frozen stages (parser/sema/hir) | 0 files | 0 files | held |
| unsafe inventory | 97/37 (pre-impl-1) → 104/38 (PD-40) | **104/38** | +7 baselined FFI exports (bounded/accepted); zero new unsafe **operations**; forbid-class 17→16 (PD-43) |
| `cargo +1.97.0` | unavailable locally | unavailable locally | MSRV evidence delegated to CI (green) per Pre-conditions |

## 10. Gates narrowed / removed / retained

**None narrowed or removed.** All behavioral gates retained. CI changes are additive legs + one *diagnostic-only* wrap (the pixel-smoke step gained the failure-tail → check-run-annotation pattern; command and exit code unchanged). The two `wasm32` cdylib build steps gained the same diagnostic wrap in `9e60f69` (they are what surfaced the PD-40 forbid/no_mangle conflict). No gate was made continuation-optional; nothing runs with `continue-on-error`.

## 11. Preserved registers / non-claims / handoff

- **Non-claims:** no release or RC claim (`v0.1.0-rc.1` at `9d9814b` untouched); PR #49 **not merged**; no 13D-impl-2 work started (draw-text path remains fail-closed placeholder; per-cluster text port, a11y projection, DOM native-leaf overlay, `docs/ui/WEB_RENDERER.md` are impl-2/3/4); no CJK/emoji glyph claim; no pixel claim beyond §8; no cross-browser claim; no security review beyond the PD-3 records; no OQ resolved (OQ-UI-20 stays DEFERRED; OQ-INV-01 remains DEFERRED/non-blocking — new in PD-42); `recovery/13c-animations-096042d-drifted` untouched; Android/web parity not claimed.
- **Unsafe inventory:** 104/38 (PD-40 cap). Any *additional* site beyond the 7 is STOP → BLOCKED by rule; none was needed or introduced. Scanner byte-identical; only the crate-lint status and line numbers moved, with the matching baseline update in the same commit.
- **Handoff to 13D-impl-2** (text port per ADR-0060): the §6.5 glyph payload is already emitted byte-compatibly; `draw_text` remains fail-closed; `native_slots: false`; impl-2 scope decisions (subset classes, cluster fallback, RND-INV-11 semantics) are owner-ratified deltas, not carry-overs of this report.
- **PR #49** carries 100 commits on `arena/7debe82d-nexa`; CI at head green modulo §7's anomaly. Merge decision is owner-only.

## 12. Commits (this slice, base `15229c3` → head)

`fb12dcf` design · `5c11a86` ADRs (Proposed) · `126a0af` design report · `1bb7bd0` PD-36..39 (D1–D10) · `d8bb453` ADR-0058/0059/0060 accepted (impl-1 scope only) · `70a42a8` wasm probe leg · `4e08aaa` PD-40/41/42 (cap 104/38) · `760af51` baseline + inventory regen · `581c964` impl (crate, §6.5 payload, Leg A/B, fixtures, web CI legs) · `2086f89`/`5a11f27`/`f429c2a`/`9e60f69`/`b10fe03` fmt close-outs (CI annotations) · `3df0e7e` clippy `needless_lifetimes` · `48018cb` **PD-43** (docs-only) + `1d2f7f4` lint exception + inventory forbid→deny · `532bbab` pixel Hygiene-2 annotation · `515c6e1` pixel destructure fix · `(this report)` report commit. Deterministic checks green throughout: `dump_fixtures -- --check` rc=0 at every head since `581c964`; Leg B fixture-sync test passed at every head.

## 13. STOP

Report complete. **13D-impl-2 not started.** No tags moved, no PRs merged, no additional scope touched. The single open anomaly (§7) and the limitations (§11) are recorded for the release-gate owner; nothing here is rounded up.


## Addendum (2026-12-30, post-`a242f94`): CI observed at the report head

At the report commit `a242f94`, the commit check-runs reached completion: **28 success + 2 skipped (OQ-3, by design); zero failures** — including **both** `Sanitizers (generated-C ASan/UBSan/LSan harnesses)` executions (the anomalous single-execution failure recorded in §7 at `515c6e1` **did not recur on the identical CI recipe**) and both `13D web (pixel smoke, CI-authoritative)` executions. This strengthens §7's environment-flake reading; it does not retroactively convert the `515c6e1` failure into a pass, and §7 stands as written. No code changed between `515c6e1` and `a242f94` (report-only commit). After this addendum commit, CI runs again; this report makes no further claims about heads beyond `a242f94`.
