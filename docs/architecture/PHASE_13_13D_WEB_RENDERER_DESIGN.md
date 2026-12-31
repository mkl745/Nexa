# Phase 13D — Web Renderer Design (WASM / Canvas 2D)

**Date:** 2026-12-29
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge owner-only; base `15229c38d3ce5d92ba54fc4c66881ee801135687`)
**Commission:** PHASE 13 — 13D-design (Web Renderer Design). **Design-first. No implementation in this session.** Implementation slices are planned here (§12) but not started; none of the ADRs below is Accepted; no gate is removed; no frozen stage is edited.
**Normative sources:** `docs/architecture/PHASE_13_PLAN.md` §3 (assumed order), §5.13D (scope/exit gates/non-goals), §8 (Contract §15 applied), §9.3 (wasm std gating unknown — **resolved this session, §2.4/§11**); `docs/ui/RENDERING_ARCHITECTURE.md` §6–§12 (RA §6.4, §7.1–7.5, §8, §9, §11); `docs/ui/GRAPHICS_TYPOGRAPHY.md` (9E: ShapedText, §9/§10; TXT-R-01/02/03; bundled stack §4); `docs/ui/NAVIGATION_ANIMATION.md` (9F: deterministic AnimationClock, §6.2–6.3, §7); `docs/ui/NATIVE_PIXEL_RENDERER.md` (10.5i reference); `docs/ui/WEB_VIEWER.md` (10E — different artifact, untouched by this design); `docs/release/PHASE_13_DECISIONS.md` PD-15..PD-35; `reports/PHASE_13_13C_REPORT.md`; ADR-0052 (DisplayList v2); ADR-0028 (vendored rustybuzz); ADR-0051 (write-then-dispatch); ADR-0035 (Renderer-side pixel workstream).
**Status of this document:** **Proposed-only.** It authorizes nothing. Each ADR it references is **Proposed**. Execution happens, if the owner commissions it, in 13D-impl-1..N sessions with their own gates.

---

## 1. Scope (taken from plan §5.13D on disk — not substituted)

> "WebAssembly **Canvas 2D** renderer for the Nexa UI runtime (`nxr-web` or equivalent): compile target investigation **first** (`wasm32-unknown-unknown` std availability in this offline sandbox is a **gating unknown** — if the pinned toolchain lacks the wasm std, the fallback candidates are (a) `clang --target=wasm32` emitting C11-backed `.wasm` driven by a JS host, or (b) owner-authorized dependency work (wasm-bindgen/web-sys — PD-7). No decision is pre-made here). Canvas 2D drawing of the DisplayList; DOM embedding; keyboard/pointer events; headless smoke in CI (node-canvas or a DOM-shim — availability checked in the first step; absence is `BLOCKED-resource`, not a stub). Text rendering via bundled vendored shaper subset limited to the supported codepoint set (no missing-glyph substitution claims)."

- **Dependencies (plan):** owner approval of the architecture ADR (new rendering platform; scope plainly); UI runtime stable (Phase 09/10). Not dependent on 13E.
- **Exit gates (plan):** architecture ADR; DisplayList→Canvas golden tests; headless CI smoke producing pixel-buffer snapshots; keyboard/pointer event round-trip tests; same-source-parity smoke vs Android Canvas semantics where applicable (subset, no parity claim); both baselines; docs docs/ui/WEB_RENDERER.md (impl-4, not yet created) with explicit supported subset.
- **Non-goals (plan):** no accessibility parity claim; no IME/x11 claim; no release/packaging of the artifact; no claim of feature parity with any commercial web framework.
- **Plan §3 assumed order:** 13D before 13E/13F (Web first because fully CI-testable on Linux). This design keeps that assumption; the owner may revise it at any time.

This document decides: the architecture, the boundary, the text port, the input path, the a11y projection, the CI verification strategy, the toolchain, the execution order (13D-impl-1..5), and the parity scope. It does **not** start any slice.

## 2. As-is map (verified on disk this session)

### 2.1 What exists and is consumed

| Layer | Artifact | Verified facts |
|---|---|---|
| 9C Layout IR | `runtime/nexa-ui/src/layout.rs`, `layout/ir.rs` | LU fixed-point (`LU_PER_DP = 64`), integer frames; Layout IR v1 frozen (OQ-LAY-15); consumed losslessly (0D owns no schema) |
| 9D Scene + DisplayList | `runtime/nexa-ui/src/render/scene.rs`, `display_list.rs` | `list_version` 1 (v1 byte-exact) and 2 (additive: `PushTransform`/`PopTransform` saturating-add translation scopes, `PushOpacity`/`PopOpacity` permille scopes `floor(parent×child/1000)`; ADR-0052); `emit_display_list` pure; `DisplayList::to_json()` canonical (used for golden tests); **v2 hit testing inverse-maps translation scopes** (`render/input.rs: inverse_offset`); `metrics_id` carried on `DisplayListViewport` |
| 9D renderer interface | `runtime/nexa-ui/src/render/renderer.rs` | `Renderer` trait (`capabilities`/`begin_frame`/`paint`/`present`/`native_slot`); `RenderError::MetricsIdMismatch { expected, actual }` fail-closed gate exists; `lu_to_px`/`px_to_lu` exact integer §6.4 rule (floor, absolute-edge, no accumulation) |
| 9D input | `runtime/nexa-ui/src/render/input.rs` | `NormalizedInput::{Click,TextEdit,Submit,Focus}`; `hit_test` reverse-paint; v2 inverse offset; `dispatch_input` → `UiRuntime::event_dispatch`; write-then-dispatch (ADR-0051); `DispatchOutcome::ValueNotWritten` fail-closed; RA §8.1–8.5 |
| 9E text | `runtime/nexa-ui/src/text/` | rustybuzz 0.20.1 (vendored) + UAX #9/#14 (vendored); `ShapedText{metrics_id, base_dir, width,height,baseline,line_count, lines:[ShapedLine{baseline_y, advance, runs:[GlyphRun{face, script, level, glyphs:[Glyph{id,x,y,cluster}], advance}]}]}`; `metrics_id = "nexa-hb/1:"+hex(sha256(...))`; **all positions integer LU** (byte-comparable); bundled faces: 11 TTF (Noto Sans/Naskh Arabic/Devanagari/Hebrew/Thai, Regular+SemiBold; OFL), **embedded via `include_bytes!`** (no runtime FS); total font payload ≈ **788 KB**; no system-font fallback (TXT-R-01); emoji/CJK excluded (OQ-TXT-03); `DrawText` JSON carries `metrics_id`+`line_count` but **not** the glyph payload today — see §6.5 |
| 9F nav/animation | `runtime/nexa-ui/src/nav/{stack,animation}.rs` | `AnimationClock{now_ms: u64}` host-supplied integer ms; `NavStack` pure value; no platform animation delegates; deterministic (§6.2–6.3, §7 NAVIGATION_ANIMATION.md) |
| 9E graphics/theme | `runtime/nexa-ui/src/graphics/` | `TokenId` identity; `Theme::color(&TokenId) → Rgba8`; unknown token = hard diagnostic (10.5i contract); focus ring = `FocusIndicator` paint token |
| 9E a11y | `runtime/nexa-ui/src/a11y/mod.rs` | `SemanticsTree` (Role: Button/TextInput/Text/Heading/Image/ScrollView/Container); labels resolution order per A11Y §3.2; preorder focus order; `AssignOrder` over pruned tree |
| 10.5i Android pixel renderer | `docs/ui/NATIVE_PIXEL_RENDERER.md` | Reference for a native-host rasterizer of the **same** DisplayList (API 31+ `drawGlyphs`, per-glyph IDs); theme table passed alongside list; unknown tokens = hard errors; frame record metadata |
| 13C-animations (v2) | ADR-0052, `emit_display_list` | Push/Pop composition paints entering/exiting route scopes; hit-test inverse mapping landed; `list_version: 2` only when ≥1 v2 command; scopes root at route scene-root node id |
| SVG preview / 10C / 10D | `docs/ui/SVG_PREVIEW.md`, `SVG preview` | Alternative vector consumer of the same list; not a pixel renderer; unaffected |
| 10E Web viewer | `docs/ui/WEB_VIEWER.md`, `tools/nexa-preview/src/web.rs` | Read-only local HTML of preview sessions; script-free; **not** a renderer; no shared code with this design; `OQ-PRV-02` untouched |
| Workspace profile | root `Cargo.toml` | `[workspace.package] rust-version = "1.97"`, edition 2024, resolver 3; `[workspace.lints.rust] unsafe_code = "forbid"` (inherited by all workspace members — enforces the zero-new-unsafe posture mechanically) |

