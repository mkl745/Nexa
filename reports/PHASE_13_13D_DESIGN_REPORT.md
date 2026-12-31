# Phase 13D — Web Renderer Design Report (13D-design session)

**Date:** 2026-12-29
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge owner-only; base `15229c38d3ce5d92ba54fc4c66881ee801135687`)
**Commission:** PHASE 13 — 13D-design: Web Renderer Design (WASM/Canvas). **Design + ADR-drafting only; no implementation; no ADR accepted; no gate removed; zero frozen-stage edits.**
**Normative sources:** `docs/architecture/PHASE_13_PLAN.md` §3 (assumed order), §5.13D, §8, §9.3; `docs/architecture/PHASE_13_13D_WEB_RENDERER_DESIGN.md` (the design); `docs/decisions/ADR-0058-web-renderer-canvas2d-pull.md`, `ADR-0059-wasm-toolchain-boundary.md`, `ADR-0060-web-text-port-per-cluster.md` (all **Proposed**); `docs/release/PHASE_13_DECISIONS.md`; `reports/PHASE_13_13C_REPORT.md`; plan §9.3 (gating unknown).
**Status:** **13D DESIGN COMPLETE; implementation NOT started.** STOP after this report; 13D-impl-1 requires owner decisions D1–D10 (design §18).

## 2. Primary status (honest, Contract §15)

**INCOMPLETE — design delivered, gates unmet by construction.** This is a design-only session: the sub-milestone 13D has **not** entered implementation, and none of its exit gates can be met yet. The plan §5.13D exit gates carry these exact states after this session:

| Plan exit gate | Status |
|---|---|
| Architecture ADR | **Design delivered (ADR-0058 Proposed); not accepted** — owner acceptance is required (D1). |
| DisplayList→Canvas golden tests | Not started (impl-1/impl-2; designed, §10.1/§12). |
| Headless CI smoke producing pixel-buffer snapshots | **BLOCKED-resource** — node-canvas install fails here (prebuild/header TLS unreachable; observed §9); no browser present; jsdom rasterizes nothing; Playwright browser CDN not reachable/authorized here. **Owner decision D3 required** (node-canvas or Playwright in CI, or explicitly record the gate unmet). NOT rounded up. |
| Keyboard/pointer event round-trip tests | Not started (impl-3; designed §8). |
| Same-source-parity smoke vs Android Canvas semantics (subset, no parity claim) | Not started (impl-5; designed, §5/§12). |
| Both baselines | **Met at this head** — 1.100.1: workspace **1376/0 (176 groups)** (re-run this session, WS-EXIT=0); 1.97.0: CI MSRV job authoritative (owner-accepted) + local fmt/clippy posture from 13C close-out unchanged; feature suites **84/134/89/158** (re-run this session); unsafe **97/37** (re-checked). |
| docs/ui/WEB_RENDERER.md (impl-4, not yet created) with explicit supported subset | Not started (impl-4 obligation). |

No §15 completion is claimed for 13D. Nothing here closes 13D; closure is a separate commission after impl-1..5.

## 1. Baselines (re-verified this session at `7ce5feb`)

| Suite | Result |
|---|---|
| `cargo test --offline --workspace` (1.100.1, `RUSTDOCFLAGS` recipe) | **1376 passed / 0 failed** (176 `test result: ok` lines, all `0 ignored`; `WS-EXIT=0`; `/tmp/ws_13d2.log`). Matches `reports/PHASE_13_13C_REPORT.md` exactly. |
| feature suites (1.100.1): `nexa-http --features {reactor, ws, tls, tls,ws,reactor}` | reactor **84/0**, ws **134/0**, tls **89/0**, tls+ws+reactor **158/0** |
| `python3 tools/security/unsafe_inventory.py --check` | **97 sites / 37 crates** — OK |
| Frozen stages vs `82a9086` | **0 files** (`compiler/nexa-parser|sema|hir`) — held (docs-only session) |
| `Cargo.lock` | **byte-identical** vs `82a9086` (no dependency work; PD-7/PD-13 hold) |
| Toolchain probes | 1.97.0 wheel: `cargo check -p nexa-ui --target wasm32-unknown-unknown` → **FINISHED** (warnings only, pre-existing); wasm std manifest present. 1.100.1 `rustc-bin` wheels: **no wasm std** (host-only) — CI rustup leg proposed (ADR-0059). `clang`: absent. Node v22.22.3 present; npm reachable; `canvas@3.2.5` install fails (see §2); no Chrome/Chromium. |

Baseline mismatch vs the 13C closure report: **none** (1376/0/176; 84/134/89/158; 97/37). One environmental note: the first workspace re-run this session hit **disk exhaustion** in `/tmp` (fresh target dir); recovered by removing partial caches and re-using the existing full cache; the failed run's partial artifacts were deleted; the successful re-run is the figure above. Recorded in §9.

