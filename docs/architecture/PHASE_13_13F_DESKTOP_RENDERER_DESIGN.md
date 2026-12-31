# PHASE 13F — Desktop/Linux Renderer Design (display-less feasibility + ADRs)

**Date:** 2026-12-31 (UTC)
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Commission:** PHASE 13 — 13F-design: desktop/Linux renderer, design-first; availability check in scope; ADR-0061..0063 (Proposed only); no implementation.
**Normative for:** the design intent. Nothing here is accepted; implementation is a separate owner commission (13F-impl-1…N). Frozen stages: **NONE**.
**Status:** Design + feasibility check complete (this document + `reports/PHASE_13_13F_DESIGN_REPORT.md`). **No code was written. Nothing is claimed beyond the feasibility evidence below and recorded CI at the heads named in the report.**

## 1. Scope (taken from plan §5.13F on disk — not substituted, not invented)

Plan §5.13F (read 2026-12-31 at `d2526ee`) bounds 13F:

- **Scope (bounded).** Linux desktop renderer v1: *software-drawn framebuffer to a window*. Design ADR must choose among: direct X11 via raw protocol bytes, Wayland via `libwayland` FFI (needs system lib; availability check in first step), or a minimal winit-class shim — **no crates pre-authorized; every candidate needs PD-7 or zero-dep FFI**. Wayland vs X11 pick recorded with reasons; macOS/Windows explicitly out of scope for this sub-milestone.
- **Dependencies.** Linux CI with a display-less smoke path (Xvfb or headless framebuffer capture; availability verified first or `BLOCKED-resource`). UI runtime stable.
- **Exit gates.** ADR; golden-frame smoke on the headless display; keyboard/pointer dispatch tests; both baselines; docs: `docs/ui/DESKTOP_RENDERER.md` (Linux v1 support level; other desktop OSes explicitly `planned`).
- **Non-goals.** No Wayland/X11 parity claim; no packaging (deb/rpm/AppImage out of scope); no GPU claim (software framebuffer only).

This design follows that scope exactly. Where the plan is silent and a decision is required, the decision is **proposed in an ADR** (ADR-0061..0063) with alternatives — nothing silently resolved, nothing accepted.

## 2. As-is map (verified on disk this session)

