# PHASE 09 — Consolidated Summary (9A–9J + Closure)

- **Phase:** 09 — Nexa UI Engine and Mobile Platform
- **Consolidated:** 2026-12-19 (audit session `arena/54a23819-nexa`; supersedes no
  report — this is an index/summary; the authoritative records are the linked files)
- **Primary status (Contract §15):** **`INCOMPLETE`** — the mandatory criterion
  *"a real Nexa UI application builds and runs on a verified Android environment"*
  is unmet (OQ-3). Closure: `reports/PHASE_09_REPORT.md`.
- **Audit cross-reference:** `reports/PROJECT_AUDIT.md` (baseline re-verified:
  910/0/0 exact match; CI status upgraded to *observed failing*).

## 1. Status per workstream (one line each; details in linked reports)

| WS | Sub-milestone | Delivered | Status | Reports |
|---|---|---|---|---|
| 1–2 | **9A** (Parts 1–6) | UI language (Compact+Pro), desugaring, C ABI tree, Rust `nexa-ui` host, UI codegen via MIR ops | Complete w/ documented Core debts | `PHASE_09_PART1..6_REPORT.md` (+ `PART4/5_CLEANUP`) |
| 2 | **9B** (9B0–9B6B) | Reactive state (`replace/with/update/set/get_clone` per-op bounds), deps/dirty marking, re-render schedule + execution, erased handlers/hooks (ADR-0020), provisional `ui::run`, instance task scopes + `ui::spawn` (ADR-0022), async lowering | Complete; **9B.1g blocked**; 9B.5b/9B.6b limitations | `PHASE_09_9B0..9B6B_REPORT.md` (~25 files incl. diagnostics/probes) |
| 3 | **9C** | Integer `LU` fixed-point layout engine, Layout IR v1, `TextMeasureLog` | Complete (host-verified) | `9C_DESIGN/IMPL_REPORT.md` |
| 4 | **9D** | Value-based `Scene`/`DisplayList`, hybrid `Renderer` trait, clip-aware hit-test + input dispatch (ADR-0024) | Complete (structural; no pixels) | `9D_DESIGN/IMPL_REPORT.md` |
| 5 | **9E** | Vendored `rustybuzz` text pipeline + 10 Noto faces (ADR-0025/0028), paint tokens/themes (ADR-0026), `SemanticsIr` v1 (ADR-0027) | Complete w/ documented non-parity | `9E_DESIGN/FOLLOWUP/IMPL_REPORT.md` |
| 6 | **9F** | Deterministic `NavStack` + `RouteId` state preservation, integer-permille `AnimationClock` (ADR-0029) | Complete | `9F_DESIGN/IMPL_REPORT.md` |
| 7 | **9G** | Android lifecycle mapping, manifest/Gradle generation (env-only signing), `android-9g.yml` CI workflow | **Partial — CI observed FAILING (audit F-02)** | `9G_REPORT.md` |
| 8 | **9H** | iOS/desktop/web architecture & feasibility | Complete (design only) | `9H_REPORT.md`, `docs/ui/IOS_AND_OTHER_PLATFORMS.md` |
| 9 | **9I** | Mobile MVP headless e2e (multi-screen nav, lists, forms, injected-completion network, a11y basics, Android scaffold) | Complete (headless prototype; not a device app) | `9I_REPORT.md`, `examples/mobile_mvp_9i/` |
| 10 | **9J** | Headless perf measurements (release, x86_64), device coverage matrix | Complete (host-only; device blocked) | `9J_REPORT.md`, `runtime/nexa-ui/tests/mobile_perf_9j.rs` |

## 2. Tests progression (re-verified in the audit session)

| Point | Result | Harnesses |
|---|---|---|
| Pre-9D baseline (`f275d5a`) | 891 / 0 / 0 | 73 |
| After 9D | 900 / 0 / 0 | 73 |
| After 9F | 905 / 0 / 0 | 73 |
| After 9G | 908 / 0 / 0 | 73 |
| After 9I | 909 / 0 / 0 | 74 |
| After 9J / audit re-run | **910 / 0 / 0** | **75** |

Accepted environment limitation (everywhere recorded, cause re-verified): **28
rustdoc-limited doctest targets** fail to launch (`rustdoc` absent from the PyPI
Rust 1.97.0 wheel). Aggregate command: `cargo test --workspace --offline
--no-fail-fast`.

## 3. ADRs / decisions of Phase 9

| ADR | Decision | Status |
|---|---|---|
| ADR-0020 | Erased escaping closures for handlers/hooks | Accepted |
| ADR-0021 | Composed props + empty-pager guard (incl. E0412-in-codegen Q1) | Accepted |
| ADR-0022 | Async-fn lowering + `ui::__spawn` emission (incl. the one frozen-stage exception) | Accepted |
| ADR-0023 | Layout model (integer `LU`) & cross-host parity scope | Accepted |
| ADR-0024 | Value-based Scene/DisplayList, hybrid presentation | Proposed |
| ADR-0025 | Shared HarfBuzz (rustybuzz) text pipeline | Proposed |
| ADR-0026 | Runtime theme tokens; **no source style syntax** (branding deferred) | Proposed |
| ADR-0027 | Semantics IR beside Layout IR | Proposed |
| ADR-0028 | Vendored pure-Rust `rustybuzz` shaper closure (`vendor/text-shaper`) | Proposed |
| ADR-0029 | Value-based `NavStack` + deterministic integer animation timing | Proposed |