## 3. Design summary (pointer: the design document is normative)

- **Chosen architecture:** **Canvas 2D + DOM native-leaf overlay**; WebGL/SVG rejected (§3.1). The **pull** (command-buffer) boundary: wasm exports safe functions only; per frame emits one canonical JSON artifact `{list_version, viewport, commands[+additive DrawText glyph payload], theme, semantics, metrics_id}`; a hand-written JS painter (no npm deps) interprets commands in order and fails closed on unknown kinds; native leaves are absolutely-positioned DOM proxies (v0.1: `TextField` only). **Zero new crates.io deps; zero new unsafe sites** (workspace `unsafe_code = "forbid"` inherited; no `extern "C"` imports).
- **Reuse:** 9C LU fixed-point + exact-integer density rule §6.4 (edge-absolute, floor); 9D DisplayList v1+v2 (saturating-add translate scopes; permille opacity `floor(parent×child/1000)`); 9D hit testing (reverse paint, v2 inverse-offset) unchanged inside wasm via `dispatch_event`; 9E ShapedText (rustybuzz, bundled Noto, embedded `include_bytes!`, `metrics_id` = `nexa-hb/1:<sha256>`) with the **metrics-equality gate** (mismatch ⇒ frame refused); 9F NavStack/AnimationClock with host-supplied integer `now_ms` (rAF floored; scripted clocks in tests; no CSS/WAAPI/SMIL delegates); 9B/ADR-0051 write-then-dispatch unchanged (ADR-0051); 10.5i Android renderer is the dispatcher reference (fail-closed unknown-command rule); 10E web viewer is an independent artifact (untouched).
- **Text pipeline choice (ADR-0060):** per-cluster Canvas `fillText` over a closed **Latin/Greek/Cyrillic LTR** subset at engine positions; cluster strings (e.g. ligatures) drawn as-is; any run outside the subset → labelled `TextPlaceholder` + diagnostic (fail-closed, RND-INV-11/TXT-R-08); no measurement feedback; no font substitution; ligature/cross-cluster kerning **positions** are engine-driven; glyph substitution fidelity and BiDi/complex scripts are explicit non-claims.
- **Input:** DOM → JS normalize (integer px + density ratio) → wasm `dispatch_event` (px→LU in wasm) → existing 9D hit test incl. v2 inverse offsets → ADR-0051 dispatch; `TextEdit` write-then-dispatch fail-closed; keyboard: Tab order (derived preorder), Enter/Space ⇒ Click; TextField edits arrive only via the DOM proxy (no raw key assembly; no IME — plan non-goal preserved); scroll/gestures/hover not modelled (OQ-RND-07).
- **A11y:** Semantics IR → hidden ARIA layer (roles 1:1; labels per A11Y §3.2; `aria-disabled`; DOM focus sync; preorder tab order); canvas `aria-hidden`; **no parity claim, no SR verification** (plan non-goal); mapping is host-side, additive.
- **CI verification:** Leg A — node recording-shim golden op tests (zero deps; this sandbox **and** CI; sufficient for v0.1 functional sign-off); Leg B — host-side Rust unit tests (same logic, native `cargo test`); Leg C — pixel-buffer snapshots **BLOCKED-resource here; owner D3** (node-canvas@3.2.5 fails to install — observed; exit gate NOT met, not rounded up); docs link gate stays green (CI job).
- **WASM toolchain (ADR-0059):** `wasm32-unknown-unknown`, `cdylib`, new runtime/nxr-web (impl-1, not yet created) (safe Rust); local 1.97.0 wheel (ships the std — probe observed), CI via rustup target on pinned 1.100.1 (or a 1.97.0 wasm CI leg — D2); `rust-toolchain.toml` unchanged; no wasm-bindgen/web-sys/wasm-pack; raw safe exports; `thread_local!` buffer handoff; artifact budget proposal ≤8 MiB (D9); panic = trap → labelled `[structural-error]` overlay; reproducibility (`--locked --release` two-build hash compare) to be recorded in impl-1 (not claimed now).
- **Execution order:** impl-1 (crate + boundary + Legs A/B + additive serialization payload + CI shim job) → impl-2 (text) → impl-3 (input/DOM + scripted-clock determinism) → impl-4 (a11y projection + docs/ui/WEB_RENDERER.md (impl-4, not yet created) + UI_CAPABILITY_INVENTORY row) → impl-5 (parity smoke subset + closure; pixel leg only if D3 approved). Each re-verifies baselines; each behind its ADR's acceptance; none touches frozen stages.
- **Parity scope:** structural/deterministic claims hold (geometry LU, command order/bytes, v2 composition, density conversion, hit-test order, dispatch semantics, NavClock determinism, semantics order, metrics gate); pixels/hinting/gamma/glyph substitution/a11y platform behavior **not claimed**; no comparative/performance language anywhere.
- **Dependencies:** 13C closure (`6230ded`, addendum `7ce5feb`) is the only Phase-13 dependency; 13C impl-3/impl-4 NOT consumed; 13H deferred; 13E PD-9 blocked; 13F unscheduled; app-runtime-in-browser descoped and recorded (design §13.4).

