# Phase 13D — Closure Report (Web renderer: 13D-impl-1..5; parity verification + closure audit + handoff)

**Date:** 2026-12-30 (UTC)
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Base:** `15229c38d3ce5d92ba54fc4c66881ee801135687` · **Final 13D head at report time:** `0005c70` (this report: the closure commit on top)
**Commission:** PHASE 13 — 13D-impl-5 (closure): parity verification per design §5/§12, 13D closure audit, handoff. Folds the impl-5 deliverable — **there is no separate `PHASE_13_13D_IMPL_5_REPORT.md`; this report serves as the impl-5 report** (the commission allowed either; the fold is recorded here, per commission §7). Audit + verification + handoff only: no new features, no frozen parser/sema/HIR edits, no new crates.io deps (PD-7), unsafe cap **106/38 unchanged (Δ0)** — this slice adds zero FFI exports and zero unsafe operations.
**Status:** **PASSED_WITH_DOCUMENTED_LIMITATIONS — 13D sub-phase closed** (not Phase 13 closure, §2). The 13D exit gates that this environment can observe are observed green (§5, §6); the recorded non-claims and ledger items stand (§8, §9). **No release, parity, or accessibility claim of any kind is made or implied by this report.**

## 2. Scope note (read first)

This is a **sub-phase closure** (13D only), not a Phase 13 closure and not a Contract §15 phase-completion record. Phase 13 continues with the not-started Priority 2 remainder (13E/13F), Priority 3 (13G–13J) and Priority 4 (13K–13N) tracks (§7). Nothing in this report commissions, starts, or pre-commits any of them; each is owner-gated. The plan's §5.13D status line is updated only to record what is now observed (see the plan), additively.

## 3. Baselines at the closure head `0005c70` (re-verified this session unless marked CI)