### 2.2 This environment (probed 2026-12-29, this session)

- **Toolchain:** 1.97.0 (`arena-rust-toolchain[all]` wheels) ships `rust-std-wasm32-unknown-unknown` — `cargo check -p nexa-ui --target wasm32-unknown-unknown --offline` → **FINISHED (warnings only: 7 ttf-parser + 1 rustybuzz, pre-existing)** — the *entire* 9C/9D/9E/9F pure-Rust pipeline compiles for wasm as-is. This **resolves the plan §9.3 gating unknown in the affirmative for 1.97.0**.
- The 1.100.1 `rustc-bin` wheels ship **no** wasm std (host-only). In CI (GitHub-hosted runners, network available) `rustup` can `targets: wasm32-unknown-unknown` for 1.100.1 (OQ-1 job already installs 1.100.1). Local authoritative verification of the wasm build therefore runs on 1.97.0 (owner-accepted MSRV posture), exactly as the MSRV job verifies 1.97.0 today.
- **`clang` is absent** (`clang: command not found`); the plan's fallback (a) (`clang --target=wasm32` C11 path) is **not available in this sandbox** and would need an owner-authorized toolchain acquisition. The design does not depend on it.
- **Node v22.22.3**, npm 10.9.8 present; npm registry reachable. **`canvas@3.2.5` install FAILS in this sandbox**: prebuild-install tried to fetch prebuilt binaries (and fell back to node-gyp, which needs nodejs.org headers — TLS unreachable: `client network socket disconnected`). `jsdom@31.3.0` is registry-visible but rasterizes nothing (no canvas backend without node-canvas). **No Chrome/Chromium binary. `playwright@1.66.1` is registry-visible but browser-download hosts are not reachable/authorized here.**
- `Cargo.lock` is workspace-only (0 registry-sourced packages); PD-7 holds (no new crates.io deps anywhere in this design without explicit owner PD-7 record).
- Disk exhaustion incident this session: the workspace target cache filled `/tmp` (100%); recovered by removing partial caches and re-using the existing full cache (`/tmp/target-1100-impl5`). Re-run: workspace **1376/0**, feature suites **84/134/89/158**, unsafe **97/37** — all match `reports/PHASE_13_13C_REPORT.md` exactly. Recorded in the design report §9.
  *(Cap corrected 2026-12-30 by PD-40: the inventory is **104/38** — this bullet records the pre-impl-1 re-check and is retained as history; see `docs/release/PHASE_13_DECISIONS.md` PD-40/PD-41/PD-42.)*

### 2.3 What does not exist (and is not pretended)

- No web renderer, no `nxr-web` crate, no `.wasm` artifact, no JS host glue in the repository.
- No Nexa-app-to-browser execution path for *generated C11 apps* (that would need a wasm C toolchain — unavailable; see §13.4). The web renderer consumes **DisplayLists**, exactly as the Android pixel renderer does.
- No npm dependency today (`package.json` absent); CI has no JS test job (Interop uses node only as an interop client).
- No pixel verification anywhere in the repo for web; 10E is preview-only and script-free by design (and stays that way).

### 2.4 Gating-unknown resolution (plan §9.3)

| Unknown (plan §9.3) | Resolution this session |
|---|---|
| Is `wasm32-unknown-unknown` std available? | **YES, in the 1.97.0 wheel** (manifest `rust-std-wasm32-unknown-unknown` present; probe build of `nexa-ui` succeeded). **NO, in the 1.100.1 rustc-bin wheel here** (host-only). CI (rustup + network) can add the component for the pinned 1.100.1. |
| Fallback (a) clang-wasm C11 | **Unavailable** (no clang). Recorded; not used. |
| Fallback (b) owner-authorized deps (wasm-bindgen/web-sys) | **Not proposed.** Design keeps zero new deps (§11); PD-7 stays intact. |
| If neither works in some future environment | Then 13D-impl stops at `BLOCKED-resource` with findings — never a stub, never a silent substitution. |

## 3. Chosen rendering architecture: **Canvas 2D + DOM native-leaf overlay** (pull architecture)

### 3.1 Candidates

| Candidate | Verdict | Rationale |
|---|---|---|
| **Canvas 2D** (chosen) | **Adopt** | Matches the plan's bounded scope ("Canvas 2D drawing of the DisplayList"); the established 10.5i Android renderer is the same class of host (imperative 2D canvas, per-command dispatcher); every MVP 4 command maps to a Canvas 2D operation (fillRect/clip via save/clip/restore; transforms via save/translate/restore; opacity via globalAlpha; text via per-cluster fillText §6; images = placeholder fill + label; focus = stroke rect). Deterministic-enough paint (geometry is LU-integer; only rasterization differs). Verifiable headless in CI with a recording shim (§10). |
| WebGL | Rejected for 13D | No layout/raster advantage for rect+clip+text; adds GL state machine, shader/attribute management, texture atlases for fonts (a new subsystem), float-precision and context-loss semantics — none of it serves NFR-LAY parity (geometry, not pixels). Post-MVP reconsideration only via a new ADR (§18 non-goals). |
| SVG/DOM as the renderer | Rejected as renderer (kept as preview) | SVG preview (10C) exists; using SVG nodes as the interactive renderer duplicates the DOM-as-renderer problems (layout thrash, event indirection, no save/clip/restore discipline, harder golden testing), and blurs the preview/renderer boundary (10E licensing of guarantees). DOM is used **only** for native leaves (§8.4) and the a11y projection (§9), never as the paint surface. |
| Hybrid Canvas+WebGL | Rejected | No subsystem needs GPU today; complexity without a gate. |
| HTML/DOM text (no canvas text) | Rejected (see §6) | Cannot place glyph IDs/positions; re-shapes; breaks TXT-R-03 and the 9E metrics contract; also cannot reproduce permille opacity scopes cleanly (it can, but the rest fails). |

### 3.2 Architecture shape — the **pull** boundary (wasm exports only)

```text
┌──────────────────────── browser / node ────────────────────────┐
│  index.html + host.js (hand-written, zero npm deps)            │
│    ├─ loads nxr_web.wasm (same origin)                         │
│    ├─ FontFace API: bundled faces (same origin, OFL)           │
│    ├─ rAF loop → integer ms; scenario fixtures                 │
│    └─ event listeners → normalized JSON                        │
└───────▲───────────────────────────────────────▲────────────────┘
        │ exports (safe, no unsafe on either side)  │ DOM events (JSON)
┌───────┴───────────────────────────────────────┴────────────────┐
│  nxr-web (Rust → wasm32-unknown-unknown cdylib, SAFE Rust)     │
│    ├─ nxr-core logic modules (host-testable; cargo test        │
│    │   on host verifies the frame protocol without wasm)        │
│    ├─ consumes 9D Scene/DisplayList (v1+v2), 9E ShapedText      │
│    │   (additive serialization §6.5), 9F AnimationClock         │
│    ├─ metrics_id gate (MetricsIdMismatch → fail-closed)         │
│    ├─ capability table: {draw_text(subset), clip, focus,        │
│    │   native_slots=false}                                       │
│    └─ emits ONE canonical artifact per frame:                    │
│        {"list_version":2, "viewport":{…},                        │
│         "commands":[…], "theme":{token→rgba8},                    │
│         "semantics":[…], "metrics_id":"…"}                        │
└──────────────────────────────────────────────────────────────────┘
```

**Why pull (JS reads, never calls into Rust mid-frame):**

