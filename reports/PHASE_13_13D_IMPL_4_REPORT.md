# Phase 13D — 13D-impl-4 Implementation Report (a11y projection: semantics in artifact, ARIA shadow layer, focus sync, WEB_RENDERER.md)

**Date:** 2026-12-30 (UTC)
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Base:** `15229c38d3ce5d92ba54fc4c66881ee801135687` · **Implemented head at report time:** `8be7cde` (this report: the report commit on top)
**Commission:** PHASE 13 — 13D-impl-4 (§12 impl-4 row of `PHASE_13_13D_WEB_RENDERER_DESIGN.md`; ADR-0058 impl-4 amendment, 2026-12-30, docs-first; capability table otherwise unchanged; unsafe cap **106/38 unchanged (Δ0)** — no FFI export, no unsafe operation; PD-7 preserved). Design + ADR-0058 (as amended) + PD-36/PD-38 are normative for this slice.
**Status:** **PASSED_WITH_DOCUMENTED_LIMITATIONS** — the impl-4 scope landed and CI at `8be7cde` is green on every leg this slice owns: MSRV floor 1.97.0 (fmt, clippy, workspace tests), OQ-1 1.100.1 (fmt, clippy, tests, doc-tests), 13D recording-shim (node --test incl. a11y), 13D wasm32 build/probe, **13D pixel smoke — CI-authoritative (PD-38), green at `8be7cde`** (it was red at `57f63d0` for the reason in §6 — fixed, not weakened), feature-enabled 13B, Docs/Links, Release Gates (sanitizers, reproducibility, SBOM, supply chain, hygiene). The one red leg at `8be7cde` is **Android 9G Integration `API 35 Canvas pixels + 9D input (x86_64)` → "Boot emulator, install APK, launch and verify"** — a web-irrelevant emulator leg (this slice touches zero Android-reachable files); recorded honestly in §6/§8, same recorded flake class as prior heads; evidence logs were not retrievable from this sandbox (§8). No §15 closure for 13D; **13D-impl-5 was not started** (STOP, §11). No release/parity/accessibility/comparative claim of any kind is made or implied.

## 1. Baselines (re-verified; before → after)