| Suite | impl-4 close (`8be7cde`/`2cc49ff`) | Closure head `0005c70` | Verification |
|---|---|---|---|
| `python3 tools/security/unsafe_inventory.py --check` | 106/38 | **106/38 — OK** (local, rc=0) | local |
| `python3 tools/release/ui_inventory_check.py --check` | 14 sections / 96 bullets OK | **OK** (same) | local |
| Docs link gate (relative .md links, 324+ files) | OK | **OK** (0 broken relative links) | local |
| Leg A (`node --test`) | 77/77 | **77/77** | local |
| `crate:nxr-web` Leg B (`artifact_contract`) | 21/21 | 21/21 | CI green at `0005c70` (MSRV 1.97.0 `cargo test --workspace`; OQ-1 1.100.1 fmt/clippy/tests/**doc-tests**) — local toolchain absent post-restart (see impl-4 report §1; unchanged here) |
| `crate:nxr-web` Leg B (`event_contract`) | 27/27 | 27/27 | same (CI) |
| Committed fixtures byte-stability (`dump_fixtures --check`) | green | **green (13/13)** | CI `13D web (recording-shim)` job at `0005c70` (both triggered workflows) — CI is authoritative; local cargo unavailable |
| Frozen stages (`compiler/nexa-parser|nexa-sema|nexa-hir`) vs base `15229c38` | 0 files | **0 files** (`git diff` empty) | local (git) |
| `Cargo.lock` | workspace-member additions only | **same** — `nxr-web` and `nexa-reactor` are path members; zero `source =` lines; zero crates.io additions | local (git) |
| Scoped fmt (CI policy excludes nexa-parser/sema/hir + vendor/**) | green | green at `0005c70` (CI) | CI |
| Feature suites (CI, 1.100.1) | reactor 84/0 · ws 134/0 · tls 89/0 · tls+ws+reactor 158/0 | same — green | CI at `0005c70` |
| Android 9G Integration (all four API legs) | green at `2cc49ff`; **API-35 red once at `8be7cde`** (emulator boot; signature-classified flake; not erased) | **all legs green** (incl. API-35) | CI at `0005c70` (`52817710487`) |
| Capability table (`runtime/nxr-web/src/capability.rs`) | unchanged (`native_slots: false`; `v2_commands: true`; `a11y: false`) | **unchanged** | local (git) |
| `v0.1.0-rc.1` tag / PR #49 / recovery branch | untouched | **untouched** | `git rev-parse`; `gh pr view 49` = OPEN |

Note on the cargo baselines: the sandbox that produced impl-1..4 lost its Rust toolchain in the impl-4 force-restart; the fresh sandbox for this closure has **no local cargo/rustc** and disagrees with nothing CI published (CI green at every recent head, recorded per head in §5). Per the owner-accepted precedent, CI is the MSRV/1.100.1/Doctest authority; local results in this report are limited to the table rows marked "local".

## 4. Parity verification (impl-5, design §5 row "Same-source parity smoke vs Android subset")

**Design scope, read on disk:** the plan-scoped parity smoke is *subset only, no parity claim* — "shared committed-scenario fixtures with 10.5i dispatcher expectations" (design §5 table row; §12 impl-5/closure row; §14 exit-gate reconciliation). The pixel leg: D3, owner-resolved by PD-38 in effect — CI-authoritative Playwright+Chromium; **this report fires no new pixel claim**; every pixel statement here is reused from observed CI runs.

**What the shared corpus actually is on disk (verified by this audit):**
- `tests/web/fixtures/*.json` — the committed goldens for the web path, produced by the Rust `dump_fixtures` example from the compiled-in verify scenarios (`runtime/nxr-web/src/fixtures.rs`); consumed by web Leg A/B and CI.
- The Android 9G verify application (`runtime/nexa-ui-android/`) builds its **own bundled end-to-end 9G fixture** in-Rust (`verify_app_run()`); it does **not** consume `tests/web/fixtures/*.json`. Binding the two was explicitly an **owner-gated optional follow-up (D5/D6) that was never commissioned** (PHASE_13_DECISIONS.md §PD-36/D5 record: "the Android verify-app does not silently switch to them in this slice (optional follow-up, owner-gated)").

**Consequence (recorded, not worked around):** a byte-level Android↔web comparison against one shared corpus **does not exist in this repository**, and manufacturing one in this slice (new generator, new corpus, or an Android-side switch) would exceed the audit scope. The honest parity statement for 13D is **identity of implementation plus observed CI on both hosts**, not corpus equality.

**What holds (with evidence), structural/NFR-LAY-01/02 scope:**

| Parity claim | Status | Evidence |
|---|---|---|
| Box-model/clip/overflow geometry identical for identical inputs (NFR-LAY-01, structural clause) | **Holds by construction** (same Rust code, same integer LU math, same density rule; web JS converts only engine-computed LU to integer edge px, never re-measures; the 9C/9D/9E pipeline contains no platform layout call by NFR-LAY-02) | CI green on both hosts at `0005c70` (web: MSRV + OQ-1 workspace tests incl. nxr-web Leg B; Android: all four API legs build + `NEXA_UI_OK`); density conversion integer rule + byte-compare pinned in Leg B (`click` density fraction 5/4, 3/2, 2/1 cases); fixture goldens byte-stable (CI) |
| Layout purity / platform independence (NFR-LAY-02) | **Holds** (by construction + inspection; neither host calls a platform layout or text-layout API in the layout path; platform text stacks — here rustybuzz — produce shaping only, never geometry; 9E-design record, OQ-LAY-02 resolved; this audit re-inspected the web host boundary: every painted number originates in the artifact) | construction + inspection; CI green both hosts |
| DisplayList determinism (same inputs ⇒ same bytes; canonical serialization; `list_version` rules) | **Holds** (byte-identical goldens; `dump_fixtures --check` green; scripted-clock replay goldens byte-compare; v1 lists unchanged under additive-payload rules) | CI at `0005c70`; Leg B |
| Command paint order; clip/transform/opacity balance (v2 scope composition; permille multiply floor; saturating add) | **Holds on both hosts** — both fail closed on unbalanced scopes (web: painter throws / artifact validator refuses; Android: `paint` returns `android_clip_balance`/`android_transform_balance`/`android_opacity_balance` before presenting); tested on both | Leg A/B; Android 5 renderer tests (incl. `mismatched_clips_and_visible_placeholders_fail_closed`); CI both hosts |
| Density conversion exact-integer rule | **Holds** (integer only; absolute edges; both hosts; web JS has no float path for geometry — density enters as integer num/den; pixel smoke asserts absolute-edge px from LU via the same rule Android uses) | Leg B tests; CI pixel smoke (CI-authoritative, PD-38) |
| Hit testing (reverse paint; v2 inverse-scope map; disabled drop; ADR-0051 write-then-dispatch; stale discard) | **Holds** (same engine functions invoked by both hosts; web boundary exercised by Leg B event round trips + scenario 12/13 pixel smoke; Android pointer path CI-observed on four API legs) | Leg B (`event_contract`); Android 9G at `0005c70` |
| Metrics identity (`metrics_id` equality or refusal) | **Holds on both hosts** (web: mismatch ⇒ frame refused; Android: `MetricsIdMismatch`) | shared code; CI both hosts |
| Semantics IR (roles/labels/order; focus preorder; degenerate-tree rejection) | **Holds for the shared pipeline stages** (same builder `build_semantics`; consumed by web §6 projection — verified structurally in Leg A/B — and by the Android verify marker; no cross-host semantic-diff tool exists — recorded, not claimed) | Leg A/B; Android CI marker green |
| Text position/advance within the admitted subset (Latin/Greek/Cyrillic, ltr) | **Holds by construction** (same vendored rustybuzz 0.20.1; same bundled faces, sha256-bound manifest, byte-verified Web Crypto on load; same per-run `span`/advance math; JS never re-measures) | Leg A glyph-position goldens; CI both hosts |

**Documented non-claims (unchanged; restated, not weakened):** pixel parity of any kind; text-rasterization parity; native-leaf rendering parity (web: host `<input>` overlay; Android: host overlay, excluded from Bitmap capture); cross-browser parity; performance comparisons; any a11y parity; emoji/CJK (OQ-TXT-03); complex scripts (web draws labelled placeholders; Android fail-closes on `TextPlaceholder` — **a deliberate, documented host difference**, not a merge of behaviors); iOS bit-identity (NFR-LAY-01's iOS clause — Tier 3, 13E resource-blocked; no Claim).

**Verification honesty note:** this slice executed **no new measurements** (no new goldens, no new corpus, no Android-vs-web byte comparison) beyond what impl-1..4 constructed and CI observes; the parity section above reuses recorded evidence. Nothing was fired "because CI exists" — CI observations are cited with run ids, and gaps are named as gaps.

## 5. 13D closure audit — per slice

| Slice | ADR acceptance | Commit chain (this slice) | Tests before→after | Unsafe | Gates | CI observed |
|---|---|---|---|---|---|---|
| impl-1 (`515c6e1`) | ADR-0058/0059/0060 accepted **impl-1 scope only** (PD-36; `d8bb453`) | `fb12dcf` design → … → `515c6e1` (§7 anomaly: one Sanitizers execution failed, siblings passed — **environment-flake signature, not attributed to code, not claimed green**) | workspace 1376/0→**1389/0** (+13); artifact_contract 13/13; Leg A 13/13 | 97/37 → **104/38** (PD-40/41; PD-43 scoped exception; 7 FFI exports) | none narrowed; CI legs additive (recording-shim, wasm32 build, pixel smoke CI-authoritative) | Runs `52692513803` (CI success) · `52692513971` (Android 9G success) · `52692504752` (Release Gates success) · `52692513779` (RG **one execution failed**, see anomaly) |
| impl-2 (`59f38d5`) | ADR-0060 impl-2 portion accepted (amendment, docs-first `59821db`) | `59821db` … `59f38d5` (text port; faces manifest; §6.5 extension; painter path) | 1389/0→**1396/0** (+7; lib 4 + artifact_contract 3) | 104/38 (**Δ0**) | retained; pixel smoke widened to 8 scenarios | success on all three workflows (§6 of impl-2 report); report head `e8553ab` green (`2f6cc31` addendum) |
| impl-3 (`fafb6f5`) | ADR-0058 impl-3 portion accepted (amendment `43c4263`; PD-44 docs-first `cea970f`) | `cea970f`→`43c4263`→`1aea5ef`→`1db93ab`→`2732bb6`→`3a2aae9`(pixel staging fix)→`38a16c0`→`fafb6f5` | workspace green (CI); event_contract new 25/25; artifact_contract 16/16; codegen e2e 20→**21/21** | 104/38 → **106/38** (PD-44, two FFI exports, in-commit) | retained; twin pin v11 added (Compact/Pro) | Runs at head success (`52793308622`, `52793317397`, Android `52793317420`, Release Gates `52793317382`); report head `28381cb` all five green (`9d1df59`) |
| impl-4 (`8be7cde`; report `2cc49ff`; addendum `0005c70`) | ADR-0058 impl-4 portion accepted (amendment, docs-first, `79463c5` together with KNOWN_LIMITATIONS/UI-14) | `79463c5`→`57f63d0`→`8be7cde`→`2cc49ff`→`0005c70` | Leg A 54→**77/77**; artifact_contract 16→21; event_contract 25→**27** | 106/38 (**Δ0**) | retained; a11y Leg A suite added; pixel smoke +scenario 2/12 structural markers | `57f63d0`: pixel smoke **red** (proxy embodiment unmatched — two NodeId spellings); fixed `8be7cde` (host codec, no assertions weakened); green at `8be7cde` (both workflows), `2cc49ff` (all five incl. Android API-35), `0005c70` (all five) |
| impl-5 (this closure; folds into this report) | **No new acceptance** — closure of an already-accepted scope; ADR-0058 scope stays "accepted per implemented slices"; nothing ratified here | `0005c70` (addendum) → *(this closure commit)* | none weakened; tests unchanged by this slice (docs/audit only) | 106/38 (**Δ0**) | none narrowed; none added | to be observed at this report's head (addendum will record; claims limited to that observation) |

Frozen stages: **0 files** vs base across the whole 13D chain (verified `git diff` empty). `Cargo.lock`: workspace members only (`nexa-reactor` via 13B and `nxr-web` via 13D); zero registry entries. New in-tree crypto beyond PD-25: **none** (13D added none; the verify host uses Web Crypto `subtle.digest` for face verification — host-side browser API, not in-tree crypto).

## 6. Contract §15 acceptance criteria (13D / plan §5.13D exit gates) — honest reconciliation

| Plan exit gate | Result | Note |
|---|---|---|
| Architecture ADR | **Met** — ADR-0058/0059/0060 accepted piecewise per slice (PD-36 ratification; impl-N-scoped acceptances; no blanket closure) | piecewise acceptance is the ratified mechanism; nothing beyond the commissioned scope is accepted |
| DisplayList→Canvas golden tests | **Met** — Leg A recording-shim goldens (77/77 incl. `painter.test.mjs`) + Leg B host tests (21/21, 27/27) + byte-stable fixture corpus | CI + local (Leg A) |
| Headless CI smoke producing pixel-buffer snapshots | **Met via CI (PD-38)** — `web-pixel` job, Playwright + pinned headless Chromium; exact-integer-coordinate and whole-region assertions; scenarios 1,2,4,6,8,9,10,11,12,13; never font rasterization | **CI-authoritative only; no local pixel claim is ever made; if this job cannot provision in CI the gate is UNMET, never silently green (PD-38, and this report does not relax that)** |
| Keyboard/pointer event round-trip tests | **Met** — `event_contract` (27/27 incl. focus round trips) + scenario 12/13 CI markers + Android 9G API legs (pointer/focus/activate in emulator smoke) | CI both hosts |
| Same-source-parity smoke vs Android Canvas semantics (subset, no parity claim) | **Met, subset scope only — see §4** — no parity claim; the shared corpus does not exist (owner D5/D6); parity = identity of implementation + both-hosts CI green | **Recorded gap, not rounded up** |
| Both baselines (1.97.0 MSRV + 1.100.1) | **Met via CI** (local 1.97.0 unavailable — PyPI `rustc-bin` ships no wasm std and no rustdoc here; CI MSRV green at every recorded head; OQ-1 green incl. doc-tests) | owner-accepted delegation |
| `docs/ui/WEB_RENDERER.md` with explicit supported subset | **Met (impl-4)** — normative; linked from KNOWN_LIMITATIONS/UI-14/WEB_VIEWER family; docs link gate green | present; §1–§10 |
| Web renderer consumes 9C Layout IR + 9D Scene/DisplayList (v1 + v2) + 9E ShapedText + 9F Nav/Animation | **Mostly met — two honest footnotes:** (a) 9F's AnimationClock is consumed via the host rAF clock + scripted-clock scripted-ms; **route-transition frames are not exercised by the verify corpus** (no transition scenario; not claimed); (b) 9C/9D/9E consumption is direct and fully exercised (fixtures + CI) | footnotes stand |
| Text pipeline per ADR-0060 (fillText subset; fail-closed placeholder; CJK/emoji closed) | **Met** — closed codepoint set; ligature admission; Arabic/Devanagari/BiDi rejection fixtures + CI placeholder pixels; `metrics_id` gate; font-feature defaults record | MET |
| W3C/WAI accessibility projection per ACCESSIBILITY.md scope (labels/roles/focus/keyboard; live regions not in v0.1; `native_slots: false`) | **Met, with v0.1 limits stated** — UI-14 row; KNOWN_LIMITATIONS addendum; WEB_RENDERER.md §6; **no SR verification was performed**; no a11y parity; NFR-A11Y-01 unchanged; `OQ-A11Y-*` untouched | structurally asserted only |
| Zero frozen-crate touches | **Met** (`git diff` empty vs base, re-verified this session) | |
| Zero new external crates.io deps | **Met** (lockfile: workspace path members only; zero `source =` lines) | |
| No new in-tree crypto beyond PD-25 | **Met** | |
| Pixel gate final disposition | **Open owner decision** — CI gate is green; option-3 default (D3) unchanged in effect; the owner may re-decide for phase closure; this report pre-commits nothing | |

Unmet criteria: none that can be claimed as verification-existant; the named gaps (cross-host corpus; SR; iOS; route-transition corpus; local pixel) are recorded as gaps, not as passes.

## 7. Handoff — next commissioned sub-milestone (from plan §3; this report commissions nothing)

Per the plan §3 assumed order, **after 13D comes Priority 2 — 13E (iOS) / 13F (Desktop)**; Priority 2's other half precedes Priority 3:

- **13E — iOS pixel renderer (§5.13E; Priority 2; resource-blocked).** Requires a macOS runner + Xcode + iOS Simulator; **owner authorization of the runner is the gating dependency**; PD-9 stays in force (simulator ≠ device; no device claim, ever). **Status risk per plan: `BLOCKED-resource` until the runner exists; never reported as verified otherwise.** Exit: simulator screenshot-diff goldens, build gate, `docs/ui/IOS_RENDERER.md` with simulator-only banner, both baselines unchanged.
- **13F — Desktop renderer, Linux first (§5.13F; Priority 2; the next eligible item if 13E stays blocked).** First-step availability check is itself the gate: a Linux CI display-less smoke path (Xvfb or headless framebuffer capture) must exist or be `BLOCKED-resource`; Wayland/X11/direct-protocol choice recorded in an ADR (**no crate pre-authorized; PD-7 each**); exit: golden-frame smoke, keyboard/pointer dispatch tests, `docs/ui/DESKTOP_RENDERER.md` (Linux v1 support level; other desktop OSes `planned`).

If the owner prefers Priority 3 next (the assumed order does not forbid it): **13G** (LLVM/Cranelift; needs PD-5 revisit and full crate-tree PD-7 decisions; differential suite ≥ Backend-0 fixture count; Backend-0 remains RC backend) or **13H** (benchmark vs Flutter/Kotlin; **owner methodology sign-off required before any code**; no comparative claim ever) or **13I** (registry foundations; trust-root ADR `OQ-REG-01` + namespace policy ADR `OQ-REG-02`; loopback-only; no public service ever without a new phase). Priority 4 remainders: **13K** (A-12G-07 emulator harness fix — cheapest high-value; ≥3 consecutive API-35 input jobs green), **13L** (deny.toml unmaintained ignores — rustybuzz/ttf-parser → harfrust/skrifa; PD-7 authorization required; expiry 2027-12-25), **13M** (W11-G1/G2/G3; G4 is owner action), **13N**.

**Dependency note for any next commission:** the 13D chain lands on this branch (PR #49, OPEN, owner-only merge; recovery branch untouched; tag `v0.1.0-rc.1` unmoved). Nothing about the next sub-milestone is started, pre-approved, or partially built by this work; the owner commissions it (or not) explicitly.

## 8. Preserved registers / deferred items (unchanged by 13D)

13C impl-3 (reactor I/O futures — DEFERRED, PD-31) and impl-4 (Send codification — NOT STARTED); **13H** benchmark (deferred); **13E** (blocked-resource); **13K/13L/13M/13N** (not started); **X-29** (OPEN/BLOCKED); **E0603/E0910/B-1**; **OQ-UI-20** (DEFERRED), **OQ-INV-01** (DEFERRED/non-blocking), **OQ-A11Y-02/03/05** (untouched — no SR verification; restoration unimplemented), **OQ-TXT-03** (emoji/CJK), **OQ-RND-03** (derived preorder), **OQ-RND-07** (no scroll/gesture), **OQ-PRV-01/02/22/23**, **OQ-LAY-04/06/15**, **OQ-REG-01/02**, **OQ-ANI-03**; **PD-14** untouched; **PD-9** in force; **PD-31**; **13C-pending-future** closed scope untouched; **recovery/13c-animations-096042d-drifted** untouched; **181-vs-179 group-count discrepancy** carried verbatim (never claimed 181); **nexa-async timing flake** recorded in impl-2 §8, not chased; **Android emulator flake class** (API-35 once red at `8be7cde`, green at `2cc49ff`/`0005c70`) — class recorded; recurrence ⇒ STOP → BLOCKED; **PR #49** open; **`v0.1.0-rc.1`** unmoved; **`recovery/13c-animations-096042d-drifted`** untouched; **frozen parser/sema/HIR** untouched; **`native_slots: false`**; capability table otherwise unchanged.

## 9. Commits (13D closure, base `15229c38`)

Docs-first + slices: `fb12dcf` design · `5c11a86` ADRs (Proposed) · `126a0af` design report · `1bb7bd0` PD-36..39 · `d8bb453` ADRs accepted (impl-1 scope) · `1d2f7f4` PD-43 + lint exception · `515c6e1` impl-1 · `2f6cc31` impl-2 report-head addendum · `59f38d5` impl-2 · `28381cb` impl-3 report · `fafb6f5` impl-3 · `79463c5` impl-4 step 0 (docs-only) · `57f63d0` impl-4 · `8be7cde` impl-4 step 2 · `2cc49ff` impl-4 report · `0005c70` impl-4 report addendum · *(this closure commit)* closure + plan status line.

HARD GATE: zero commits this slice would be BLOCKED; this slice is docs/audit only (no code); one commit carries the closure report **and** the plan status line together. No force-pushes; nothing rewritten.

## 10. STOP

13D is closed as scoped and observed. **No next sub-milestone is started.** PR #49 remains open for the owner. The only claims in this report are the ones CI observed at the named heads and the local rows explicitly marked local; everything else is recorded as a non-claim or a gap. Nothing here is rounded up.

## Addendum (post-closure): CI observed at the closure head `c59c5c2`

At the closure commit `c59c5c2`, the triggered runs completed; every job is observed, nothing extrapolated:

**Push `arena/7debe82d-nexa`:** Nexa CI `52849429528` — **success** (all ten jobs: Interop example; 13D web recording-shim; OQ-1 Rust Toolchain Provisioning Gate (1.100.1); 13D wasm32 toolchain probe; Feature-enabled 13B (tls, ws, reactor); 13D web pixel smoke (CI-authoritative); MSRV floor (1.97.0); 13D web nxr-web wasm32 release build; Docs, Links & Phase 1-2 Spikes; OQ-3 Android NDK r30 Experiment 9A **skipped by design**). Nexa Release Gates `52849429498` — **success** (SBOM + checksum manifest; Workflow supply-chain hygiene; Reproducibility; Supply chain (cargo audit + cargo deny); **Sanitizers — success**, i.e. the impl-1 §7 anomaly did not recur). **PR #49 (opened before 13D began):** Nexa CI `52849440181` — **success**; Nexa Release Gates `52849440381` — **success**; **Android 9G Integration `52849440170` — success**, all six legs: Build Nexa UI for Android; Build debug APK (API 35); **API 31 Canvas pixels + 9D input**; **API 26 reports shaped text unsupported**; **API 35 Canvas pixels + 9D input**; **API 30 reports shaped text unsupported**.

This is a docs/audit-only head: `git diff --stat 0005c70..c59c5c2` = plan + report only; zero code changes, so the impl-4 `0005c70` job-level evidence (feature suites 84/134/89/158, artifact_contract 21/21, event_contract 27/27, fixtures 13/13 byte-stable) is inherited byte-for-byte by `c59c5c2` and is not re-measured here. Nothing in this report claims beyond the heads it names. **13D stays closed for the commissioned scope; Phase 13 is not closed; the next sub-milestone (13E blocked-resource / 13F gated) requires owner commission.**