Note: ADR-0024..0029 remain **Proposed** — formal acceptance is a Phase 10
prerequisite (closure §16).

## 4. Documented limitations (canonical list: `docs/release/KNOWN_LIMITATIONS.md`)

- **Pending-future gap (9B.6b):** every Nexa-source `await` completes on first poll.
- **`Handler::new_async`** gated (E0801, `nxr-async` profile); node-holding `take` types unregistered (9B.6a-pin).
- **Per-op state bounds:** `get`/`update` Copy-only; non-`Copy` `set/replace/with/get_clone` for tested non-enum shapes only; enums/Option/Result E0920-gated; arenas are process-lifetime (not "leak-free").
- **Text/graphics:** no platform fonts, no image decode, no vector runtime draw, no emoji/CJK (OQ-TXT-03), placeholder themes (OQ-GFX-02/03/04); cross-host text/layout bit-parity **unverified** (NFR-LAY-01/01b).
- **A11y:** model-level only; no device/screen-reader verification; `TextField` value never reaches semantics (OQ-RND-05).
- **Provisional `ui::run`** (blocking, one root, no input-free tick — OQ-UI-21 open).
- **E0412 borrow-across-element-sites check lives in the C emitter**, not sema (frozen).
- **Doctests:** 28 rustdoc-limited targets (environment).

## 5. Blockers / OQs at closure (updated with audit evidence)

| Group | Open IDs | Blocks Phase 10? | Audit update (2026-12-19) |
|---|---|---|---|
| Android | **OQ-3**, 9G packaging/signing/TalkBack | Device scope only | **android-9g.yml observed failing 4/4 (F-02)** |
| UI/runner | OQ-UI-19..23 (derived state, async state, `ui::run` shape, inspector transport, fixture codec) | No (21 partly) | unchanged |
| Layout | OQ-LAY-03/04/06/07/08/10–14 | Partly (scroll/flex defaults) | unchanged |
| Rendering | OQ-RND-04/05/07/10 | No | unchanged |
| Text/GFX | OQ-TXT-03, OQ-GFX-02/03/04 | No | unchanged |
| Nav/Anim | OQ-NAV-01..06, OQ-ANI-01..04 | No | unchanged |
| Platform | OQ-PLAT-01..03 (iOS/macOS runner) | iOS scope only | unchanged |
| **CI health (new)** | Audit **F-01** (ci.yml invalid since `7228214614`), **F-03/04/05** (fmt/clippy/link gates red) | **Yes — verification of Phase 10 merges** | NEW in audit |

## 6. Core debts (preserved, unresolved — separate projects, explicit approval needed)

1. Non-Copy enum **double-free** (match binding lowering; confirmed `Option`/`Result` gap — `9B1D_OPTION_RESULT_PROBE`).
2. **Partial-move** double-free (drop-flag defect; codegen E0920 workaround).
3. **Reassignment leak** (blocks 9B.1g non-Copy `State::update`).
4. **`.clone()` E0801** (MIR lowering gap).
5. **Owned-event temporary leak** (generated closures don't consume moved args).
   Plus: formatting diffs (91 headers + fmt metadata breakage F-03), flaky
   `nexa-http::concurrent_clients_are_all_served` (not reproduced in audit).

## 7. CI / Android verification state (audit-corrected)

- **Committed:** `ci.yml` (docs/spikes, 1.100.1 gate, MSRV 1.97, interop, manual
  android-exp-9a) and `android-9g.yml` (JDK 17, SDK 35, NDK 28.0.12433566,
  Rust 1.97 + Android targets, `cargo check` ×2 + `android::tests`).
- **Observed (2026-12-19 audit):** `ci.yml` has been an **invalid workflow file**
  for 88+ consecutive runs since 2026-12-17T09:59 (dotted job id
  `msrv-floor-1.97`) — **zero jobs ran for the whole 9B.5b–9J stretch**;
  `android-9g.yml` ran 4× and **failed every time** at the Android cross-check
  step (exit 101; toolchain/target wiring suspected, root cause unverified).
  Local re-execution of gate content: build/tests ✓, interop ✓, smoke ✓;
  fmt ✗ (F-03), clippy ✗ (F-04), links ✗ (F-05), doctests ✗ (environment).
- **Still unverified:** real APK/AAB build, signing, emulator/device launch,
  Canvas/View rendering, TalkBack. Frozen parser/sema/HIR verified untouched in
  9D–9J (content compare; single documented 9B.5b exception earlier).

## 8. Phase 10 handoff (closure §20, audit-confirmed)

- **Proceeds now:** TUI preview, SVG preview, web viewer, Studio core, agent
  state-inspector API (schema ready; transport = OQ-UI-22 is Phase 10 design
  work) against verified 9C/9D/9E/9F APIs.
- **First task should be CI restoration (audit F-01 → F-03/04/05)** so Phase 10
  merges are verified — 9D–9J were not.
- **Deferred on Android/OQ-3 (and F-02):** device-accurate preview, APK
  verification, TalkBack/VoiceOver, device perf.
- **Separate explicit approval:** Core debts (§6) and formal acceptance of
  ADR-0024..0029.

**Phase 9 remains `INCOMPLETE` until a real Nexa UI app builds and runs on a
verified Android environment. No Phase 10 work has been started.**
