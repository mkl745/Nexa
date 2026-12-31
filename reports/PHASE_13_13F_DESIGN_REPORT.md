# Phase 13F — Design Report (Desktop/Linux renderer; availability check + ADRs)

**Date:** 2026-12-31 (UTC)
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Base:** `15229c38d3ce5d92ba54fc4c66881ee801135687` · **Head at report time:** `d2526ee` (13D-impl-5 closure addendum); this report lands in the 13F-design commit on top.
**Commission:** PHASE 13 — 13F-design: desktop/Linux renderer, design-first; bounded display-less availability check; ADR-0061/0062/0063 drafted (**Proposed only**); owner decisions list; no implementation.
**Status:** **PASSED_WITH_DOCUMENTED_LIMITATIONS** — design + feasibility check complete as scoped; **nothing is implemented** (design-first by owner decision #1). The display leg is **locally unverifiable** (§4); CI feasibility is established from image evidence only, not from a run at this head (no 13F CI leg exists yet — creating it is impl-1 work). ADR-0061/0062/0063 remain **Proposed**; no acceptance has been inferred; PD-7 lockfile untouched; unsafe cap **106/38 unchanged (Δ0)**.

## 2. Scope followed (plan §5.13F on disk — not substituted)

| Plan clause (§5.13F) | Where addressed |
|---|---|
| "Design ADR must choose among: direct X11 via raw protocol bytes, Wayland via libwayland FFI, or a minimal winit-class shim — no crates are pre-authorized; every candidate needs PD-7 or zero-dep FFI" | ADR-0061 (X11-first; x11rb proposal + zero-dep raw-protocol fallback) |
| "Software-drawn framebuffer to a window" | ADR-0062 (CPU framebuffer painter) |
| "Wayland vs X11 pick recorded with reasons" | ADR-0061 §Decision/Alternatives (X11-first; reasons in design §6; Wayland documented as gated follow-up — not claimed) |
| "Linux CI with display-less smoke path (Xvfb or headless framebuffer capture; availability verified first or BLOCKED-resource)" | §4 (check), design §10 (proposed CI leg; Xvfb present in `ubuntu-latest` image lists; **designed-in BLOCKED-resource stop** if it cannot provision in CI) |
| "macOS/Windows explicitly out of scope" | design §1/§15/§17; `planned`-only mention in DESKTOP_RENDERER.md (impl-4) |
| Exit gates recorded honestly (ADR / golden-frame smoke / dispatch tests / both baselines / DESKTOP_RENDERER.md) | design §15 reconciliation; gates **not met yet** — impl not commissioned |
| Non-goals (no Wayland/X11 parity; no packaging; no GPU claim) | design §1, §5, §14, §17 — all restated as non-claims |
| "UI runtime stable" | 13D closed at `c59c5c2`/`d2526ee` (green); 13B/13C-textfield/13C-animations closed; 9C/9D/9E/9F stable |

Ambiguity check: none found that changes scope; the display choice and text-pipeline choice were explicitly delegated to design by the commission (decisions #1, #2, #6). Proceeding is legitimate; no STOP-BLOCKED was required.

## 3. Baselines (this session, before any design file landed)

| Suite | Result | Where |
|---|---|---|
| git state | branch `arena/7debe82d-nexa`, clean, HEAD `d2526ee` (origin aligned; recovery-style fetch + `reset --hard FETCH_HEAD` performed per mandate — fresh clone artifact, not real work) | local |
| `python3 tools/security/unsafe_inventory.py --check` | **106 sites / 38 crates — OK** | local |
| `python3 tools/release/ui_inventory_check.py --check` | **OK** (14 sections / 96 bullets) | local |
| Leg A (`node --test`, 4 files) | **77/77** | local |
| Frozen stages vs base `15229c38` | **0 files** (`git diff --name-only` parser/sema/hir) | local (git) |
| Docs link gate (relative .md links, whole tree) | **broken: none** | local |
| `Cargo.lock` | unchanged at `d2526ee` (design adds/removes nothing) — zero crates.io additions this session | local (git) |
| Cargo (MSRV 1.97.0 / OQ-1 1.100.1 + doctests) | **local toolchain absent**; per owner-accepted precedent, CI is authoritative — CI green at `c59c5c2` (all five runs) and `d2526ee` (all five runs); see reports/PHASE_13_13D_REPORT.md §addendum | CI |
| Fixtures (`tests/web/fixtures/`) | untouched this session | local (git) |

## 4. Display-less feasibility check (exact commands + outputs; honesty)

All commands ran 2026-12-31 in this sandbox (`uid=1001(user) … not root`). Scratch files live in `/tmp/13f-feasibility/` (**not committed**, by design).

### 4.1 — Runtime libraries present for X11 (partial positive)

```
$ which Xvfb Xorg Xwayland weston Xpra
(nothing)                     rc=1
$ ls /usr/bin | grep -iE 'xvfb|weston|xorg|xwayland'
(empty)
$ dpkg -l | grep -E 'libx11-6|libxext6|libxau6|libxdmcp6'
libx11-6:amd64  2:1.8.4-2+deb12u2
libxext6:amd64  2:1.3.4-1+b1
libxau6 / libxdmcp6 (transitives)
$ ls /usr/lib/x86_64-linux-gnu/ | grep -E 'libwayland|libEGL|libgbm|libxkbcommon'
(empty)
$ ls /usr/lib/x86_64-linux-gnu/ | grep -E 'libxcb|libX11|libXext'
libX11.so.6 / libX11.so.6.4.0 / libxcb.so.1 / libxcb.so.1.1.0 / libXext.so.6 / libXext.so.6.4.0
$ ls /usr/include/X11
ls: cannot access '/usr/include/X11': No such file or directory
```

**Reading:** X11 *client-side runtime* is present (libX11/libxcb/libXext) — enough to *dlopen/link* an X11 client — but **no X11 dev headers, no server binaries, no Wayland/EGL/GBM/xkbcommon at all**. Nothing here can present a window locally.

### 4.2 — No way to install a display server locally (permission + mirror)

```
$ apt-get install -y --no-install-recommends xvfb
E: Could not open lock file /var/lib/dpkg/lock-frontend - open (13: Permission denied)
E: Unable to acquire the dpkg frontend lock (/var/lib/dpkg/lock-frontend), are you root?

$ apt-get update
E: List directory /var/lib/apt/lists/partial is missing. - Acquire (13: Permission denied)

$ python3 -c "urllib.request.urlopen('https://deb.debian.org/debian/dists/bookworm/Release')"
ERR <urlopen error TLS/SSL connection has been closed (EOF) (_ssl.c:992)>

$ python3 -c "socket.create_connection(('archive.ubuntu.com', 80))"
connected ('91.189.91.81', 80)     # TCP reachable but useless: dpkg lock is denied (not root)

$ python3 -c "socket.create_connection(('deb.debian.org', 443))"
connected ('151.101.2.132', 443)   # TCP OK; HTTPS EOF (see above)
```

**Reading:** package installation is impossible in this sandbox (not root + apt lock denied + Debian TLS broken). Neither Xvfb nor weston nor any dev package can be provisioned here.

### 4.3 — Candidate results (the "at least two candidates" requirement)

| Candidate | Local result | CI result (config evidence) | Verdict |
|---|---|---|---|
| **Xvfb (X11 headless)** | Cannot execute (no binary, §4.1; cannot install, §4.2) | `ubuntu-latest` images ship Xvfb 2:21.1.12 (24.04 image lists) and 2:21.1.22 (26.04, `ubuntu26` image lists) — [24.04 slim notes](https://github.com/actions/runner-images/releases/tag/ubuntu-slim/20261021.31), [26.04 notes](https://github.com/actions/runner-images/releases/tag/ubuntu26/20260927.149) — and the workflows' `runs-on` already use that label. `xvfb-run -a …` is the proposed smoke entry (design §10). **Not yet observed in a run** (no 13F job exists); creating it is impl-1. | **Feasible in CI; unverifiable locally** |
| **Headless Wayland (`weston --backend=headless`)** | Cannot execute (no weston, no libwayland, no headers; cannot install §4.2) | CI *could* `apt-get install weston` (passwordless sudo on GitHub runners) + `weston --backend=headless-backend.so --no-clients-resize --idle-time=0` and assert against a virtual output; **unverified here** — no compositor was ever run in this session. Also requires wl_shm client work on our side (ADR-0061 Alternative A) — strictly more work for the same verification power. | **Theoretically CI-feasible; unverified; not chosen (ADR-0061)** |
| **Surfaceless EGL (`EGL_PLATFORM_SURFACELESS_MESA`)** | Cannot execute (**no libEGL present at all**; §4.1) | CI has Mesa+EGL (`libegl1` present on runners) — but surfaceless EGL is a GPU-adjacent path, explicitly out of 13F's software-framebuffer scope (plan non-goal); rejected in ADR-0061 Alternative B | **Theoretically CI-feasible; rejected on scope** |
| **Xvfb + MIT-SHM blit** (the chosen present path) | Cannot execute locally (no server) | MIT-SHM is part of the core X11 extension set shipped in `libXext.so.6` (present, §4.1) and implemented in Xvfb (it is a full X server; `XShmPutImage` works under Xvfb — standard practice). Fallback `XPutImage` needs only core X11 (works everywhere X11 does). | **Present-path feasible; unverifiable locally** |
| **Software framebuffer determinism** (the verification core) | **EXECUTED — works** (§4.4) | n/a | **Feasible** |

### 4.4 — What was executed and worked (buffer-side only)

```
$ python3 /tmp/13f-feasibility/swfb_check.py
{"size": [96, 64], "fnv1a64": "2af71b05503ffe25"}
deterministic-recompute: OK  hash=2af71b05503ffe25
```

The scratch script fills a 96×64 RGBA buffer with two `fill_rect`s, computes FNV-1a, and recomputes to a byte-identical result (deterministic paint). This establishes the **buffer/golden/hash leg** of the proposed desktop smoke is sound — it proves nothing about any window-present leg, and this report does not use it to claim one.

### 4.5 — What a CI diff would be required (proposed, not applied)

Add (impl-1): job `13F desktop (headless X11 smoke)` in `.github/workflows/ci.yml` — `runs-on: ubuntu-latest`; step `xvfb-run -a cargo test -p nexa-ui-desktop --test headless_smoke -- --nocapture`; artifact upload `desktop-smoke-evidence/` (framebuffer PNG + SHA-256 + log tail); optional inspection script `tools/verify/framebuffer_check.py` (Python stdlib; android-pixel-evidence pattern). **No existing gate is touched.** Release Gates unchanged (proposal: leg lives in Nexa CI only; owner decision F5).

### 4.6 — What is unverifiable locally (explicit)

Window creation; MIT-SHM/XPutImage transport; event delivery; `ConfigureNotify` relayout; `NEXA_DESKTOP_OK` emission; framebuffer PNG dump vs committed golden; Xvfb job end-to-end. **None of these may be claimed green until CI runs them at the impl head.** The honest position: the *verification strategy is designed and the runtime preconditions are present in CI*, but no 13F verification has been observed yet — 13F has no code, no job, no golden.

## 5. Design summary (details: design doc; normative intent = ADRs once accepted)

- **Rendering backend (ADR-0062 Proposed):** hand-written integer CPU painter (fill_rect / clip / translate / permille opacity; axis-aligned v2 scopes only) into a `Vec<u8>` RGBA framebuffer; no GPU (plan non-goal); glyph coverage via ADR-0063's swash; `tiny-skia` considered and rejected for v1; optional owner Option B: zero-dep placeholder-text posture (ADR-0062 Alternative F).
- **Window/display (ADR-0061 Proposed):** X11-first — core protocol + `GetKeyboardMapping` keymap, `ConfigureNotify` relayout, `FocusIn/Out` sync; present via MIT-SHM (`x11rb` `shm`) with automatic `XPutImage` fallback; one window; WM decorations = non-claim; 24/32-bit TrueColor required (else fail-closed at startup naming depth); Wayland documented as gated follow-up (not claimed, not shipped); zero-dep raw-protocol alternative pre-specified for owner choice.
- **Text pipeline (ADR-0063 Proposed):** 9E measurement (rustybuzz, vendored, `metrics_id` unchanged) → rasterize the same shaped runs from the same bundled OFL faces via **swash 0.2.11** (proposal, PD-7); closed Latin/Greek/Cyrillic LTR subset identical to ADR-0060; everything else ⇒ labelled `TextPlaceholder` + diagnostic (`desktop-unsupported-script`); **no font substitution, ever**; ligature admission via shaper glyph IDs; sha256 startup gate (10.5i posture).
- **Input (design §7–§8):** keyboard (core protocol keymap; Tab/Shift-Tab/Enter/Space/arrows; `Escape` unmapped; no IME), pointer (Button press/release; motion recorded, not dispatched; wheel/scroll out — OQ-RND-07), resize (`ConfigureNotify` → layout rerun with new root viewport), focus (`FocusIn/Out` ↔ engine focus input), stale-target discard; write-then-dispatch (ADR-0051) preserved.
- **Windowing/lifecycle (design §7):** single UI thread (ADR-0057); blocking `poll(2)` on X11 fd + frame timer; 9F `AnimationClock` via `Instant` + scripted ms in tests; idle-stop per 9F §6.3; `DELETE_WINDOW` clean exit; **no** 13B reactor involvement; no clipboard/XIM v0.1.
- **Accessibility (design §9; owner #9):** **documented non-claim v0.1 — no AT-SPI/ATK projection** (unverifiable headless; unsafe FFI surface; honesty). Keyboard operability (focus order/activation/visible indicator) in scope and asserted only by smoke tests. If the owner wants AT-SPI: separate commission + ADR.
- **CI verification (design §10):** job proposed in §4.5; PD-38-pattern failure posture (never `continue-on-error`); BLOCKED-resource stop if unprovisionable; evidence artifact + framebuffer-hash golden; both baselines; local-only evidence recorded as local-only.
- **Native binary / Backend-0 (design §11; owner #5):** no wasm anywhere (wasm is web's boundary, ADR-0059); Nexa apps compile via Backend-0 C11 as usual; renderer = Rust staticlib in the native process; verify harness = `--verify` mode (`nexa-desktop-verify`), analogue of the Android verify app; no packaging (non-goal).
- **Parity scope (design §14):** NFR-LAY-01/02 hold **by construction** (same engine/integers; no platform layout/text API in path); behavioral interpretation parity (paint order, scope balance, opacity, inverse hit-test) held via shared algorithm + fixtures; **pixel, rasterization, native-leaf, AT, window-decoration, cross-distro, performance, iOS parity — all NOT claimed** (enumerated, with reasons).

## 6. New ADRs (Proposed only — none accepted; frozen allowlist NONE each)

| ADR | File | Decision (proposed) | Frozen allowlist | Deps proposal (PD-7 sign-off) |
|---|---|---|---|---|
| ADR-0061 | `docs/decisions/ADR-0061-linux-display-subsystem-x11-first.md` | X11-first: core protocol + MIT-SHM blit (`x11rb 0.14.0` proposal) + XPutImage fallback; core events + `GetKeyboardMapping`; headless Xvfb CI smoke; Wayland gated follow-up; decorations non-claim | NONE | **`x11rb 0.14.0`** (+ transitive `x11rb-protocol` under default features; full lockfile closure computed at impl-1 under `cargo metadata`, recorded in impl PR; lockfile untouched now) |
| ADR-0062 | `docs/decisions/ADR-0062-linux-rendering-backend-software.md` | CPU framebuffer; hand-written rect/clip/opacity painter; no GPU; `tiny-skia` rejected v1; optional owner Option B zero-dep placeholder mode | NONE | (none beyond ADR-0061/0063) |
| ADR-0063 | `docs/decisions/ADR-0063-linux-text-pipeline.md` | 9E-measured runs rasterized from bundled faces via **`swash 0.2.11`**; subset identical to ADR-0060; placeholder fail-closed; `metrics_id` unchanged; no substitution | NONE | **`swash 0.2.11`** (MIT/Apache-2.0; dfrg; 0.2.11 released 2026-12-14) |

- Unsafe: **Δ0** across all three (x11rb/swash are safe APIs; frozen allowlist NONE; no FFI proposed — direct libXext/libwayland FFI explicitly rejected, ADR-0061 Alternative E / ADR-0062 Alternative A).
- In-tree crypto beyond PD-25: **none** (no new hashing/digest code proposed; swash/x11rb do none).
- ADR README index updated (three Proposed rows; no status transitions).
- **No PD created** — PD proposals listed as owner decisions F12 (PD-45/46/47), recorded only with ratification (13D pattern).

## 7. Unsafe cap delta

Design-only session: **Δ0 → cap stays 106/38** (PD-44 in force). Expected impl-1 (x11rb path): **Δ0**; impl-1 (zero-dep raw-protocol path): **Δ0** (no unsafe required). Any future MIT-SHM-via-FFI path would require a new PD-3 disposition and cap math — **not proposed**.

## 8. Execution order (design §12) and handoffs

impl-1 (crate + X11 present + CI smoke job + golden) → impl-2 (text port per ADR-0063) → impl-3 (input/resize/focus + dispatch tests) → impl-4/closure (docs/ui/DESKTOP_RENDERER.md, inventory row, closure audit). Each slice: ADR-ratified first, both baselines, no frozen edits, no force-push, both workflows green before its report. **Stop after impl-4 closure — do not start 13G/13H/13I or any other sub-milestone.**

## 9. Dependencies and boundaries

- **Depends on (satisfied):** 9C/9D/9E/9F stable; 13B/13C closed; 13D closed (`c59c5c2`/`d2526ee`); vendored rustybuzz 0.20.1 + Noto faces (ADR-0028).
- **Explicitly not dependencies / not reopened:** 13E (iOS, PD-9 blocked-resource); 13C impl-3/impl-4 (DEFERRED, PD-31); 13H (benchmark, deferred); 13G/13I/13K/13L/13M/13N; 10E web viewer; packaging; Wayland (own commission).
- **Boundary:** 13F never touches the reactor, never claims a11y/AT-SPI, never moves `v0.1.0-rc.1` (`9d9814b`), never merges PR #49 (owner-only), never reopens 13D's closed scope, never re-derives geometry outside the engine.
- **Unverifiable-local honesty:** every display-leg claim in this commission is CI-pending. If CI cannot provision Xvfb (image drift; revocation), the 13F CI gate is **BLOCKED-resource** — recorded, never faked (design §10.6/§15; PD-9 precedent).

## 10. Preserved registers (unchanged this session)

PD-2 (safe-subset wording) · PD-11 (freeze; allowlist NONE) · PD-14 (F-12D-04) · PD-19 (thread-per-connection default; reactor unused by 13F v0.1) · PD-25 (in-tree SHA-1 WS handshake only) · PD-17 (kqueue blocked-resource; no verification claim) · PD-7 (lockfile untouched — two proposals only) · PD-9 (A-12G-07 device flake open; no device claim) · PD-31 (13C impl-3/impl-4 DEFERRED) · PD-15..PD-44 (incl. PD-36..44) untouched · E0603/E0910/B-1/X-29 (unchanged) · OQ-UI-20 · OQ-INV-01 · OQ-TXT-03 · OQ-RND-03/07/09 · OQ-A11Y-* (all unchanged) · 13H deferred · 13D limited scope · 13E blocked · 13F **not started** · 181-vs-179 group-count discrepancy (carried verbatim; 181 never claimed) · nexa-async timing flake (recorded, not chased) · recovery branch `recovery/13c-animations-096042d-drifted` (untouched) · tag `v0.1.0-rc.1` (`9d9814b`) · PR #49 (open).

## 11. Owner decisions required before 13F-impl-1 (F1–F14)

- **F1 — ADR-0061 ratification**: X11-first (core + MIT-SHM + XPutImage fallback; `GetKeyboardMapping`; Xvfb CI). Alternatives to pick instead: Wayland-first; zero-dep raw-protocol client (higher impl cost, no deps); winit-class shim (rejected, record if owner overrides).
- **F2 — ADR-0062 ratification**: CPU framebuffer software painter; **no GPU**; `tiny-skia` rejected v1; or owner Option B (zero-dep, placeholder-text posture).
- **F3 — ADR-0063 ratification**: swash 0.2.11; ADR-0060 subset; complex scripts ⇒ placeholder; sha256 startup gate. Sub-decision: also admit bundled Arabic/Hebrew/Devanagari/Thai faces on desktop (shaper-supported; classifier one-line change + fixtures) or keep placeholder (default recorded).
- **F4 — PD-7 sign-off**: `x11rb 0.14.0` + `swash 0.2.11` exact pins; transitive `x11rb-protocol` (default features) explicitly included in the sign-off; lockfile additive-only update committed in the impl-1 PR with closure recorded.
- **F5 — CI policy**: new additive job `13F desktop (headless X11 smoke)`; never `continue-on-error`; framebuffer-hash golden vs committed metadata; evidence artifact; Nexa CI only vs both workflows (proposal: Nexa CI only); PD-38-pattern failure posture; BLOCKED-resource if unprovisionable.
- **F6 — a11y non-claim ratification**: v0.1 ships **no** AT-SPI/ATK; keyboard operability claimed only as smoke-observed; impl-4 docs obligations; restoration only via separate commission + ADR.
- **F7 — Crate name/location**: `runtime/nexa-ui-desktop` (proposed) vs `runtime/nexa-ui-linux`; verify binary `nexa-desktop-verify` (`--verify`); no CLI surface change.
- **F8 — Non-claim lines ratification**: window decorations WM-owned; macOS/Windows `planned`-only; Wayland documented follow-up, never claimed otherwise.
- **F9 — Native/Backend-0 posture**: no wasm in 13F; Rust staticlib into the native process; verify harness `--verify` mode (design §11).
- **F10 — Evidence script**: `tools/verify/framebuffer_check.py` (proposal) vs adapted Android-evidence script — pick at impl-1.
- **F11 — Golden corpus**: reuse `tests/web/fixtures/v2-transform-opacity.json` + the v11 Compact/Pro twin pair as desktop scenarios (host-agnostic engine artifacts), or desktop-specific goldens only.
- **F12 — PD proposals (recorded only on ratification):** PD-45 (13F scope ratification — X11-first display), PD-46 (PD-7 sign-off x11rb+swash), PD-47 (desktop CI smoke policy + golden contract). Listed, not created.
- **F13 — MIT-SHM floor**: if MIT-SHM unavailable in the CI host and the XPutImage fallback holds, proceed-and-document (proposal) vs stop-and-BLOCKED.
- **F14 — Shared Android↔desktop fixture corpus** (D5/D6 analogue): commission or defer (default: defer, as in 13D).

## 12. Commits and HARD GATE

Steps in this session: (1) baseline re-verification (§3); (2) feasibility check (§4); (3) design doc + ADR-0061/0062/0063 + ADR README + plan §5.13F additive status pointer + this report — **one commit**; (4) push (remote reachable); (5) addendum commit recording CI observed at this head. Zero commits ⇒ BLOCKED; not triggered (work is committed). No force-push; nothing rewritten; tag unmoved; PR #49 untouched.

## 13. STOP

13F design and its display-less feasibility check are complete as commissioned. **Nothing is implemented; no ADR is accepted; impl-1 is not started.** The display evidence gap is stated plainly (§4.6): the window-present leg is CI-pending or BLOCKED-resource, and no claim in this document outruns that. The next action is the owner's F1–F14 response (or "13F rejected/deferred"); until then this track is closed at design stage.

## Addendum (post-commit): CI observed at the report head `e29e992`

At the design commit `e29e992`, the triggered runs completed; every job is observed, nothing extrapolated:

**Push:** Nexa CI `52892310110` — **success** (all ten jobs: Interop example; MSRV floor (1.97.0); 13D web pixel smoke (CI-authoritative); Docs, Links & Phase 1-2 Spikes; Feature-enabled 13B (tls, ws, reactor); 13D web nxr-web wasm32 release build; 13D web recording-shim; 13D wasm32 toolchain probe; OQ-1 Rust Toolchain Provisioning Gate (1.100.1); OQ-3 **skipped by design**). Nexa Release Gates `52892310119` — **success** (Reproducibility; Supply chain (cargo audit + cargo deny); Workflow supply-chain hygiene; **Sanitizers — success**; SBOM + checksum manifest). **PR #49:** Nexa CI `52892316848` — **success**; Nexa Release Gates `52892316865` — **success**; Android 9G Integration `52892316849` — **success** (all six legs incl. API 35).

Docs-only head: `git diff --stat d2526ee..e29e992` = design doc, three ADRs, ADR README, plan status pointer, this report — zero code, `Cargo.lock` unchanged, so impl-5-head job evidence (feature suites, fixture byte-stability, pixel smoke green at `d2526ee`) is inherited by byte-identity and is not re-measured here. **13F remains not started; Phase 13 not closed; ADR-0061/0062/0063 remain Proposed; the F1–F14 owner decisions are the outstanding gate before any 13F-impl commission.** Nothing in this addendum claims anything beyond the five named runs.