## 4. New ADRs (all **Proposed**; none accepted; per-ADR exact frozen allowlist)

| ADR | Title | Frozen allowlist | PD relationship | Owner decisions |
|---|---|---|---|---|
| **0058** | Web renderer — Canvas 2D + DOM native-leaf overlay; pull boundary; JS painter | **NONE** | PD-7 not triggered (zero deps); PD-11 unchanged; PD-18 untouched (Δ0 unsafe); PD-25 unchanged | D1 (accept ADR-0058), D3 (pixel leg), D5 (WEB_RENDERER.md ownership), D6 (fixtures), D10 (jsdom leg? no proposal) |
| **0059** | WASM toolchain boundary — wasm32-unknown-unknown; raw safe exports; no new crates | **NONE** | PD-7 unchanged (zero deps; lockfile byte-identical); PD-13 holds; PD-18 Δ0; `unsafe_code = "forbid"` inherited | D2 (CI leg choice), D9 (artifact budget/profile) |
| **0060** | Web text port — per-cluster `fillText` subset; fail-closed placeholder | **NONE** (additive `nexa-ui` serialization payload in impl-2; non-frozen) | PD-25 untouched; OQ-TXT-03 preserved; TXT-R-03/08 honored by construction | D4 (accept ADR-0060), D7 (PD-36..38 records) |

No ADR is Accepted; acceptance happens inside future impl sessions (pattern: 13B/13C). No PD is recorded by this session (owner records PD-36/37/38 with D7 ratification if wanted). No existing ADR is edited except **index bookkeeping in `docs/decisions/README.md`** (missing rows 0047–0052 added with on-disk statuses; ADR-0056 row corrected from "Proposed" to "Accepted — impl-2 scope only" to match its file; ADR-0058/0059/0060 rows added as Proposed) — additive, factual, no content moved.

## 5. New-deps proposal (for owner sign-off — nothing is added)

**None proposed.** Explicitly **not** proposed anywhere in this design: wasm-bindgen, web-sys, js-sys, wasm-pack, serde/serde_json (canonical JSON is hand-written in-tree), node-gyp toolchains, or any npm dependency. The only tooling consideration is the **optional Leg C** (pixel snapshots): if the owner picks option 1 (`node-canvas@3.2.5` devDependency) or option 2 (Playwright + Chromium, ~120–300 MB download) for a future CI job, that is an owner-gated workflow decision recorded in D3 — not a repository dependency and not landed by this session; in this sandbox both are unusable (§9), so Leg C remains `BLOCKED-resource` unless the owner commissions it for CI. `Cargo.lock` is untouched.

## 6. Unsafe cap delta

**Δ0 — expected and required.** New crate inherits `unsafe_code = "forbid"`; no `extern "C"` imports exist in the pull boundary; JS host contains no Rust unsafe; JS recording shim contains no unsafe; font/metrics stack already audited; `unsafe_inventory.py --check` re-run this session: **97 sites / 37 crates**. No PD-3 disposition needed; no cap extension proposed. If impl discovers a need, the rule is **STOP → BLOCKED** + new narrow ADR + PD-3/PD-18 record (design §11, ADR-0059 §9).

## 7. Frozen stages

**Frozen allowlist: NONE — in every ADR and in this session.** Zero edits to `compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir` (verified: `git diff 82a9086..HEAD -- <frozen paths>` = 0 files; this session adds docs/ADRs only). Any future slice discovering a frozen need ⇒ **STOP → BLOCKED** + freeze-lift ADR (PD-11); none is anticipated (the DisplayList, not source syntax, is the interface).

## 8. Preserved OPEN OQs / PDs / non-claims