- The 9C/9D/9E/9F engine is pure Rust + vendored deps, embedded fonts, integer LU math, deterministic DisplayList v1+v2 (ADR-0052), Semantics IR, focus preorder, tab order. Both existing dispatchers (`runtime/nexa-ui-android`, `web/tools+nxr-web`) are thin: they interpret the list, never compute layout, never re-measure text.
- `runtime/nexa-ui-android` proves the native-host pattern: Rust crate → C-ABI `staticlib`/`cdylib` → host Activity → logcat marker `NEXA_UI_OK` + Bitmap capture + CI on four API legs. Desktop analogue: Rust crate → host binary (no JNI) → stdout marker (`NEXA_DESKTOP_OK`) + framebuffer dump + CI under `xvfb-run`.
- `tests/web/fixtures/` (13 committed goldens) and the Android verify app exist; **no shared Android↔desktop fixture corpus exists** (same D5/D6 condition that bounded 13D parity) — this design does not assume one; any shared corpus remains a separate owner decision.
- Bundled Noto faces (`vendor/fonts/noto/`, 10 TTFs ≈ 796 KB, sha256-bound, `include_bytes!`, fallback order in `runtime/nexa-ui/src/text/fonts.rs`) are reusable byte-identically by a desktop crate (`include_bytes!` again — one corpus, three hosts).
- Local environment this session: **no cargo/rustc** (PyPI `rustc-bin` wheels not consulted for a build that must not happen; design needs no build); **no display-server binaries** (`Xvfb`/`weston`/`Xorg`/`Xwayland` absent); **no** libEGL/libgbm/libwayland/libxkbcommon; **no** dev headers; not root (uid 1001); `apt` unusable (frontend lock permission denied; `deb.debian.org` TLS EOF). Present: `libX11.so.6` 2:1.8.4, `libxcb.so.1.1.0`, `libXext.so.6` (MIT-SHM), `libfontconfig`, `libfreetype` (present but **not** proposed for use — NFR-LAY-02/ADR-0063 Alternative A). Full command/output log: report §4.
- CI reality (`ubuntu-latest`): GitHub `actions/runner-images` release notes list **xvfb 2:21.1.x in both the 24.04 and the upcoming 26.04 images** ([runner-images ubuntu slim 20261021](https://github.com/actions/runner-images/releases/tag/ubuntu-slim/20261021.31), [ubuntu26 20260927](https://github.com/actions/runner-images/releases/tag/ubuntu26/20260927.149)) — i.e. `xvfb-run` is available on the runners our workflows already use, with no repository change. A `weston --backend=headless` path would need `apt-get install weston` in the job (sudo available) but is unverified here and is **not** the chosen path (ADR-0061 §alternatives).

## 3. Chosen rendering architecture (per ADR-0061/0062/0063)

**Software (CPU) framebuffer → MIT-SHM blit to an X11 window. One window. One process. Single UI thread.**

```
committed tree ──(9C layout)──► Layout IR ──(9D build_scene/emit_display_list)──► DisplayList v1|v2
        │                                                                        │
        │  (9E shapes via vendored rustybuzz; unshaped subset → placeholders)   │
        ▼                                                                        ▼
  TextPipeline (engine-owned, metrics_id-stamped)                      dispatcher (desktop painter)
                                                                          │
                                        FillRect/Clip/Transform/Opacity ▼
                                        (hand-written integer rasterizer) RGBA framebuffer Vec<u8>
                                        (swash coverage blits for DrawText) │
                                                                              ▼
                                                        X11: window + MIT-SHM put (fallback: XPutImage)
                                                                              ▼
                                                    CI evidence: dumped PNG + SHA-256 vs committed golden
```

Key invariants (all reused, none weakened): ordered command interpretation; metrics-id equality gate; balanced scopes or frame fails visibly; no measurement feedback; engine integers only; `native_slots: false`; no platform layout ever; no GPU anywhere.

## 4. Reuse map — which contracts are consumed, and how

| Contract / substrate | Consumed as | Desktop delta |
|---|---|---|
| 9C Layout IR (`layout_committed`) | in-process call; re-run on `ConfigureNotify` resize with the new root viewport (deterministic; same function as Android/web hosts call per frame) | none — same crate boundary as Android |
| 9D Scene/DisplayList v1+v2 (ADR-0024/0052) | dispatch target; v2 translation/opacity scopes inverse-mapped for hit testing (`render/input.rs` logic reused) | painter implements the closed command set; `PresentNativeLeaf` ⇒ labelled placeholder v0.1 (§12 impl-3) |
| 9E `ShapedText`/`TextPipeline`/metrics_id (ADR-0025/0028) | engine memory in-process (no artifact needed; artifact path still usable unchanged) | rasterization = ADR-0063; zero re-shaping (TXT-R-03) |
| 9F NavStack/AnimationClock (ADR-0055 lineage) | routes unchanged; clock source = host `CLOCK_MONOTONIC`-equivalent (`std::time::Instant`) for frame pacing + scripted ms for tests (same 10.5i pattern) | rAF-analogue = frame timer in the event loop (§7) |
| Semantics IR (`build_semantics`) | computed per frame like Android; **not projected anywhere** (§11) | evidence: marker includes semantics diagnostics count |
| DisplayList §6.5 additive glyph payload | used unchanged if the artifact path is chosen for cross-process scenarios; in-process path reads engine memory | none |
| Android verify-app pattern (`verify_app_run`, `NEXA_UI_OK`) | mirrored: `NEXA_DESKTOP_OK nodes=… dl_cmds=…` stdout marker + `--dump-framebuffer path` flag for CI | marker name new, semantics identical |
| Web §6.5/§9/a11y/native-leaf decisions | **not** reused wholesale — subset/placeholder posture *is* reused (ADR-0063 §Decision 3); DOM proxy is web-specific (desktop equivalent: engine-owned `TextField` edit box in v0.1, §8) | deliberate |
| 13C-animations v2 fixtures (`tests/web/fixtures/v2-transform-opacity.json`, twin `v11` pair) | usable as scenario corpus for the desktop painter unchanged (they are engine artifacts, host-agnostic) | shared-corpus commission remains owner D-level; not assumed |
| `tools/web/pixel_check.mjs` methodology | analogue only (scene hash → golden): desktop evidence script = `tools/verify/framebuffer_check.py` **(proposal, not created this session)** | CI diff at impl time |
| 13B reactor (epoll/kqueue) | **not used in v0.1** — no networking; the event loop polls the X11 fd + a frame timer. No `nexa-reactor` dependency proposed. kqueue blocked-resource (PD-17) untouched | boundary record §13 |

## 5. Text pipeline choice (owner decision #6)

**Choice:** engine measures (rustybuzz, vendored, unchanged) → desktop rasterizes the *same* shaped runs from the *same* embedded faces via **`swash` (ADR-0063, Proposed)**. Subset admission identical to the web port (ADR-0060): Latin/Greek/Cyrillic + ASCII digits/punctuation + the named quotes/dashes/ellipsis; `Ltr`; cluster-slice admission; everything else ⇒ labelled `TextPlaceholder` + diagnostic (`desktop-unsupported-script`), frame proceeds.

**Honest non-claims (restated here so the report can inherit them):**
- No pixel or text-rasterization parity (swash ≠ Canvas2D ≠ Canvas.drawGlyphs) — anti-aliasing coverage and scaling differ; geometry (pen positions) matches bit-identically by construction, ink does not.
- No font substitution/fallback ever; sha256 gate refuses to start on face drift.
- No complex-script UI claim (placeholder), no BiDi/RTL, no emoji/CJK (OQ-TXT-03); ligature admission works trivially for the subset because the shaper already produced ligature glyph IDs.
- No AT-SPI/announcement claim (§11).
- Eastern-language admission beyond the subset is the explicitly-gated alternative in ADR-0063 §Decision 4 (owner sub-decision F3) — **default is placeholder**.
- Failure posture: unknown/missing face ⇒ startup error; unsupported node ⇒ visible placeholder + counter; never empty boxes (RND-INV-11).

## 6. Rendering backend + window/display integration (per ADR-0061/0062)

**Backend (ADR-0062):** hand-written integer painter (rect/clip/translate/opacity/permille-compose, scope balance validation, saturating integer ops identical to web); glyph coverage via swash (ADR-0063); direct-to-`Vec<u8>` framebuffer; `present()` = MIT-SHM put (`x11rb::protocol::shm`) with `XPutImage` socket fallback on servers lacking the extension; both paths present identical bytes.

**Window/display (ADR-0061):** X11 first. `x11rb` crate proposed (PD-7, owner sign-off; zero-dep raw-protocol fallback pre-specified, not pre-commissioned). One top-level window; WM-provided decorations (non-claim §ADR-0061 §6); `_NET_WM` minimal; `ConfigureNotify` → relayout; `FocusIn/FocusOut` → focus-input sync; resize never re-*shapes* — layout reruns, shapes stay cached keyed by (committed tree, dir) with the same cache discipline as other hosts (no new caching complexity beyond what exists).

**Why X11-first (one paragraph):** CI on `ubuntu-latest` ships Xvfb today (source: actions/runner-images release notes, §2); X11 requires no system GPU stack; the MIT-SHM path is one protocol with one bytes-buffer; Wayland would additionally require `libwayland` dev files or a hand-written `wl_shm` client plus a headless compositor in CI — strictly more moving parts for the same verification power, and Wayland-first would be unverifiable in this commission's sandbox (no compositor, no libs, no root). X11 also works via Xwayland on Wayland-only distros, covering Ubuntu 26.04's direction for the window-present layer. None of this "verifies Wayland", and nothing here claims it.

**Verified locally (report §4):** buffer-side determinism only — the window path could not be exercised locally by design of this sandbox; recorded as such, not rounded up.

## 7. Windowing & lifecycle (event loop; ties to 9B.4/9F; 13B boundary)

- **Single UI thread** (ADR-0057 confinement; Option C predicate remains unscheduled — unchanged). The desktop event loop blocks in `poll(2)` on (X11 connection fd, frame timer fd). No tokio/reactor involvement; the loop is a minimal `fn run()` in the new crate.
- **Frame path:** event burst ⇒ drain X11 events ⇒ if any dirty flag or pending animation frame ⇒ rebuild/reuse scene ⇒ `layout` (relayout only on size/dir/theme change; otherwise only lower) ⇒ rasterize ⇒ present. Pure draws coalesce; a dirty window presents at most one frame per loop iteration — no vsync guarantee claimed (not measurable in Xvfb; documented).
- **AnimationClock (9F):** `Instant::now()`-derived `now_ms`; idle-stop per 9F §6.3 semantics (no presentation when no animations pending and no input); scripted-ms clock for all verification tests (same digest contract as Android/web).
- **Resize:** `ConfigureNotify(width,height)` ⇒ root viewport change ⇒ `layout_committed` rerun ⇒ new DisplayList ⇒ paint. Density is a *renderer input* only (OQ-RND-09 unchanged); font-scale change = new metrics table = relayout with new `metrics_id` — a parity claim, if any, must name it (ADR-0025/0027 posture).
- **Focus:** `FocusIn/FocusOut` map onto the engine focus input (an element is focused or not; DOM-less overlay reality matches Android's host-managed focus, unlike the web's DOM focus). `Tab/Shift-Tab` derived order (OQ-RND-03 unchanged); `Enter/Space` activate focused Button at engine rect center (written-then-dispatched per ADR-0051); `Escape` unmapped in v0.1 (same as web).
- **Pointer:** `ButtonPress/Release` (left/right/middle), `MotionNotify` (tracked but only used for hover if a future slice needs it — v0.1 records but does not dispatch hover semantics), wheel (`Button4/5`) reserved, unmapped v0.1 (no scroll — OQ-RND-07 unchanged).
- **Lifecycle:** `MapNotify` → first paint; `UnmapNotify` → stop presenting (keep process alive; no suspend/resume policy claimed); `ClientMessage`/WM_DELETE_WINDOW → clean shutdown; `DestroyNotify` → exit 0. No IME v0.1 (field unread; documented); no clipboard v0.1 (documented non-goal — avoids PD-14-adjacent surface).
- **13B boundary:** zero interaction with `nexa-reactor` (no sockets). If a real desktop app later needs sockets, that is 13B's opt-in thread-per-connection story plus its own review — not 13F, not implied here.

## 8. Input path (keyboard, mouse, window resize/focus)

| Event | X11 source | Engine mapping | v0.1 status |
|---|---|---|---|
| KeyPress/KeyRelease | core protocol | keycode → keysym via `GetKeyboardMapping` (8 modifiers); Tab/Shift-Tab/Enter/Space/arrows/Escape mapped; rest → `Key` events with raw keysym | **in scope** |
| ButtonPress/Release | core protocol | px→LU (integer floor), reverse paint hit test (v2 inverse scopes), ADR-0051 write-then-dispatch; `TextField` = engine-owned edit (insert/backspace/move) | **in scope** |
| MotionNotify | core protocol | px→LU hit recompute; dispatch only when a slice commissions hover semantics | recorded, not dispatched |
| ConfigureNotify | core protocol | relayout (§7) | **in scope** |
| FocusIn/Out | core protocol | focus input sync; indicator repaint | **in scope** |
| Wheel / Button4-7 | core protocol | none | out (no scroll, OQ-RND-07) |
| Selection (clipboard) | core protocol + `PRIMARY`/`CLIPBOARD` atoms | none | out (explicit non-goal) |
| IME / compose | XIM/XInput2 fzl | none | out (documented) |
| XInput2 raw events | extension | none | out (core suffices v0.1) |

Round-trip verification (CI smoke): scripted-clock keyboard/pointer sequences against committed goldens (`dispatch_event`-shaped scenarios reused from 13C-animations/13D fixtures); `NEXA_DESKTOP_OK` marker asserts counts (nodes/dl_cmds/focus cmds/click count) on the emulator-class harness — no human input is required for the gate.

## 9. Accessibility on Linux (owner decision #9)

**Decision (proposed): documented non-claim for v0.1 — no AT-SPI/ATK projection.**

Verified reasoning: AT-SPI integration requires at-spi2-core + `libatspi`/`libatk` FFI or a D-Bus client for `org.a11y.atspi.Registry`, plus registry daemon and (for any real verification) a screen reader client. In headless CI (Xvfb, no a11y bus, no Orca), no AT-SPI path is verifiable — asserting one would be a claim with zero evidence, the exact class of claim PD-9/PD-38 forbid. Additionally, any ATK binding adds unsafe FFI surface our posture does not need.

**In scope and claimed (with smoke evidence only):** keyboard operability inside the app — focus order (Tab/Shift-Tab), activation (Enter/Space on Button), visible focus indicator (engine-painted stroke), focus sync on `FocusIn/Out` — asserted by the headless dispatch tests, never by an external AT.

**Documentation obligation (impl-4):** `docs/ui/DESKTOP_RENDERER.md` carries an "Accessibility (v0.1): no screen-reader support; keyboard-operable; not AT-SPI exposed; other desktop OSes `planned`" line pair; `UI_CAPABILITY_INVENTORY.md` additive row records the same. **No parity claim with Android TalkBack or web ARIA.** Restoration/AT-SPI is its own commission (own ADR; reopens this non-claim; touches crate allowlist).

## 10. CI verification strategy (display-less)

Shape (proposed diff to `.github/workflows/ci.yml`, impl-1 — nothing applied this session):

1. New job **`13F desktop (headless X11 smoke)`**: `runs-on: ubuntu-latest`; installs nothing (Xvfb present in image lists); runs `xvfb-run -a cargo test -p <desktop-crate> --test headless_smoke -- --nocapture`; uploads evidence artifact (`desktop-smoke-evidence/`: dumped framebuffer PNG + SHA-256 file + log tail).
2. `headless_smoke` assertions: process creates window, renders the committed scenario set (FillRect/clip-balance/focus-indicator/placeholder/v2 transform-opacity + the desktop text scenario), compares framebuffer SHA-256 against committed golden metadata; asserts `NEXA_DESKTOP_OK`; fails visibly otherwise (**never `continue-on-error`**; PD-38-style failure posture).
3. Evidence inspection script `tools/verify/framebuffer_check.py` (Python stdlib only, android-pixel-evidence.py pattern: decode our own PNG encoder output, compare hashes, emit `::error` annotations) — **proposed, not created this session**.
4. Gates retained in both workflows; no existing gate renamed/removed; the leg is additive.
5. Both baselines: job runs on 1.100.1 (new code) and MSRV 1.97.0 (new crate participates in workspace tests — same as every other crate); OQ-1 doc-tests unchanged.
6. **If Xvfb disappears from the image (§2 revisit) or MIT-SHM/any required extension is absent and the `XPutImage` fallback also fails in CI ⇒ STOP → BLOCKED, gate unmet recorded honestly — no replacement harness invented.**
7. Local verification this session could not execute any of the above (no Xvfb, no root) — **CI is the verification authority for the display leg** (owner-accepted pattern; PD-38). Local runs cover docs/link gate, unsafe inventory, Leg A (JS only, unchanged), frozen-diff, git — reported as such.

## 11. Native binary path (Backend-0 C11; no wasm)

The Linux desktop renderer is a **native** product: no wasm toolchain anywhere in the plan (wasm is the web target's boundary, ADR-0059). The Nexa compiler emits C11 via Backend-0 as usual for apps; the desktop UI runtime + renderer are Rust staticlibs linked into that native process exactly as the Android verify-app links its Rust core (Android: `libnexa_ui.a` inside the APK + a Kotlin Activity; Linux: the binary itself owns the loop). The **verify harness** is a thin Rust `main` (`--verify` mode) that: builds the same engine fixture used on Android (`verify_app_run` analogue), renders it in a window under Xvfb (or dumps headless with `--dump-framebuffer`), prints the marker, exits 0. No wasm, no Backend-0 regeneration is required for the renderer itself; no frozen stage (the UI runtime is the consumer, not a compiler target in this slice).

## 12. Execution order (13F-impl-1..N) — dependencies and handoffs

| Slice | Content | Frozen | ADR(s) | Evidence |
|---|---|---|---|---|
| **impl-1** | crate `runtime/nexa-ui-desktop` (proposed name; F7): software painter (rect/clip/translate/opacity; scope balance), X11 present via proposed `x11rb` (or zero-dep fallback), MIT-SHM + XPutImage fallback, `--verify` harness + `NEXA_DESKTOP_OK`, **CI job `13F desktop (headless X11 smoke)`** + evidence script, framebuffer golden for FillRect/clip/focus-indicator/v2 scenarios | NONE | ADR-0061, ADR-0062 | both baselines; adversarial-scope balance tests; CI leg green (pixel-free: structural + framebuffer hash); unsafe Δ0 |
| **impl-2** | text port per ADR-0063 (swash, subset classifier, sha256 startup gate, placeholder path, ligature/Arabic/Devanagari rejection fixtures reused) | NONE | ADR-0063 | subset goldens; mismatch startup-refusal fixture; CI smoke widened to text scenario; no local claims |
| **impl-3** | input: keyboard/pointer/resize/focus per §7–§8; TextField engine-owned editing; write-then-dispatch tests; scripted-clock determinism; resize-relayout test | NONE | ADR-0061/0051/0052 | dispatch round trips; resize kills stale focus; stale-target discard; CI smoke asserts counts |
| **impl-4 / closure** | docs/ui/DESKTOP_RENDERER.md (Linux v1 support level; other OSes `planned`; v0.1 a11y non-claim; window-decoration non-claim), UI_CAPABILITY_INVENTORY additive row, KNOWN_LIMITATIONS additive lines, DESKTOP_RENDERER link gate, closure audit, PHASE_13_13F report, plan status line | NONE | closure | Contract §15 reconciliation; PR #49 merge remains owner-only |

Per-slice rules unchanged from 13D: baselines re-verified per slice; ADR acceptance before its slice; no frozen edits; no force-push; both workflows green before report; 13C impl-3/impl-4 stay deferred/unstarted and 13H stays deferred (this track never references them as todos).

## 13. Dependencies, boundaries, and handoffs

**Upstream (satisfied):** 13A/13B/13C-textfield/13C-animations closed; 13D closed (web; pattern precedent); 9C/9D/9E/9F stable; vendored rustybuzz + faces stable (ADR-0028).

**Explicitly not dependencies / not reopened:** 13E iOS (PD-9 BLOCKED-resource); 13C impl-3/impl-4 (DEFERRED, PD-31); 13H benchmark (deferred); 13G (PD-5 revisit); 13K–13N; 10E web viewer; packaging work (non-goal); Wayland (own future commission/ADR).

**Frozen stages:** NONE, ever, in this sub-milestone. Any discovery forcing one ⇒ STOP → BLOCKED + new freeze-lift ADR (PD-11/PD-14).

**Tag/PR:** `v0.1.0-rc.1` (`9d9814b`) unmoved; PR #49 open, owner-only merge; `recovery/13c-animations-096042d-drifted` untouched — all unchanged by this design.

**Unsafe:** design = Δ0. impl-1 proposal (x11rb path) = Δ0 (safe API; workspace `forbid` inherited; our crate adds nothing). If owner picks the **zero-dep raw-protocol fallback (ADR-0061 Alternative D)** the estimate is still Δ0 (sockets + byte buffers + `poll` via `std`/`rustix`-free `std::os::unix::net` + hand-rolled byte IO — no unsafe required). MIT-SHM via **direct libXext FFI** is explicitly **not** proposed (unsafe surface for zero capability gain).

**New crates.io deps (PROPOSED ONLY — PD-7 sign-off):** `x11rb 0.14.0` (MIT/Apache-2.0) and `swash 0.2.11` (MIT/Apache-2.0) and their locked closures (x11rb: `x11rb-protocol`, `gethostname`, `libc`, `once_cell`, `as-raw-fd-escaper`? — final closure computed at `cargo metadata` time and recorded then; **not** computed here because Cargo.lock must not change in a design session). Expected closure size: small (pure-Rust, no C); both MSRV-capable under 1.97 floor. No other dep proposed. `tiny-skia` considered and rejected for v1 (ADR-0062 Alternative A).

## 14. Parity scope — NFR-LAY-01/02 claims vs documented non-claims

| Claim | Status for desktop v0.1 |
|---|---|
| Structural geometry bit-identity vs Android/web (NFR-LAY-01 box-model clause) | **Holds by construction** — same engine, same integer LU, same code path; the desktop crate adds no geometry math. Verifiable in CI by cross-checking framebuffer-hash scenarios against Android/web canonical scenario hashes *only if a shared corpus is commissioned (D5/D6-style decision); absent that, this is a construction claim, not a measurement.* |
| Layout purity / platform independence (NFR-LAY-02) | **Holds** — no platform layout/text-layout API anywhere in the layout path; density/window size are renderer inputs only; font scale selects metrics table (relayout), per ADR-0025/0027 |
| metrics_id identity gate | **Holds** (startup face sha256 gate + viewport check per frame) |
| Command interpretation parity (paint order, balance, permille opacity, v2 inverse hit-test) | **Holds** (shared algorithm, byte-pinned fixtures; CI leg) — behavioral, not visual |
| Pixel parity vs any host | **NOT CLAIMED** (anti-aliasing/coverage differ; PD-38/D3 pattern; CI golden pins this build only) |
| Text-rasterization parity | **NOT CLAIMED** (ADR-0063 §8) |
| Native-leaf rendering parity | **NOT CLAIMED** (v0.1 placeholder; no native embedding; web uses DOM proxies; Android uses host overlay; desktop: engine-owned `TextField` — three mechanisms, one semantic contract, zero pixel equality) |
| AT-SPI/TalkBack/ARIA parity | **NOT CLAIMED** (§9) |
| Window decoration/theme parity | **NOT CLAIMED** (WM-owned; ADR-0061 §6) |
| Cross-distro/cross-WM rendering | **NOT CLAIMED** (X11 core + MIT-SHM semantics only; compositors differ; golden pins CI host) |
| Performance/latency vs Android/web | **NOT CLAIMED** (13H deferred) |
| iOS parity (NFR-LAY-01 iOS clause) | **NOT CLAIMED** (13E blocked, PD-9; unchanged) |

## 15. Exit-gate reconciliation (plan §5.13F)

| Plan gate | Design answer | Where |
|---|---|---|
| ADR | ADR-0061 (display) + ADR-0062 (backend) + ADR-0063 (text) — Proposed; owner ratification required before impl-1 | §3, §6, §5 |
| Golden-frame smoke on the headless display | CI job proposed (§10); **locally unverifiable (§2/§4)**; availability of the path in CI verified (runner images); gate = BLOCKED-resource only if CI leg cannot run — recorded, not rounded up | §10; report §4 |
| Keyboard/pointer dispatch tests | impl-3 (§8, §12) | §7–§8 |
| Both baselines | reused unchanged; new crate participates in both (§10.5) | §10, §13 |
| docs/ui/DESKTOP_RENDERER.md (Linux v1; others `planned`) | impl-4 obligation | §12 |

Text/a11y/packaging/GPU claims: never made anywhere in this design. macOS/Windows: `planned` only (one line in DESKTOP_RENDERER.md at impl-4; nothing more).

## 16. Risks and honest unknowns

1. **MIT-SHM absent in some locked-down CI/host configs** → automatic `XPutImage` fallback (§6); if both fail ⇒ STOP→BLOCKED (§10.6). No silent third path invented.
2. **Xvfb image drift** (runner migration 24.04→26.04 in flight) → monitor; revisit criteria in ADR-0061; CI log will name the image version.
3. **x11rb maintenance/MSRV drift** → MSRV 1.97 floor is CI-verified per PR (the standard job); pin at impl-1 via lockfile (Cargo.lock review in the impl PR — additive lines only expected).
4. **swash coverage regressions on Noto CJK-adjacent ranges** — out of admitted subset; placeholders make the boundary visible, never silent corruption.
5. **Resize storm** → layout rerun per `ConfigureNotify`; coalescing via dirty-flag + frame-per-loop rule (§7); no correctness risk, worst case extra frames; no claim about resize latency.
6. **`NEXA_DESKTOP_OK` marker asserts engine counts, not pixels** — pixel correctness lives in the framebuffer-hash golden; a human eyeball is never in the gate.
7. **Editing semantics of the engine-owned `TextField`** — reuses the same state machine as the web proxy (insert/backspace/move, selection not in v0.1); if any edge is undefined this is a stop, not an improvisation.
8. **Wayland-first distros** — v1 serves via X11/Xwayland; a Wayland-only distro without Xwayland gets no window in v0.1; documented, not hidden.
9. **16-bit color-depth X11 screens** — v0.1 requires 24/32-bit TrueColor; `DefaultVisual` depth checked at startup; anything else ⇒ startup error naming the depth (fail-closed), never degraded paint.
10. **Shared scroll/gesture** — out (OQ-RND-07); wheel events reserved but dropped.

## 17. Registers preserved (this design changes none)

PD-2 (safe-subset wording), PD-11 (freeze default; allowlist NONE), PD-14 (F-12D-04), PD-19 (thread-per-connection default preserved; reactor unused here), PD-17 (kqueue blocked-resource; no claim), PD-25 (SHA-1 WS-handshake scope untouched; no new in-tree crypto), PD-7 (lockfile untouched; two dep *proposals* only), PD-9 (no device claim), PD-31 (13C impl-3/impl-4 DEFERRED), PD-15..PD-44 (13B/13D scope) untouched, PD-36..44 exactly as recorded, PD-38 (pixel leg CI-authoritative pattern referenced, no new PD asserted here), RC tag `v0.1.0-rc.1` (`9d9814b`, unmoved), PR #49 (open), recovery branch (untouched), OQ-UI-20 / OQ-INV-01 / OQ-TXT-03 / OQ-RND-03 / OQ-RND-07 / OQ-RND-09 (unchanged), 13H (deferred), 13E (blocked), E0603 / E0910 / B-1 / X-29 (unchanged), 181-vs-179 group-count discrepancy (carried verbatim, never claimed 181), nexa-async timing flake (recorded, not chased), 13D limited scope (untouched), `tests/web/fixtures/` (untouched this session), `tools/web/` (untouched).

## 18. Open questions for the owner (pre-impl-1 sign-off)

- **F1 — Ratify ADR-0061** (X11-first, MIT-SHM + XPutImage fallback, core events + `GetKeyboardMapping`, x11rb client). Alternatives: Wayland wl_shm first (own ADR + CI weston leg); zero-dep raw-protocol client (higher impl cost); winit-class shim (rejected). Note: Wayland is **not** claimed anywhere until commissioned.
- **F2 — Ratify ADR-0062** (CPU framebuffer; hand-written rect painter; MIT-SHM presentation; **no GPU**; tiny-skia rejected for v1). Option B fallback: zero-dep everything with placeholder-text posture (ADR-0062 Alternative F).
- **F3 — Ratify ADR-0063** (swash 0.2.11; subset = web's Latin/Greek/Cyrillic LTR closed set; complex scripts ⇒ placeholder; ligature admission via shaper; sha256 startup gate). Sub-decision: admit bundled Arabic/Hebrew/Devanagari/Thai faces on desktop (they are shaper-supported) or keep placeholder for all four? Default recorded: **placeholder**; admitting them is a one-line classifier change + fixtures.
- **F4 — PD-7 sign-off for `x11rb 0.14.0` + `swash 0.2.11`** (exact pins; lockfile additive-only diff reviewed in the impl-1 PR; `cargo metadata` closure recorded then). One name: `x11rb-protocol` arrives transitively (default features) — confirm it is acceptable as part of the x11rb sign-off.
- **F5 — CI policy**: new additive job `13F desktop (headless X11 smoke)`; never `continue-on-error`; evidence artifact + framebuffer-hash golden contract (§10); PD-38-pattern failure posture; confirm both workflows (Nexa CI and Release Gates) need it or Nexa CI only (proposal: Nexa CI only, mirroring `13D web (pixel smoke)` placement — owner to confirm).
- **F6 — a11y non-claim ratification**: v0.1 ships **no** AT-SPI/ATK projection; keyboard operability claimed only as smoke-observed; documentation obligations in impl-4 (§9). Restoration is a separate commission.
- **F7 — Crate name/location**: `runtime/nexa-ui-desktop` (proposed) vs `runtime/nexa-ui-linux` — owner pick; binary `nexa-desktop-verify` under the same crate (`src/main.rs`, `--verify`); no `nexa` CLI surface change v0.1.
- **F8 — Window decorations non-claim** + macOS/Windows `planned`-only + Wayland "documented follow-up, not shipped" — confirm the three non-claims/scope lines (they land verbatim in DESKTOP_RENDERER.md at impl-4).
- **F9 — Backend-0/native posture confirmation**: no wasm anywhere in 13F; Nexa apps compile via Backend-0 C11 as usual; the renderer is a Rust staticlib in the native process; verify harness is `--verify` mode (§11).
- **F10 — Evidence script**: `tools/verify/framebuffer_check.py` proposal (§10.3) accepted, or reuse of the Android-evidence pattern with adjustments — owner pick at impl-1.
- **F11 — Golden corpus**: reuse `tests/web/fixtures/v2-transform-opacity.json` (and the v11 Compact/Pro pair) as desktop scenario inputs, or desktop-specific goldens only — owner pick (parsing fixture bytes requires no web code, just the additive glyph payload reader — zero-dep).
- **F12 — PD proposals (recorded only with ratification, per 13D pattern):** **PD-45** 13F scope ratification (X11-first display), **PD-46** PD-7 sign-off for x11rb+swash, **PD-47** desktop CI smoke policy + golden contract. These are listed, not created.
- **F13 — MIT-SHM floor**: if MIT-SHM is unavailable in the CI host *and* XPutImage fallback proves insufficient (e.g., framebuffer corruption), is "gate unmet + STOP" acceptable, or should the impl proceed with XPutImage-only and document it? Proposal: proceed with fallback + document; stop only if fallback itself fails.
- **F14 — Shared Android↔desktop fixture corpus** (D5/D6 analogue): commission or defer; default = defer (identical to 13D handling).

## 19. Normative registers & pointers (summary)

`PHASE_13_PLAN.md` §5.13F (scope source); ADR-0061/0062/0063 (Proposed); `PHASE_13_13F_DESIGN_REPORT.md` (feasibility §4); `reports/PHASE_13_13D_REPORT.md` (closure baseline reference); `docs/ui/WEB_RENDERER.md` (subset precedent); `vendor/fonts/noto/` (face corpus); `runtime/nexa-ui-android/` (native-host pattern); PD-7/PD-9/PD-17/PD-19/PD-25/PD-31/PD-36..44 (preserved); `v0.1.0-rc.1` (unmoved `9d9814b`); PR #49 (open).