1. **Zero unsafe.** The Rust side exports safe functions only; the JS side never passes pointers Rust dereferences. `#[no_mangle] pub extern "C" fn` definitions are safe to write; buffer handoff uses a `thread_local!` `RefCell<Vec<u8>>` (safe in single-threaded wasm); JS copies bytes out before the next export call. No `extern "C" {}` import blocks at all → **zero new unsafe sites by construction**; `[workspace.lints.rust] unsafe_code = "forbid"` in the new crate enforces it mechanically.
   *(Amended 2026-12-30 by PD-43: the crate cannot literally keep `unsafe_code = "forbid"` — edition 2024 makes `#[unsafe(no_mangle)]` an unsafe attribute that `forbid` MUST reject (CI-observed hard errors at `runtime/nxr-web/src/ffi.rs`). The crate instead applies the Phase 09/10.5i nexa-ui-android exception byte-for-byte: crate-local `[lints.rust] unsafe_code = "allow"` + crate-level `#![deny(unsafe_code)]` + `#[allow(unsafe_code)]` on exactly the 7 FFI export sites. Zero unsafe operations (no `unsafe {}` blocks, zero raw-pointer dereferences). Workspace `unsafe_code = "forbid"` unchanged; scanner unchanged; cap 104/38 unchanged; `runtime/nxr-web` lint status forbid → deny in `unsafe_baseline.json`.)*
   *(Errata 2026-12-30 by PD-44: the cap is **106/38** — the 13D-impl-3 `dispatch_event` boundary adds exactly two `extern_c` FFI export sites, `nxr_web_event_reserve` and `nxr_web_dispatch_event` (class bounded, disposition accepted; precedent-exact with the 7 ratified by PD-40/PD-41; revisit criterion unchanged). Zero new unsafe *operations*; the crate keeps the PD-43 scoped exception (`deny` + per-site `#[allow(unsafe_code)]` on the FFI export sites); workspace `unsafe_code = "forbid"` unchanged; scanner unchanged; crate count stays 38; forbid-class 16/38; OQ-INV-01/OQ-UI-20 untouched. See `docs/release/PHASE_13_DECISIONS.md` PD-44.)*