- OPEN OQs: OQ-UI-20 (DEFERRED), OQ-UI-21/22/23, OQ-RND-01/02/03/04/07/08/10, OQ-TXT-03, OQ-A11Y-*, OQ-LAY-04/06/02(resolved-by-ADR-0025)/15, OQ-PRV-02 — **all unchanged**; this design resolves none (D8/D10 confirm; design §18).
- PDs: PD-2 (safe-subset wording), PD-7 (zero deps), PD-9 (A-12G-07 open), PD-11 (allowlist NONE), PD-13, PD-14 (F-12D-04 Medium; no interaction), PD-16/24 (TLS), PD-17 (kqueue blocked), PD-18 (97/37; Δ0), PD-19 (blocking default), PD-25 (no new in-tree crypto; `text/sha256.rs` pre-existing, reused unchanged), PD-27, PD-29..PD-35 (13C; untouched), PD-1/PD-6 (source-only; no publication), PD-12 — **all preserved**; suggested new records PD-36/37/38 are **owner-gated (D7), not recorded**.
- 13C-pending-future: impl-3 DEFERRED (PD-31), impl-4 NOT STARTED — not reopened, not referenced as to-do. 13B closed — untouched. 13C-textfield/animations closed — untouched. 13H deferred (no benchmark fired). 13E PD-9 blocked. 13F unscheduled. `recovery/13c-animations-096042d-drifted` untouched; tag `v0.1.0-rc.1` (`9d9814b`, annotated tag) unmoved; PR #49 unmerged.
- Non-claims (everywhere in this session): no pixel parity, no a11y parity, no SR verification, no IME/RTL, no scroll/gestures, no app-runtime, no packaging, no comparative/performance language, no release claims, no feature parity with any framework.

## 9. Environment events (recorded for reproducibility)

- **Disk exhaustion in `/tmp`** (first workspace re-run this session, `WS-EXIT=101`): the fresh target dir plus 10 GB of stale per-session target caches filled the volume (`/` at 100%). Recovered: removed `/tmp/target-1100-13d` (6.2 GB, partial), `/tmp/target-97-clippy`, `/tmp/target-wasm-probe`, `/tmp/combined2.tar.zst`, `/tmp/rust-dl` (node-gyp/npm leftovers remain); re-ran the suite against the existing full cache (`/tmp/target-1100-impl5`): **1376/0, 176 groups, WS-EXIT=0**. No repository files were affected; no /tmp content is required for the record.
- **wasm probes**: hello-world `probe.wasm` built with 1.97.0 (1.6 MB debug); `nexa-ui` wasm check passed (5.95 s); 1.100.1 has no wasm std; the 1.97.0 wheel is the local wasm authority; CI rustup leg proposed (ADR-0059 §2).
- **node-canvas failure evidence** (for D3's honesty): `npm install canvas@3.2.5` → `prebuild-install` → `node-gyp rebuild` → `fetch of https://nodejs.org/download/release/v22.22.3/node-v22.22.3-headers.tar.gz` failed (TLS/Client network socket disconnected). jsdom 31.3.0 installs conceptually but carries no rasterizer. No Chromium present. Nothing was worked around.
- `/tmp` toolchains survived from the 13C close-out session (1.97.0 at `/tmp/arena-rust-installed`, 1.100.1 at `/tmp/rust100`); no reinstall was needed.

## 10. Path/filename consistency

New paths only: `docs/architecture/PHASE_13_13D_WEB_RENDERER_DESIGN.md` (this commission's required name), `docs/decisions/ADR-0058-web-renderer-canvas2d-pull.md`, `docs/decisions/ADR-0059-wasm-toolchain-boundary.md`, `docs/decisions/ADR-0060-web-text-port-per-cluster.md`, `reports/PHASE_13_13D_DESIGN_REPORT.md` (this file). Existing conventions followed (`PHASE_13_<SUB>_DESIGN.md` / `ADR-NNNN-slug.md` / `reports/PHASE_13_<SUB>_*_REPORT.md`). No variant filenames; index rows added to `docs/decisions/README.md`; `docs/architecture/PHASE_13_PLAN.md` §5.13D carries one additive status bullet (no technical change).

## 11. Owner decisions needed before impl-1 (from design §18, restated)

**D1** accept ADR-0058 · **D2** accept ADR-0059 + pick CI wasm leg (1.100.1 rustup target vs 1.97.0 wasm leg) · **D3** pixel-snapshot CI leg (node-canvas devDep / Playwright+Chromium / record option 3 unmet) · **D4** accept ADR-0060 · **D5** docs/ui/WEB_RENDERER.md (impl-4, not yet created) ownership + UI_CAPABILITY_INVENTORY row · **D6** shared fixture location (`tests/web/fixtures/` proposed; sharing with Android verify-app optional) · **D7** record PD-36/37/38 (scope ratification / web text port / CI web job + Leg C disposition) if wanted · **D8** confirm 13C impl-3/impl-4 stay deferred/unstarted · **D9** artifact budget ≤8 MiB + no font subsetting in v0.1 (or approve) · **D10** confirm Leg A suffices for v0.1 (no jsdom leg proposed).

## 12. Handoff

**13D-impl-1 (owner commission required)** — crate runtime/nxr-web (impl-1, not yet created) + boundary + Legs A/B + serialization payload + CI shim job. **Do NOT start.** Phase 13 remains open; 13E (PD-9) and 13F remain blocked/unscheduled; 13H remains deferred; tag and PR #49 unmoved; recovery branch untouched.