| Suite | Before (`9d1df59`, impl-3 final) | After (`8be7cde`) | Reconciliation |
|---|---|---|---|
| `crate:nxr-web` lib | 4/4 | **4/4** | 0 (CI green) |
| `nxr-web` Leg B (`artifact_contract`) | 16/16 | **21/21** | +5 (semantics projection tests) |
| `nxr-web` Leg B (`event_contract`) | 25/25 | **27/27** | +2 (focus round-trip tracks semantics projection; disabled-button aria flags) |
| Leg A (`node --test`) | 54/54 (painter 29 + events 13 + proxy 12) | **77/77** (painter 29 + events 13 + proxy 12 + a11y 23) | +23 (`a11y.test.mjs` 19 + `ids.mjs` codec 4) |
| `dump_fixtures --check` | green (13 fixtures) | **green (13 fixtures)** | regenerated carrying additive `semantics` (byte-stable otherwise), re-verified |
| feature suites (CI, 1.100.1) | reactor 84/0 · ws 134/0 · tls 89/0 · tls+ws+reactor 158/0 | same | green in CI at `8be7cde` |
| `python3 tools/security/unsafe_inventory.py --check` | 106/38 | **106/38 — OK** | **Δ0** — this slice adds no FFI export and no unsafe site; inventory unchanged |
| `python3 tools/release/ui_inventory_check.py --check` | OK (14 sections, 96 bullets) | **OK (same)** | row **UI-14** (impl-4 addendum) committed docs-first in `79463c5`; machine-check green |
| Frozen stages vs base `15229c38` (parser/sema/hir) | 0 files | **0 files** | held |
| `Cargo.lock` | 0 lines | **0 lines** | PD-7 holds |
| Scoped `fmt --check` (CI policy: excludes nexa-parser/sema/hir + vendor/**) | green | **green** | local; plain `cargo fmt --check` diffs only in frozen front-end files (policy-excluded; not failures) |
| `cargo clippy -p nxr-web --all-targets --offline -- -D warnings` | rc=0 | **rc=0** | local (pre-restart); vendored rustybuzz dead_code warning only, not denied |
| `cargo check --target wasm32-unknown-unknown -p nxr-web --offline` | ok | **ok** | local (pre-restart) |
| `docs/ui/WEB_RENDERER.md` | did not exist | **created** | normative supported-subset record; docs link gate green (post-restart re-verified: 0 broken relative links) |
| Toolchains | unchanged | unchanged | 1.97.0 local (no rustdoc locally); wasm32 + 1.100.1 via CI rustup |

**Sandbox note (recorded, not smoothed over):** the build sandbox was restarted mid-slice and its state rebuilt from the pushed branch (`git fetch origin arena/7debe82d-nexa && git reset --hard FETCH_HEAD` after the platform reported the local state could not be restored). All work had been pushed (`57f63d0`, then `8be7cde`), so nothing was lost; the new clone carried unrelated staged remnants, saved to a patch outside the repo and discarded per the recovery procedure. Post-restart the sandbox **has no Rust toolchain**: cargo gates could not be re-run locally after the restart and are CI-observed only. Pre-restart local results stand for the exact tree of `57f63d0` (the step-2 delta `8be7cde` touches zero `.rs` files: `tools/web/verify/*`, `tests/web/*`, `docs/ui/WEB_RENDERER.md`). Disk was 6.8 GB free at `57f63d0`; `target/` was 569 MB.

## 2. Primary status (honest, Contract §15)

13D-impl-4 delivered exactly its commissioned scope: the **a11y projection** — the engine's canonical Semantics IR document spliced verbatim into the frame artifact (`semantics` key; additive; validator now requires it and fails closed on any violation: closed role vocabulary `button|text_input|text|heading|image|scroll_view|container`, boolean `state.disabled`/`state.focused`, `checked`/`expanded`/`busy` must be `null`, `focus_order` null or non-negative integer, depth-capped recursion, `diagnostics` an array of `{node, message}`); `ArtifactView` gains `semantics_node_count`/`semantics_diagnostics_count`; the **visually-hidden ARIA shadow layer** (`tools/web/verify/a11y.mjs`) — one layer element per semantic node **except `text_input`**, which is embodied by the DOM `<input>` proxy (implicit `role="textbox"`, synced `aria-label`/`aria-disabled`/`tabindex`, no duplicate focus stop); roles 1:1 (heading `aria-level="1"`); labels engine-resolved, verbatim (full strings — never per-glyph fragments); `aria-disabled` mirrors; tab order = engine `focus_order` preorder via `tabindex = focus_order + 1`; **no live-region vocabulary anywhere**; canvas `aria-hidden="true"`, layer `aria-hidden="false"`; **focus sync round-trip, never a steal** (artifact-focused node drives DOM `focus()` only when `activeElement` differs; DOM blur mirrors back as `Focus{focused:false}` only while the latest held artifact still marks that node focused — synthetic sync artifacts are ignored by construction); **`docs/ui/WEB_RENDERER.md`** (normative supported subset; not a release artifact; no packaging claim); **`UI_CAPABILITY_INVENTORY.md` row UI-14** + `KNOWN_LIMITATIONS.md` impl-4 addendum (docs-first, `79463c5`, machine check green); Leg A suite `tests/web/a11y.test.mjs` (19 tests, recording-DOM, zero dependencies) + the fail-closed host-side NodeId bridge `tools/web/verify/ids.mjs` (4 tests); Leg B semantics assertions in `artifact_contract.rs` (canonical-bytes splice, focus-state, tampering fail-closed battery, counts) and `event_contract.rs` (focus round trip idle→Tab→TextField→Tab→Button→blur clears the projection); 13 committed fixtures regenerated carrying the additive key; CI pixel smoke widened structurally (scenarios 2/12 ARIA assertions — structural markers only, never pixels of the DOM overlay, never font rasterization — PD-38). **No screen-reader verification was performed on any host; no a11y parity claim; NFR-A11Y-01 unchanged; `OQ-A11Y-*` untouched; live regions not in v0.1; `native_slots: false` unchanged; capability table otherwise unchanged; no closure/parity claim (impl-5); no release/marketing/comparative claim of any kind.**

## 3. What landed (13D-impl-4 scope, all committed)

- **Step 0 — `79463c5`** (docs-only, landed before code): ADR-0058 impl-4 amendment (docs-first); KNOWN_LIMITATIONS "Phase 13D impl-4 addendum" (7 limitation bullets); UI_CAPABILITY_INVENTORY row **UI-14** + additive checker extension (`Phase 13D impl-4` UI-section alternative; `web-renderer` surface); machine check green; all self-tests untouched.
- **Step 1 — `57f63d0`**: `runtime/nxr-web/src/artifact.rs` (`semantics` required + spliced verbatim from `SemanticsIr::to_json()`; closed vocabulary validation; depth cap; counts) · `fixtures.rs`/`frame.rs` (InputEdit focus round trip end-to-end) · 13 fixtures regenerated (additive only; `dump_fixtures --check` green) · Leg B growth (`artifact_contract` 16→21, `event_contract` 25→27) · `tools/web/verify/a11y.mjs` (new; `AriaShadowLayer`; recording-DOM contract; fail-closed apply; engine diagnostics surfaced, never fatal, never invented; live regions rejected) · `host.js`/`index.html` (canvas `aria-hidden`, a11y apply after paint, `__nxa_a11y` marker) · `tests/web/a11y.test.mjs` (new, 19/19) · `tools/web/pixel_check.mjs` (scenario 2 + 12 structural ARIA assertions; `a11y.mjs` staged) · `ci.yml` (recording-shim job runs `a11y.test.mjs`) · `docs/ui/WEB_RENDERER.md` (new).
- **Step 2 — `8be7cde`** (CI-observed defect fix; see §6): `tools/web/verify/ids.mjs` (new; `semanticsIdToSceneNodeId` — fail-closed codec bridging the semantics `context:1@0` and the DisplayList `1:0` spellings of the same committed-node identity; **host-side only, artifact bytes untouched**) · `host.js` (`getProxyEl` bridges before consulting the proxy map) · `pixel_check.mjs` (stage `ids.mjs`) · `tests/web/a11y.test.mjs` (+4 codec tests) · `WEB_RENDERER.md` §6 (codec documented). **Zero `.rs` edits.**

## 4. Artifact / projection contract (as landed)

- `semantics` spliced verbatim from `SemanticsIr::to_json()` — no second serializer, no re-derivation, no re-mapping of roles inside the engine (ADR item 1). `artifact_version` stays `1`; `list_version` unchanged; command bytes unchanged; fixtures regenerated (documented, not weakened).
- Validator fail-closed battery (Leg B `semantics_tampering_fails_closed`): missing key · unknown role · non-boolean `focused` · non-null `checked`/`expanded`/`busy` · negative `focus_order` · semantics version ≠ 1 — every violation refuses the frame before any host dereferences it.
- DOM↔artifact focus: `apply()` updates the held artifact **before** any DOM focus happens (the disambiguator between genuine and synthetic blurs); `focus({preventScroll:true})` only when `document.activeElement !== target`; blur mirror dispatches `Focus{focused:false}` only while the held artifact still marks the node focused; no focus restoration on unmount (unchanged; OQ-A11Y-03 scope unchanged).
- Determinism: the layer is a pure function of the artifact bytes (no wall clock/locale/randomness); re-apply is a no-op; canonical serialization untouched (splice is byte-stable by engine contract, A11Y-INV-1).

## 5. Gates (local, pre-restart unless noted) and CI

Local (`57f63d0` tree): Leg A **73/73**; `artifact_contract` **21/21**; `event_contract` **27/27**; scoped fmt green; clippy `nxr-web -D warnings` rc=0; wasm32 `cargo check` ok; `dump_fixtures --check` ok; unsafe inventory **106/38**; UI inventory **OK (14 sections / 96 bullets)**; docs link gate **OK (324 md files)**. Local (`8be7cde` tree, post-restart): Leg A **77/77**; `node --check` (pixel_check, host, ids, a11y) ok; docs link gate re-verified **OK**. Local full-workspace `cargo test --workspace` was not run this slice (disk-bound; CI is the authority). No doctest claims locally (no rustdoc in this sandbox); CI OQ-1 doc-tests green.

## 6. CI evidence at the implemented head `8be7cde` (observed, not asserted)

Push-triggered runs: **Nexa CI** (`52815744348`) — success: MSRV floor 1.97.0 (fmt/clippy/workspace tests) · OQ-1 1.100.1 (fmt/clippy/tests/doc-tests) · 13D web (recording-shim) · 13D wasm32 release build · 13D wasm32 toolchain probe · **13D web (pixel smoke, CI-authoritative)** · feature-enabled 13B · interop · Docs/Links. **Nexa Release Gates** (`52815744334`) — success: Sanitizers, Reproducibility, SBOM, supply chain, workflow hygiene. Pull-request-triggered runs at the same head: **Nexa CI** (`52815750541`) — success (same legs + the pixel smoke) · **Nexa Release Gates** (`52815750537`) — success · **Android 9G Integration** (`52815750531`) — **API 26/30/31 green; `API 35 Canvas pixels + 9D input (x86_64)` failed at step 5 "Boot emulator, install APK, launch and verify" (exit 1; no verify-evidence artifacts uploaded)**. This slice touches zero Android-reachable files; the leg was green at `57f63d0` (PR run `52801011957`) and at every prior impl-4 head; the failure signature matches the recorded emulator-provisioning flake class (impl-3: API 26 red at a fmt-only commit; PD-9/A-12G-07 device flake open). The log service returned EOF when evidence retrieval was attempted — **the classification is by signature, not by log reading; it is recorded, not diagnosed, and not chased** (per commission rules; recurrence ⇒ STOP → BLOCKED with evidence). Android 9G is not a gate this slice owns or can move; the push workflows carry this slice's legs and are green.

**Pixel-smoke failure at `57f63d0` (recorded, fixed, not weakened):** run `52801002454` — every leg green except `13D web (pixel smoke, CI-authoritative)`, which failed at the scenario=input-edit marker sequence: `page.waitForFunction: Timeout 10000ms exceeded` (after `frame_sequence 1 → 2` passed). Root cause: the proxy manager keys TextField leaves by the DisplayList spelling (`1:0`) while the semantics tree spells the same identity `context:1@0`; the a11y `getProxyEl` bridge never matched, so the `text_input` proxy was never embodied — no `aria-label`/`tabindex`, and DOM focus never reached the proxy on Tab. **Leg A passed because its stand-in `getProxyEl` matched on semantics ids — it tests the layer, never the host bridge; the CI-authoritative pixel smoke is what caught it (PD-38).** Fix in `8be7cde` (fail-closed codec + host wiring + 4 codec tests); the failing `waitForFunction` is unchanged in intent; **no assertion was removed, relaxed, or `continue-on-error`'d**. At `8be7cde` the pixel smoke is observed green in both triggered runs (`52815744348` push, `52815750541` PR), now including: canvas `aria-hidden`, layer present and not `aria-hidden`, the artifact-focused node holding DOM focus (scenario 2, `role=button`, tabindex=1), the proxy carrying `role=textbox`/`aria-label=Search`/tabindex=1 after Tab (scenario 12), and the genuine-blur mirror clearing the projection (`__nxa_a11y.focusedNode === null`).

Intermediate heads (process fact, recorded): `57f63d0` red on the pixel smoke only (above); `8be7cde` green on every push-triggered leg and on the PR-triggered web/CI/Release-Gates legs; the Android 9G API-35 red at `8be7cde` is recorded above. All red runs are preserved as history, not rewritten.

## 7. Regression tests before → after (per suite)

| Suite | Before | After | Delta |
|---|---|---|---|
| `nxr-web` lib | 4/4 | **4/4** | 0 |
| `artifact_contract` (Leg B) | 16/16 | **21/21** | +5 (semantics projection: counts, canonical-bytes, focus-state, tampering fail-closed battery) |
| `event_contract` (Leg B) | 25/25 | **27/27** | +2 (focus round trip tracks projection; disabled-button aria-relevant flags) |
| Leg A (`tests/web/*.test.mjs`) | 54/54 | **77/77** | +23 (a11y 23 incl. 4 codec tests; painter 29, events 13, proxy 12 unchanged) |
| fixtures (committed byte-identical) | 13 | **13** | regenerated (additive `semantics`); `dump_fixtures --check` green |
| unsafe inventory | 106/38 | **106/38** | **Δ0** (no FFI export, no unsafe site) |
| frozen stages | 0 | 0 | held |
| workspace (CI, 1.97.0 + 1.100.1) | green | **green** (both toolchains; doc-tests green on OQ-1) | local confirmation impossible here (§8) |

## 8. Limitations and anomalies (not smoothed over)

1. **The CI-only pixel posture stands (PD-38).** No local Playwright/Chromium run was performed; nothing here is a pixel-parity, pixel-quality, cross-browser, or fidelity claim. Font rasterization is never asserted; the DOM overlay is never pixel-asserted.
2. **Android 9G Integration at `8be7cde`: API 35 emulator boot failure** (recorded in §6). Web-irrelevant, signature-classified, not diagnosed (logs EOF), not chased. **If it recurs, or if the owner wants the classification confirmed, that is STOP → BLOCKED with evidence, not a quiet rerun.**
3. **The build sandbox was restarted mid-slice**; recovery was from pushed commits only; post-restart the sandbox ships **no Rust toolchain** — cargo gates at `8be7cde` are CI-observed, not locally re-observed. Pre-restart local results stand for `57f63d0`; the step-2 delta touches no Rust sources.
4. **No screen-reader verification was performed on any host** (no NVDA/VoiceOver/TalkBack session); the projection is asserted structurally only (Leg A recording-DOM + CI pixel-smoke structural markers). Aural output is never claimed.
5. **No accessibility parity** with Android/TalkBack or any platform behavior; NFR-A11Y-01 wording unchanged; `OQ-A11Y-*` untouched; live regions not in v0.1 (`checked`/`expanded`/`busy` always `null`; validator rejects anything else; no `aria-live` vocabulary emitted); headings always project `aria-level="1"`.
6. **`native_slots: false`** in the capability table (unchanged); the capability table is otherwise unchanged — the §6 projection is a host behavior documented in `docs/ui/WEB_RENDERER.md`, not a new table flag.
7. **Doctests locally impossible** (PyPI rustc-bin ships no rustdoc in this sandbox); CI OQ-1 doc-tests green at `8be7cde`.
8. **The 181-vs-179 group-count discrepancy carried from earlier slices remains unresolved**; it predates this slice and is **not claimed here** (workspace green is claimed only as CI-observed).
9. **Focus restoration on unmount is not implemented** (engine clears focus to none — unchanged). **`Escape` remains unmapped.** Positive `tabindex` is a closed verify-host widget pattern (tabindex = focus_order + 1), not a general-web pattern.

## 9. Commits (this slice, base `15229c38` → `8be7cde`)

`79463c5` step 0: docs-first — ADR-0058 impl-4 amendment + KNOWN_LIMITATIONS addendum + UI-14 (machine-check green) · `57f63d0` step 1: a11y projection — semantics in artifact + fixtures + Leg A/B growth + verify host (a11y layer, host bridge point, `__nxa_a11y`) + CI recording-shim wiring + `WEB_RENDERER.md` + pixel-smoke scenario 2/12 structural markers · `8be7cde` step 2: host id-bridge for proxy embodiment (`ids.mjs` codec; CI pixel smoke caught it at `57f63d0`) · *(this report)* report commit.

HARD GATE: every step commit carries its code/tests/docs together; the report lands in its own commit on top; no force-pushes; nothing rewritten; every red run recorded above, none erased.

## 10. Preserved registers / non-claims (restated)

- **Non-claims:** no release or RC claim (`v0.1.0-rc.1` at `9d9814b` untouched); PR #49 **not merged** (owner-only); no parity claim (Android stays the glyph-faithful reference); no pixel-parity/cross-browser claim; **no accessibility claim beyond "structurally asserted shadow projection"**; no IME of any kind; no live regions; no BiDi/RTL support; no emoji/CJK claim (OQ-TXT-03); no new OQ resolution (OQ-UI-20, OQ-INV-01, OQ-A11Y-* DEFERRED/untouched); no security review beyond the PD-3 records; no device claim; no performance claim; `recovery/13c-animations-096042d-drifted` untouched; 13C impl-3/impl-4 not started; 13H/13E/13F/13G untouched; capability table otherwise unchanged; `native_slots: false`; `artifact_version`/`list_version` unchanged.
- **Registers preserved:** PD-7 (zero deps, `Cargo.lock` untouched) · PD-11 (frozen front end untouched) · PD-19/PD-17 untouched · PD-38 (pixel CI-authoritative; no local pixel claim) · PD-43/PD-44 (nxr-web scoped exception; cap **106/38**) · PD-36 (v0.1 web scope) · ADR-0059/ADR-0060 (untouched) · OQ-RND-03 (derived preorder) unchanged · `v0.1.0-rc.1` unmoved · PR #49 owner-only · recovery branch untouched.

## 11. STOP

Report complete. **13D-impl-5 (closure, parity smoke, pixel-leg final disposition) was not started.** No tags moved, no PRs merged, no additional scope touched. CI at `8be7cde`: Nexa CI and Nexa Release Gates green on both triggered workflows; the honest exceptions are recorded (Android 9G API-35 emulator-boot failure — web-irrelevant, signature-classified, not chased; no local pixel claim; no local cargo re-verification post-restart). Nothing here is rounded up.

## Addendum (post-report): CI observed at the report head

_Pending — to be appended after the report commit's CI completes; nothing in that addendum will be claimed beyond what it observes._