2. **Auditability.** One artifact (JSON) crosses the boundary per frame; it is the **same** canonical format used by existing golden tests; fixtures are diffable; determinism is byte equality.
3. **CI without a browser.** A ~150-line hand-written recording shim (a JS object implementing the Canvas API as a recorder) closes the verification loop in `node --test` — no npm packages, no network. Pixel leg is a separate, optional owner-approved CI step (§10.3).
4. **Backend swap point (RA §7.3).** The JS painter is a replaceable consumer of the JSON frame (Canvas2D painter today; a future SVG/WebGL painter is a host change, never an engine change). This mirrors 10.5i (dispatcher is platform-side) without duplicating any engine logic.
5. **Failure model.** A `metrics_id` mismatch, an unknown command, or an imbalance is a **fail-closed** error surfaced as a visible `[structural-error]` overlay / thrown host error — never a silently dropped command (RND-R-10; failure policy §12 RA).
6. **No new unsafe, no new deps, no new C.** The artifact is one `.wasm` + static assets; PD-7, PD-18 (in-spirit: zero new sites, cap stays 97/37 — not consumed; superseded by PD-40) PD-25 (no crypto added; `sha256.rs` is already in `nexa-ui::text` and is reused only inside wasm for `metrics_id` equality — it is not new in-tree crypto; web path adds none).
   *(Amended 2026-12-30 by PD-40: the cap is **104/38** — the 7 `nxr_web_*` FFI export symbols are baselined as FFI exports (PD-41, bounded/accepted). Zero new unsafe *operations*; `forbid(unsafe_code)` unchanged; scanner unchanged; scanner-refinement deferred as OQ-INV-01 (PD-42).)*
   *(Errata 2026-12-30 by PD-43: PD-40's sentence “The crate keeps `#![forbid(unsafe_code)]`” was a fact error for edition 2024 and is corrected to the Android-precedent exception — crate-local `unsafe_code = "allow"` + `#![deny(unsafe_code)]` + `#[allow(unsafe_code)]` on the 7 export sites; the crate lint status becomes `deny`. All other PD-40 content stands.)*
   *(Errata 2026-12-30 by PD-44: the 7-export boundary grows by exactly two more FFI export sites for the impl-3 event path — `nxr_web_event_reserve` (host writes the event JSON at the returned offset before the next call) and `nxr_web_dispatch_event` (consumes the staged bytes; no pointer crosses as an argument; Rust reads only its own `thread_local!` staging buffer). Cap 104/38 → **106/38**; everything else in PD-40/PD-41/PD-43 stands.)*

**Rejected boundary variant: push with JS imports (`extern "C"` Canvas calls from Rust).** Smaller JSON traffic, but it requires (i) `unsafe extern "C"` blocks in Rust (violates the zero-new-unsafe posture; would force PD-3/PD-18 review and a cap move), (ii) JS host participation in every frame (harder to fuzz/record deterministically), (iii) the Rust code paths become browser-coupled (unit tests must mock imports). Rejected. **Rejected: wasm-bindgen/web-sys** — new crates.io deps (PD-7), codegen'd glue (review surface), and it buys nothing the pull design lacks. **Rejected: C11→wasm via clang** — clang absent; would also require the whole generated-C pipeline on wasm (out of scope, §13.4).

### 3.3 Frame protocol (conceptual; exact signatures land in 13D-impl-1)

1. Host instantiates module (same origin; CSP-compatible — no `eval`; the wasm is compiled via `WebAssembly.instantiateStreaming` from a static asset).
2. Host builds a **scenario** (compiled-in Rust fixtures for verification; a future host may feed any committed tree via the same call) via the existing `nexa-ui` builder API inside wasm. The scenario id and `metrics` come from static config — **no network, no locale, no wall clock**.
3. `frame(now_ms: u64) -> ()` — builds/reuses `NavStack`/`AnimationClock`-driven transforms (§7), re-emits the DisplayList for the active commit (plus `theme`, `semantics`, `capabilities`), checks `metrics_id` equality against the wasm-side web text port, enforces v1/v2 command validity, writes the canonical JSON into the thread-local frame buffer, sets/increments a frame sequence counter.
4. Host calls `frame_artifact(out: ()) -> (ptr, len)` — or the two-step `frame_artifact_len()` + `frame_artifact_read(offset)` pattern; bytes are copied by the host; the buffer is reused on the next call. JS decodes JSON once per frame (scenes are small; `JSON.parse` is native).
5. Host paints: iterate `commands` in order; JS **never reorders/merges/skips** (§6.2 RA; JS fails closed on unknown `cmd`).
6. Events: host listener → `dispatch_event(json) -> ()` with `{kind:"click",point:{x_px,y_px},density:{num,den}}` etc. → hit-test + dispatch inside wasm (§8) → sets `dirty` → host re-frames on the next rAF tick (or synchronously in tests).
7. `frame_diagnostics() -> (ptr,len)` — counters + diagnostics (unsupported ops emitted as visible placeholders are counted, not hidden).

## 4. Reuse map — which contracts are consumed and how

| Contract | Consumed as | Changed by this design |
|---|---|---|
| 9C Layout IR (fixed-point, `LU_PER_DP=64`) | unchanged; frames flow LU → JS as raw integers; device conversion at the host boundary uses §6.4 rule (integer, absolute edges, floor) — JS receives density ratio and computes px positions itself, or receives pre-converted px rects from wasm (impl-1 pins one; both sides integer; **no float in geometry**) | none |
| 9D Scene builder | unchanged (committed tree → scene → display list, all inside wasm) | none |
| 9D DisplayList **v1** | emitted byte-identical to today's golden format (modulo §6.5 additive text payload) | none (serialization additive only) |
| 9D DisplayList **v2** (ADR-0052) | `PushTransform/PopTransform` → JS `save()`+`translate(x/64 dp, y/64 dp)`+…+`restore()` (translation only; saturating-add happens engine-side); `PushOpacity/PopOpacity` → permille multiply **engine-side** (`floor(parent×child/1000)` computed where the scope is applied; JS receives the *effective* permille per command group? — No: JS computes effective alpha by multiplying the scope stack permille, implementing the same `floor` rule; both sides implement per RA §6.2a; the cross-host golden tests (§10) pin identical effective alphas) — hit testing ignores opacity; inverse-map translation scopes for points | none |
| 9D Renderer trait / `frame_to_px` | JS painter is the web analog; trait itself stays Rust-side (native hosts use it; the web host consumes the JSON artifact directly) | none |
| 9D input (`hit_test`, `dispatch_input`) | unchanged, called from wasm `dispatch_event` export; v2 inverse offsets included | none |
| 9E ShapedText + metrics | drawn via the §6 text port (per-cluster `fillText`, subset-ruled, fail-closed placeholder); `metrics_id` gate enforced inside wasm before emission | none (additive serialization §6.5) |
| 9E theme tokens | `Theme::color` resolved **inside wasm** at frame emission (host receives resolved `Rgba8` per token, or a token→rgba8 map snapshot; impl-1 pins one; unknown token ⇒ hard diagnostic, frame aborted — 10.5i rule) | none |
| 9F NavStack / AnimationClock | consumed unchanged; `now_ms` supplied by host (rAF timestamp, floored to integer; deterministic tests call `frame(now_ms)` with scripted values) | none |
| 9B dispatch semantics | events carry through `UiRuntime::event_dispatch`; ADR-0051 write-then-dispatch for `TextEdit` (write happens in wasm); `ValueNotWritten` ⇒ fail-closed (no handler call) | none |
| 10.5i Android renderer | **reference implementation for the dispatcher contract** (command support matrix maps 1:1; both are platform-side imperative dispatchers of the same list; same fail-closed unknown-command posture) | none |
| 13C-pending-future (impl-3/impl-4) | **not consumed, not needed** (web renderer has no I/O and no async UI tasks); impl-3 DEFERRED (PD-31) — untouched; impl-4 NOT STARTED — untouched | none |
| 13C-textfield (ADR-0051) / 13C-animations (ADR-0052) | reused as-is; the v2 composition path is a 13D first-class requirement (route transitions on web paint through v2 scopes) | none |
| 13B reactor/TLS/WS | not consumed; unrelated | none |
| 10E Web viewer / `nexa preview --web` | independent; no shared code, no shared claims; OQ-PRV-02 untouched | none |
| 13H benchmark | **deferred; this design fires no benchmark and no ratio** | none |

## 5. Parity scope — which NFR-LAY-01/02 claims hold for web

| Claim (NFR-LAY / RND / RA §11) | Web status | How verified |
|---|---|---|
| Layout geometry identical for identical inputs (NFR-LAY-01) | **Holds** (same Rust code, same integer LU math, same density ratio rule; JS performs only integer/edge-px conversions of already-computed LU) | golden DisplayList fixtures → same bytes on host runner and in wasm |
| Scene structure/identity/order (RND-INV-1/2/3) | **Holds** by construction (same builder) | same golden fixtures |
| Display list determinism; canonical serialization; `list_version` rules | **Holds** | byte-compare goldens in host tests and in node shim tests |
| Density conversion exact-integer rule (§6.4) | **Holds** (integer only, absolute edges) | host unit tests + wasm parity fixture (same fixture renders identical px rects in both) |
| Command paint order; clip balance; v2 scope composition (saturating add; permille multiply floor rule) | **Holds** | recording-shim op-sequence goldens; balance validator tests |
| Hit testing: reverse-paint order; v2 inverse-map; disabled drop; ADR-0051 write-then-dispatch; fail-closed `ValueNotWritten` | **Holds** (same Rust functions) | host tests (existing) + wasm dispatch fixtures |
| NavStack/AnimationClock determinism (same input sequence ⇒ same stack/progress/list) | **Holds** | scripted-`now_ms` golden frame-sequence tests |
| Semantics tree: same roles/labels/order; focus preorder | **Holds** (same builder) | semantics JSON goldens |
| Metrics equality gate across host and producer (`metrics_id`) | **Holds** (fail-closed in wasm) | mismatch fixture → `MetricsIdMismatch` test |
| Text **position/advance exactness** within the supported subset (§6) | **Holds** (positions come from the engine; JS never re-measures) | shim goldens: emitted `fillText` args equal engine glyph positions/advances for the subset |
| Pixels/rasterization/hinting/gamma/glyph substitution | **Not claimed** (GFX-R-07) | — (documented non-claim) |
| Glyph fidelity outside the supported subset | **Not claimed** — placeholder rendered, diagnostic counted | placeholder fixtures |
| Emoji/CJK | **Not claimed** (OQ-TXT-03; not in bundled stack) | — |
| Accessibility **parity** with Android/TalkBack or any SR | **Not claimed** (plan non-goal); web projection is additive (§9) | — |
| IME/RTL editing policy, x11 claims | **Not claimed** (plan non-goal; NFR stays as recorded) | — |
| Scroll/gesture/hover/pointer-move | **Not claimed** (RA §8.5: OQ-RND-07; not modelled) | — |
| Feature parity with any commercial framework | **Forbidden claim** (Master Prompt §25 / Part VII; PD rules) | — |
| Performance/frame-time figures | **Not claimed** (13H deferred) | — |
| Release/packaging | **Not claimed** (PD-6; source-only) | — |
| Same-source parity smoke vs Android **subset** | **Plan-scoped partial**: the shared committed-scenario fixtures render identically structurally on Android (10.5i) and web; **no parity claim** beyond that subset (plan exit-gate wording) | impl-5 parity smoke (shared fixtures) |

## 6. Text pipeline choice — per-cluster `fillText`, subset-ruled, fail-closed (ADR-0060)

Android's 10.5i path can call `Canvas.drawGlyphs` with **glyph IDs** — the browser has **no equivalent**. The web text port must therefore choose between re-shaping (forbidden: TXT-R-03), inventing a rasterizer (out of scope, PD-7/PD-18), or a ruled subset.

### 6.1 Decision

**Web text renders only the runs whose shaping is cluster-local over the supported codepoint set, by drawing each engine cluster's source string with the bundled face at the engine glyph position:**

- For every `GlyphRun` in the emitted JSON (§6.5), classify **each cluster independently**: the cluster is web-renderable iff every codepoint is in the supported set (Latin/Greek/Cyrillic letters, ASCII digits/punctuation, common symbols — closed list pinned in impl-1) **and** the shaping context cannot differ from a standalone string (true for scripts without contextual joining/BiDi interaction: Latin-family only in v0.1) **and** the produced glyph IDs are reproducible from the cluster string by the browser's shaping of that same face (in practice identity for non-ligature clusters; ligature clusters draw the full cluster string e.g. `"fi"`, and the browser shapes it to the same ligature — same face, same features, cluster-local → deterministic match).
- Any run failing the rule (Arabic/Hebrew/Devanagari/Thai contexts, BiDi paragraphs, combining marks at boundaries, unmappable codepoints) renders as the display list's `TextPlaceholder` (reason `"web-unsupported-script"`) — a **visibly distinct** placeholder + a diagnostic; never a substitute, never tofu, never an empty box (RND-INV-11; TXT-R-08).
- **Positions/order/clip/baseline/advances always come from the engine** (integer LU); the painter never calls `measureText` for layout feedback; measurement output is used only to *detect* browser drift in the optional debug mode (§10), never to adjust geometry.
- `faces` are loaded once per frame set via `FontFace` with the same bytes the engine shaped with (same origin, `OFL.txt` shipped in the artifact); unknown/absent face ⇒ hard diagnostic at frame start (10.5i rule), frame refused.
- `metrics_id` mismatch ⇒ frame refused (`RenderError::MetricsIdMismatch`); the web text port's metrics id **is** the engine's (`nexa-hb/1:<sha256>`); a hand-built mismatch fixture pins the refusal.

### 6.2 What this preserves and what it does not

**Preserves:** layout parity (advances/baselines identical — engine-computed); clip/transform/opacity semantics; face fidelity (bundled); fail-closed behavior; deterministic replay; zero new deps; zero unsafe.

**Does not claim (honest non-claims):** glyph substitution *internal to* a cluster on exotic OpenType features; BiDi reordering (engine outputs visual-order runs — web draws in given order, correct); complex scripts (all → placeholder in v0.1); kerning **across** cluster boundaries (engine advances govern: correct by construction); subpixel/hinting/gamma (GFX-R-07); font fallback beyond the bundle.

**Alternatives considered:** (A) whole-string `fillText` — rejected (re-wrap/re-bidi risk; no per-line isolation); (B) per-glyph codepoint draw — rejected (ligature glyphs have no single codepoint; breaks on every `fi`); (C) DOM/HTML text — rejected (§3.1); (D) engine-side raster masks — rejected (new rasterizer subsystem; PD-7/PD-18; out of scope); (E) accept Android `drawGlyphs`-class fidelity as the bar and declare web text unsupported entirely — rejected as worse: it forfeits the Latin common case the plan's exit gates exercise.

### 6.3 Direction & RTL

`base_dir: Rtl` paragraphs: run visual order is engine-produced; web draws runs in order; RTL text *runs* inside the supported set (Hebrew excluded v0.1 → placeholder). LTR-only in v0.1; RTL UI needs its own commission (recorded honestly).

### 6.4 Accessibility-tree text

The hidden a11y layer (§9) carries the **full string**, never per-glyph fragments — screen readers see words.

### 6.5 Required additive serialization extension (payload only; `list_version` unchanged)

Today `DrawText` JSON omits glyphs. impl-1 adds, additively:

```json
{"cmd":"draw_text", …, "lines":[{"baseline_y":LU,"advance":LU,
  "runs":[{"face":N,"script":"Latin","level":0,"advance":LU,
    "glyphs":[{"id":N,"x":LU,"y":LU,"cluster":N}]}]}]}
```

- Additive fields only; older commands byte-identical; `list_version` stays 1/2 per v2 rules; the existing golden byte-tests are updated in the same impl PR to include the new fields (documented, not weakened).
- The extension is engine code (`nexa-ui::render::display_list::write_command_json`) — **not** a frozen stage; impl-1 carries it.
- Theme table snapshot ships in the same artifact (`{"theme":{"MO_SURFACE":"rgba8 hex",…}, "theme_id":…}`) — resolved inside wasm; 10.5i's "host receives list + theme; recorded theme identity" rule applies identically.
- Semantics JSON projection (§9) ships alongside (same artifact; `semantics_version: 1`).

## 7. Navigation & AnimationClock consumption (deterministic timing)

- The host owns the clock **source**, never the clock **model**: `requestAnimationFrame(ts)` → `now_ms = floor(ts)` (u64); test drivers call `frame(now_ms)` with scripted step lists (the pattern 9F mandates; Android uses Choreographer, headless tests use synthetic steps).
- rAF timestamps are **presentation-only**; no geometry derives from wall time except via the integer `now_ms` fed into `AnimationClock` — same input sequence ⇒ identical bytes everywhere (§5).
- **No delegation to browser animation machinery**: no CSS transitions, no Web Animations API, no `element.animate`, no SMIL — any such call is a conformance bug, pinned by review + shim assertions. 9F `step_animations` produces active transforms; the engine emits v2-scoped DisplayLists; the painter does `save/translate/globalAlpha/restore`.
- Idle behavior: when `step_animations` returns empty and nothing is dirty, the host **stops** requesting rAF (zero busy-loop; 9F §6.3); rAF restarts on dirty/event/animation-active.
- Frame pacing is **not claimed** (RA §11.1); only the deterministic per-tick math is claimed (permille progress, integer lerp) and verified by scripted-clock goldens.
- Route transitions use the v2 commands exactly as 13C-animations emits them (scopes root at route scene-root node id, translation `offset_y_lu = 0`).

## 8. Input & hit-testing

### 8.1 Scope of the input set (UI-2027, unchanged)

`Click`, `TextEdit{value}`, `Submit`, `Focus{focused}` — nothing else. Pointer move/hover/scroll/gestures are **not** modelled (RA §8.5; OQ-RND-07); `TextField` editing on web is host-assisted only through native leaves (§8.4) and the same four kinds.

### 8.2 Path

```text
DOM event ──▶ host.js normalize (kind, px point, density num/den — integers only)
          ──▶ wasm dispatch_event(json)
                ├─ px→LU (px_to_lu, integer §6.4 inverse)          [engine fn]
                ├─ hit_test(list, x, y)  (reverse paint; v2
                │   inverse_offset for enclosing translation scopes) [existing]
                ├─ hit disabled → dropped + a11y notified            [existing]
                └─ dispatch_input → event_dispatch (ADR-0051          [existing]
                     write-then-dispatch; ValueNotWritten → drop)
          ──▶ dirty flag → host re-frames (same/next rAF tick)
```

- Coordinate conversion happens **inside wasm** (JS passes raw px ints + density ratio); no float anywhere on the engine side.
- Click resolved against display list *n* is dispatched against committed render *n* (RA §8.4) — unchanged.
- Keyboard: `Tab`/`Shift-Tab` move focus in **preorder of focusable nodes** (derived order; OQ-RND-03 unchanged); `Enter`/`Space` on a focused `Button` ⇒ `Click`; `Escape` — **not** mapped (no back semantics on web; recorded); `TextEdit` flows from the native leaf `<input>` proxy (§8.4) — never from raw keydown text assembly (no IME policy exists; NFR/IME non-goal preserved).
- Focus: `FocusEvent` on change; `FocusIndicator` painted by canvas ring (9E form, paint token resolved engine-side); focus does not change geometry (RND-INV-10).
- No bubbling; innermost interactive target; unmounted target discarded (stale check inside wasm against the current scene).

### 8.3 Disabling

`disabled` semantics identical to engine defaults (no dispatch; a11y informed); `aria-disabled="true"` on the a11y projection (§9).

### 8.4 Native leaves (`PresentNativeLeaf`)

`native_slots: false` on the web renderer — **native leaves are DOM elements the host owns**, positioned absolutely over the canvas at the engine rect (never resized — RND-R-11), `TextField` ⇒ `<input>` proxy (uncontrolled; engine owns geometry; host owns editing mechanics), secret inputs included; activation events (`click`/`keydown` Enter/Space) collapse into `Click` for a focused `Button` proxy button when native semantics are wanted — v0.1 scope: **DOM proxy only for `TextField`; `Button` stays canvas-painted + a11y-projected** (a proxy button is a legal later addition, noted not scheduled).

`PresentNativeLeaf` in the command stream therefore maps to: validate kind/rect, ensure the matching DOM proxy exists at that rect, else **hard diagnostic** (fail-closed, frame aborted) — mirroring 10.5i's "refuse rather than resize". If a proxy cannot be established (kind unsupported in v0.1: e.g. any future native slot kind), the command renders a labelled placeholder and the counter increments (never silently dropped).

### 8.5 Hit testing and opacity

Opacity never gates hits (RA §6.2a); translation scopes do (inverse-mapped, existing code); clips gate hits (existing code).

## 9. Accessibility tree projection (Semantics IR → ARIA) — additive, no parity claim

- The frame artifact carries `semantics` (projection of `SemanticsTree`: `{role, label, disabled, focused, focusable, focus_order}` per semantic node; `Container` root-anchor excepted as recorded in A11Y §3.2/§3.5 and `a11y/mod.rs`).
- Host maintains a **visually-hidden** ARIA layer (absolute, `clip`/`visually-hidden` styles, `aria-hidden` **false** on it and **true** on the canvas itself): one element per semantic node; roles mapped 1:1 (`button`→`role="button"`, `text_input`→`role="textbox"`, `text`→`role="text"` (or static text node), `heading`→`role="heading" aria-level="1"`, `image`→`role="img"`, `scroll_view`→`role="region"` + `aria-label` if any, `container`→structural group).
- Labels resolve in A11Y §3.2 order (a11y_label → label/placeholder/content); missing label on interactive node ⇒ engine diagnostic (RND-INV-9) — unchanged; web surfaces the same diagnostic.
- Focus management: DOM `focus()` on the element whose node is `focused` in the artifact; `blur` mirrors back via `Focus{focused:false}` only when the focused node loses DOM focus (no synthetic focus stealing); tab order = `focus_order` (preorder); `aria-disabled` mirrors `disabled`.
- Live regions: **not in v0.1** (no announce vocabulary exists; inventing one is out of scope).
- Non-claims (plan §5.13D non-goals): no SR verification was performed (no NVDA/VoiceOver/TalkBack session); no parity with any platform a11y behavior; no NFR-A11Y-01 wording change; `OQ-A11Y-*` untouched; mapping is a host-side projection owned by `nxr-web`'s docs (docs/ui/WEB_RENDERER.md (impl-4, not yet created), impl-4).

## 10. CI verification strategy (headless, Linux) — three legs (+one blocked)

### 10.1 Leg A — node recording-shim golden op tests (zero deps; this sandbox **and** CI)

- `tests/web/`: hand-written ~150-line `RecordingCanvas` implementing the exact Canvas 2D surface the JS painter uses (`fillRect`, `save/restore`, `translate`, `globalAlpha`, `clip`, `fillText`, …), recording `[op, args…]` into an array.
- `node --test` asserts: (i) op sequence equals golden for shared committed-scenario fixtures (the same fixtures the Android verify-app uses, where applicable); (ii) clip/transform/opacity balance; (iii) unknown command ⇒ thrown fail-closed error (and the frame overlay path); (iv) metrics_id mismatch ⇒ frame refused; (v) **determinism**: two runs over the same input produce byte-identical recorded streams; (vi) hit-test round trips (click at fixture point ⇒ `Dispatched`; disabled ⇒ dropped; stale target ⇒ discarded).
- Runs on the existing Interop job's node (ubuntu-latest ships Node) or a new `13D web (recording-shim)` job — zero npm installs; fully offline. **This leg alone satisfies the plan's "headless smoke" bar for functional verification and is fully greenable in this sandbox.**

### 10.2 Leg B — host-side Rust unit tests (no wasm required)

- runtime/nxr-web (impl-1, not yet created) keeps all logic in plain modules (frame artifact encode/decode, capability table, per-frame validation, event normalize/dispatch glue) behind `#[cfg(not(target_arch = "wasm32"))]`-friendly APIs so `cargo test --workspace` on 1.97.0/1.100.1 exercises them natively (no emulator, no browser). The wasm cdylib is a thin shell over the same modules.
- The workspace gate story is unchanged: fmt/clippy/workspace/feature suites/both baselines apply to the new crate like every other member; unsafe stays **forbidden** by workspace lints.
  *(Amended 2026-12-30 by PD-43: the nxr-web crate carries the Phase 09/10.5i nexa-ui-android lint exception (crate-local `unsafe_code = "allow"` + `#![deny(unsafe_code)]` + `#[allow(unsafe_code)]` on exactly the 7 FFI export sites); zero unsafe operations; every other member keeps `forbid`.)*

### 10.3 Leg C — pixel-buffer snapshot leg: **BLOCKED-resource here; owner decision required (13D-D3)**

Plan exit gate: "headless CI smoke producing pixel-buffer snapshots."
This sandbox cannot produce them: `node-canvas` fails to install (prebuild download fails TLS to nodejs.org headers path; `prebuild-install` → `node-gyp rebuild` unreachable), no browser exists, and browser-download CDNs are out of reachable/authorized hosts. `jsdom` provides no rasterizer.

Options for CI (owner sign-off needed for either; **not** adopted by this design silently):

1. **CI `node-canvas@3.2.5`** as a devDependency of a new `tests/web/package.json` (GitHub runners have network; prebuilds exist for linux-x64 glibc Node 22) — pixel hashes compared against committed goldens (deterministic under `Skia` version pin; risk: Skia pixel drift across upgrades → pin and re-baseline deliberately; owner reviews snapshot diffs in PRs).
2. **CI Playwright + Chromium headless** (npm + browser download, ~120–300 MB) — true browser engine; heavier; best fidelity for the a11y/ARIA leg too; same pinning discipline required; fetch policy recorded in the workflow (with owner sign-off; this sandbox still cannot run it — CI remains the authoritative observer, as with Android emulator legs).
3. **Skip pixel claims entirely in v0.1** (golden ops + host parity only) — honest, but the plan's exit gate is then recorded **unmet**; allowed only by owner decision in the closure report.

**Default for this design: option 3 until the owner commissions 1 or 2.** The exit gate is not rounded up; `BLOCKED-resource` is the recorded status of the pixel leg.

### 10.4 What runs where

| Check | This sandbox | CI (GitHub, network) |
|---|---|---|
| Host unit tests, workspace suites, both baselines | ✅ observed | ✅ (existing jobs) |
| wasm build (`cargo check/build --target wasm32-unknown-unknown`) | ✅ observed (1.97.0; §2.2) | ✅ via rustup target on 1.100.1 (new job proposed in impl-1) or 1.97.0 leg |
| Recording-shim goldens (Leg A) | ✅ (node present) | ✅ (runner node) |
| Pixel snapshots (Leg C) | ❌ BLOCKED-resource (this section) | owner decision D3 |
| Docs link gate | ✅ (CI job `Docs, Links & Phase 1-2 Spikes` green at `7ce5feb`) | ✅ |
| Unsafe inventory 104/38 (errata 2026-12-30, PD-40; was "97/37 re-checked this session") | ✅ 104/38 ratified by owner (PD-40); gate enforced at 104/38 | ✅ existing gate |

*(Errata 2026-12-30 by PD-44: this row's figure is historical; the gate is enforced at **106/38** since PD-44 (2026-12-30, 13D-impl-3 commission), which ratifies the two `dispatch_event`-boundary FFI export sites enumerated there. Everything else in the table stands.)*

## 11. WASM toolchain boundary (ADR-0059) — zero new dependencies

### 11.1 Decision

- Target: **`wasm32-unknown-unknown`**, `cdylib` crate **runtime/nxr-web (impl-1, not yet created)** (workspace member; inherited `unsafe_code = "forbid"`, rust-version 1.97, edition 2024).
  *(Amended 2026-12-30 by PD-43: workspace `unsafe_code = "forbid"` stands everywhere except this crate, which applies the Android-precedent scoped exception — see PD-43; zero unsafe operations; `runtime/nxr-web` lint status `deny`.)*
- Toolchain: **1.97.0 wheel locally** (it is the only local toolchain with the wasm std — probe §2.2) and **CI via rustup `targets: wasm32-unknown-unknown` on the pinned 1.100.1** (or a 1.97.0 wasm CI leg — either is fine; the MSRV job already proves 1.97.0 builds the workspace; the wasm job reuses that). `rust-toolchain.toml` pin **unchanged**; OQ-1 gate untouched.
- **No `wasm-bindgen`, `wasm-pack`, `js-sys`, `web-sys`, `console_error_panic_hook`, or any other new crate.** The boundary is raw exports (`#[no_mangle] pub extern "C" fn …` — safe to define) + `thread_local!` buffer + JS `WebAssembly` API. `wasm-bindgen` would be proposed only as a future owner-signed ADR (PD-7), not here.
- **Binary size:** hello-world probe was ≈1.6 MB debug; the real artifact is expected at **≈2–5 MB** unoptimized, ≤ **1.5 MB** with `opt-level = "s"`/`lto` if the owner approves a release profile for the web target (workspace profile edit = additive, impl-4 decision) — **Estimate, measured in impl-1**; fonts add 788 KB; artifact budget proposed **≤ 8 MiB** total (aligns with the 64 MiB artifact ceiling).
- **Panic posture:** panics abort (engine policy); a wasm trap is unrecoverable by design — the host shows a labelled `[structural-error]` overlay (fail-visible); frame-path panics are forbidden by review + tests (same posture as RA §7.1/§12). No `catch_unwind` on wasm.
- **Memory:** single `memory` export; buffer handoff per §3.3; no shared memory, no threads (`wasm32-unknown-unknown` has no threads); no SIMD reliance (may enable later behind a flag — not claimed).
- **Determinism:** no `SystemTime`, no `rand`, no locale, no threads; all inputs enumerated in §3.3; two hosts → byte-identical artifacts.

### 11.2 Vendored payload & licensing

Fonts ship as-is (OFL 1.1 — `vendor/fonts/noto/OFL.txt` already covers redistribution; the artifact embeds the same bytes). No other assets. If font subsetting is ever proposed, it needs its own measurement + owner note (not in v0.1; sizes already acceptable).

### 11.3 What this explicitly avoids

PD-7 violations; `unsafe` (forbidden); C toolchains; Node-gyp/native builds; new registries; network at runtime; CSP-incompatible patterns (`eval`, `new Function`); inline-script requirements (external host.js; script-src 'self' compatible with a strict CSP mirroring 10E's posture on the artifact host page).

## 12. Execution order (13D-impl-1..5) — dependencies and handoffs

| Slice | Content | Frozen | ADR(s) | Gates / evidence | Depends on |
|---|---|---|---|---|---|
| **impl-1** | runtime/nxr-web (impl-1, not yet created) crate (safe Rust): frame artifact encode/validate/decode, capability table, metrics_id gate, additive DisplayList JSON glyph payload (§6.5, additive only; existing goldens updated in the same PR, documented), host-side unit tests (Leg B); wasm cdylib shell; **CI job `13D web (recording-shim)`** (node, zero deps; Leg A); `cargo check/build --target wasm32-unknown-unknown` leg on 1.97.0 local + proposed 1.100.1 CI rustup leg; golden fixtures for FillRect/Clip/FocusIndicator/TextPlaceholder/native-slot-fail-closed/v2 transform+opacity balance | **NONE** | ADR-0058 (accepted first) + ADR-0059 | workspace 1,376/0→(+N) additive; feature suites unchanged (158/0); unsafe **104/38** (PD-40; 7 FFI export sites, PD-41); wasm probe job green (observed); artifact builds; shim goldens green; **no pixel claim** | 13D closure of this design (owner ratifies ADRs) |
| **impl-2** | Web text port (§6): per-cluster subset classifier (closed codepoint set; fail-closed placeholder), `FontFace` loading from artifact, drawText painter path; metrics_id equality enforcement end-to-end; text fixtures incl. ligature cluster cases, BiDi rejection, Devanagari placeholder; Compact/Pro twin equivalence ride-along | **NONE** | ADR-0060 | same baselines; glyph-position goldens (subset); mismatch fixture refused; placeholder diagnostics counted | impl-1 |
| **impl-3** | Input + DOM embedding: `dispatch_event` export (hit test incl. v2 inverse offsets, ADR-0051 write-then-dispatch), rAF→`now_ms` host clock, scripted-clock determinism goldens, `TextField` DOM proxy (never resize), Tab/Enter/Space semantics, stale-target discard | **NONE** | ADR-0058 | event round-trip tests (Click/TextEdit/Submit/Focus); determinism suite; native-leaf fail-closed; IME explicitly out | impl-1 (+ impl-2 for text events) |
| **impl-4** | a11y projection (§9): semantics JSON projection; ARIA shadow layer; focus sync (DOM focus ↔ artifact); docs/ui/WEB_RENDERER.md (impl-4, not yet created) with explicit supported subset; `UI_CAPABILITY_INVENTORY.md` row (additive; machine-check stays green); KNOWN_LIMITATIONS additive lines (limitations list §5/§6.2 non-claims) | **NONE** | ADR-0058 | docs link gate; UI inventory check green; both baselines; node-shim a11y assertions | impl-3 |
| **impl-5 / closure** | Parity smoke vs Android shared fixtures (structural subset, **no parity claim**); pixel leg **only if D3 approved** (node-canvas or Playwright; else recorded BLOCKED-resource); closure audit; PHASE_13_13D report; plan status line | **NONE** | closure | Contract §15 for the sub-milestone; PR/tag untouched | impl-1..4 |

Per-slice rules inherited from the milestone pattern: each re-verifies baselines first; each lands behind its ADR's acceptance; none touches frozen stages; none widens CI beyond its declared legs; no force-push; PR #49 merge stays owner-only; no release/marketing/comparative claims anywhere; impl-3/impl-4 (13C I/O futures, Send docs) stay deferred/unstarted — **this track never references them as items to do**.

## 13. Dependencies, boundaries, and handoffs

### 13.1 Upstream dependencies (satisfied)

13C-pending-future closed at `6230ded` (this session's audit; `7ce5feb` closure addendum); 13B closed at `4ef362a`/`82a9086` (reactor opt-in; PD-19; PD-17 kqueue blocked); 13C-textfield (ADR-0051) and 13C-animations (ADR-0052, DisplayList v2) closed — both consumed as-is. 9C/9D/9E/9F stable (Phase 09/10). `nexa-ui` full pipeline compiles to wasm32 today (probe, §2.2).

### 13.2 Explicitly not dependencies

13C-pending-future impl-3 (reactor I/O futures — DEFERRED, PD-31) and impl-4 (Send codification — NOT STARTED); 13H (benchmark — deferred; no claim fired here); 13E (iOS — PD-9 BLOCKED-resource); 13F (Desktop — not scheduled); 13G (LLVM — own ADR/PD-5 revisit); 10E web viewer (independent); `pnpm`/JS toolchains (none required).

### 13.3 Frozen stages

**NONE.** Web renderer is runtime/consumer layer; all edits live in runtime/nxr-web (impl-1, not yet created) (new), `runtime/nexa-ui` (additive serialization only, impl-1), `tools/` (test harness), `docs/`, `.github/workflows/ci.yml` (one job, impl-1). Any discovery forcing a parser/sema/HIR edit ⇒ **STOP → BLOCKED** + a new narrow freeze-lift ADR (PD-11/PD-14); none is anticipated (the display list, not source syntax, is the interface).

### 13.4 The app-runtime boundary (honest, prominent)

13D renders **DisplayLists**; it does **not** execute Nexa apps in the browser. A web *player* for arbitrary Nexa programs would require compiling the generated C11 to wasm — which needs clang/wasi-sdk (**absent**) or an owner-commissioned Rust re-embedding of the app runtime (a different, large workstream). Neither is in this scope; both would be their own commission; neither is pre-committed. The verifiable deliverable is the renderer + verify-page scenarios (compiled-in Rust fixtures, exactly the Android verify-app pattern).

### 13.5 Ownership of artifacts

runtime/nxr-web (impl-1, not yet created) is host-agnostic (wasm + browser + node for tests). The generated bundle is **not** published (PD-6/PD-1; source-only RC); docs/ui/WEB_RENDERER.md (impl-4, not yet created) (impl-4) documents the subset for source consumers; any future packaging (e.g. npm upload) is a separate, owner-gated decision.

## 14. Exit-gate reconciliation (plan §5.13D)

| Plan gate | Design answer | Where |
|---|---|---|
| Architecture ADR | ADR-0058 (Proposed; owner acceptance before impl-1) | §3 |
| DisplayList→Canvas golden tests | Leg A recording-shim goldens + host goldens | §10.1, §12 |
| Headless CI smoke producing pixel-buffer snapshots | **BLOCKED-resource in this sandbox; owner decision D3 required** (node-canvas prebuild fails TLS; no browser; jsdom has no rasterizer); not rounded up | §10.3 |
| Keyboard/pointer event round-trip tests | impl-3 dispatch fixtures (Click/TextEdit/Submit/Focus; Tab/Enter/Space; ADR-0051 path) | §8, §12 |
| Same-source-parity smoke vs Android Canvas semantics (subset, no parity claim) | Shared committed-scenario fixtures with 10.5i dispatcher expectations; subset only; **no parity claim** | §5, §12 (impl-5) |
| Both baselines | 1.100.1 1376/0 (176 groups) re-verified this session; 1.97.0 via CI MSRV (owner-accepted) + local fmt/clippy clean (13C close-out) | report §1 |
| docs/ui/WEB_RENDERER.md (impl-4, not yet created) with explicit supported subset | impl-4 obligation; includes the §6.2 non-claims and §10.3 blocked leg | §12 |

Text rendering via bundled vendored shaper subset limited to the supported codepoint set (no missing-glyph substitution claims) — **satisfied by design (§6)**; full support claims are never made.

## 15. Risks and honest unknowns

1. **Browser shaping drift within the supported subset.** Mitigated by drawing *cluster strings* (not codepoint atoms) so the browser shapes the same units the engine did, and by a metrics-equality gate; residual drift risk exists (e.g. platform OpenType feature defaults) → goldens assert exact recorded args, and impl-2 includes per-engine feature-defaults documentation; any drift discovered ⇒ affected run class moves to placeholder (fail-closed), never silently accepted.
2. **`requestAnimationFrame` timestamp semantics.** Mitigated: clock source isolated in host.js; all tests use scripted clocks; rAF only sequences frames.
3. **Artifact size growth.** Mitigated by measurement gate (impl-1) with the ≤8 MiB proposal; if exceeded → stop and report, no silent subsetting (PD-7/owner).
4. **`metrics_id` includes shaper/font-scale versions** — any bundled-face update changes the id; goldens must be regenerated on font bumps (by design; TXT-R-05).
5. **CI wasm leg on 1.100.1 via rustup** depends on runner network and rustup availability — observed reliable on GitHub-hosted runners; fallback = 1.97.0 wasm wheel leg (it has the std; OQ-1 job proves it installs). Owner picks in D2.
6. **Pixel leg D3 may stay blocked** indefinitely — acceptable only with owner's explicit closure-report recording (§10.3 option 3); parity of *operations* is still fully verified.
7. **`PresentNativeLeaf` kinds beyond TextField** (future media/canvas embeddings) — out of scope; fail-closed in v0.1.
8. **`A11y` focus model on web** diverges from Android by construction (DOM focus vs TalkBack focus order semantics) — documented; no claim beyond "DOM-focusable, tabindex-ordered, labelled".
9. **wasm trap on panic** is unrecoverable in-tab; host surfaces overlay; repeated traps ⇒ full-page reload suggestion text only (no auto-reload policy claimed).
10. **Dual-baseline doctest posture** (1.97.0 lacks rustdoc) unchanged; web crate avoids doctests that require them (no doctests in the frame path until 1.100.1 covers).
11. **`Cargo.lock` normalization** (PD-7/PD-13): no dep changes; lockfile stays byte-identical (verified this session; stays that way through design-only work).
12. **`unsafe_code = "forbid"` inheritance** — if impl ever needs an exception, that's a PD-18/PD-3 disposition + cap math, or the code doesn't land. Forbidden is the default and the design relies on it.
    *(Amended 2026-12-30 by PD-43: the one exception that landed is the Android-precedent lint exception for the wasm FFI exports — crate-local scoped `unsafe_code = "allow"` + `#![deny(unsafe_code)]` + per-site `#[allow(unsafe_code)]` on exactly the 7 FFI export sites; no unsafe operations; PD-40's `forbid` wording for this crate is corrected; cap 104/38 unchanged; see PHASE_13_DECISIONS.md PD-43.)*
    *(Errata 2026-12-30 by PD-44: the same exception now covers exactly 9 FFI export sites (7 + `nxr_web_event_reserve` + `nxr_web_dispatch_event`); cap **106/38**; no unsafe operations; see PHASE_13_DECISIONS.md PD-44.)*

## 16. Registers preserved (this design changes none)

PD-2 (safe-subset wording), PD-11 (freeze default; allowlist NONE everywhere here), PD-14 (F-12D-04 Medium; no interaction), PD-19 (blocking default), PD-17 (kqueue design-only/unverified), PD-25 (in-tree SHA-1 in `text/sha256.rs` is pre-existing for metrics identity; this design adds none; Poly1305/ChaCha20 untouched), PD-7 (zero deps; lockfile untouched), PD-16/24 (TLS scope untouched), PD-27 (CI feature job as-is), PD-1/PD-6 (source-only; no publication), PD-9 (A-12G-07 device flake open; no device claim), PD-31 (impl-3 DEFERRED), PD-15..PD-28 (13B) untouched, PD-30/32..35 (13C) untouched, E0603/E0910/B-1 (unchanged), RC tag `v0.1.0-rc.1` (`9d9814b`, annotated tag object → unchanged), PR #49 (not merged), recovery branch (untouched), OQ-UI-20 (DEFERRED), OQ-UI-21/22/23, OQ-RND-01..10 (untouched; this design adds no OQ resolution), OQ-TXT-03 (emoji/CJK not claimed), OQ-A11Y-* (untouched), OQ-LAY-04/06/15 (untouched), 13H (deferred), 13C-textfield/animations (closed, untouched), 13B (closed, untouched), `recovery/13c-animations-096042d-drifted` (untouched).

## 17. What this design does not claim

No pixel parity (any host), no accessibility parity, no screen-reader verification, no IME/RTL editing, no scroll/gesture input, no app-runtime-in-browser, no publication/packaging, no performance or comparative figure, no device claim, no feature parity with any framework, no new OQ resolution, no ADR acceptance, no gate removal, no implementation.

## 18. Open questions for the owner (pre-impl-1 sign-off)

- **D1 — Ratify ADR-0058** (Canvas 2D + DOM native-leaf overlay; pull boundary; JS painter; zero deps; pixel leg default = option 3). Without this, impl-1 does not start.
- **D2 — Ratify ADR-0059** (wasm32-unknown-unknown; 1.97.0 local + CI rustup leg on 1.100.1 or 1.97.0 wasm CI leg; no wasm-bindgen/web-sys; ≤8 MiB artifact proposal; release `opt-level="s"` proposal for impl-4 if wanted).
- **D3 — Pixel-snapshot CI leg**: pick (1) node-canvas devDependency, (2) Playwright+Chromium (heavier; also unlocks ARIA DOM assertions), or (3) explicitly record option 3 in the impl-5 closure report (gate unmet). This single decision gates the plan's pixel exit gate.
- **D4 — Ratify ADR-0060** (per-cluster `fillText` subset; fail-closed placeholder; no cross-boundary kerning claim; font-feature defaults documentation obligation in impl-2).
- **D5 — docs/ui/WEB_RENDERER.md (impl-4, not yet created) location/owner**: new doc owned by the web track (proposed); also confirm `UI_CAPABILITY_INVENTORY.md` additive row is wanted in impl-4 (proposed yes).
- **D6 — Verify-page fixtures location** (`tests/web/fixtures/` proposed) and whether the Android verify-app should switch its shared fixtures to the same files (optional; out of this scope unless owner wants it).
- **D7 — PD suggestions to record** (same pattern as PD-29..31): **PD-36** 13D scope ratification (Option pull/Canvas2D/zero-dep), **PD-37** web text port subset + placeholder rule, **PD-38** CI web job shape + Leg C disposition. Recording happens with the owner's ratification, not silently.
- **D8 — Confirmed non-change**: 13C impl-3/impl-4 remain deferred/unstarted; nothing here reopens them (confirm explicitly).
- **D9 — Artifact budget** (≤8 MiB) and **font subsetting** stance (no subsetting in v0.1 proposed) — confirm.
- **D10 —** Confirm that the plan §5.13D "node-canvas or a DOM-shim" clause is satisfied by **Leg A (recording shim) + D3-either-way**, or whether you want an additional `DOM-shim` leg (e.g. jsdom-based structure tests, no rasterizing) — proposed: A is sufficient for v0.1; a jsdom leg adds nothing measurable and is not proposed.

## 19. Normative registers & pointer summary

Plan §5.13D/§9.3 (this document); RA §6–§12; 9E §9–§10; 9F §6–§7; A11Y semantics; ADR-0028/0051/0052/0035; PD-7/PD-11/PD-14/PD-17/PD-18/PD-19/PD-25; `reports/PHASE_13_13C_REPORT.md`; `reports/PHASE_13_13B_REPORT.md`; `docs/ui/WEB_VIEWER.md` (boundary kept); `docs/release/UI_CAPABILITY_INVENTORY.md` (impl-4 obligation); `tools/release/ui_inventory_check.py` (must stay green); PR #49.

**STOP.** This document authorizes no implementation. Next step: owner decisions D1–D10 (next commission), then ADR acceptance (each Proposed → Accepted in its own impl session), then 13D-impl-1.
