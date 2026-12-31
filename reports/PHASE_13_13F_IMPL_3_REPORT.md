# Phase 13F — 13F-impl-3 Implementation Report (input path: X11 event loop, normalization, dispatch, TextField editing, scripted verify scenario)

**Date:** 2026-12-31 (UTC)
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Base:** `15229c38d3ce5d92ba54fc4c66881ee801135687` · **Head at report time:** `75fff18` (this report: docs-only commit on top)
**Commission:** PHASE 13 — 13F-impl-3: the 13F-impl-1/2 renderer grows its input path — X11 `poll(2)` event loop, core-protocol events, input normalization/dispatch, `TextField` engine-owned editing, a scripted `send_event` verify scenario with a `clicks=` marker field (ADR-0061 amendment, §1–6, accepted docs-first in step 1).
**Status:** **PASSED_WITH_DOCUMENTED_LIMITATIONS** — every commissioned item landed; CI observed green at `75fff18` (Nexa CI push `52978424531` + PR `52978431391` — every job success; Nexa Release Gates push `52978424534` + PR `52978431370` — success; Android 9G Integration `52978431396` — success). **The 13F desktop xvfb leg succeeded in both Nexa CI runs at `75fff18`** (window leg + golden re-check). Limitations in §9 — the material ones: **no pixel/rasterization/a11y parity claim of any kind**, and the window leg is **CI-authoritative** (no X server exists in this sandbox; locally exercised only up to the dump path — recorded, not rounded up). 13F is **not closed**; 13F-impl-4 (DESKTOP_RENDERER.md, `planned` others) remains; PR #49 owner-only.

## 2. Primary status (honest, Contract §15)

13F-impl-3 delivered: (1) the docs-first **ADR-0061 impl-3 amendment** (`aebd6f0`); (2) the **event loop + input path** in `runtime/nexa-desktop` (`6c206f0`): `poll(2)` on the X11 fd via the vendored `rustix` path dep (no new crate, no new unsafe site), single UI thread (no tokio), one present per loop iteration; core-protocol events only (`KeyPress/Release`, `ButtonPress/Release` — button 1 activates; 2/3/wheel reserved; `MotionNotify` recorded-not-dispatched; `ConfigureNotify` relayout + stale-focus kill; `FocusIn/Out` engine-focus sync; `Expose` repaint; `ClientMessage`/`WM_DELETE_WINDOW` + `DestroyNotify` clean shutdown; `MapNotify` first paint); pure `handle_x_event` dispatcher (host-independent, synthetic-event-testable) + the **scripted `send_event` scenario** (Tab/`h`/`i`/Tab/Return/WM_DELETE_WINDOW) to the verify window; `NEXA_DESKTOP_OK` marker **gains `clicks=<n>`**; CI window leg greps `clicks=1`; (3) **26 host-independent integration tests** through the exact dispatcher the loop calls (`0b58ec9`); (4) the one-line clippy gate fix (`75fff18`, honest record in §6). The committed golden is **unchanged** (`c23f0e9c79cdf1ee`; impl-3 required no regeneration and none was taken). Claims are limited to what CI observed (PD-38).

## 1. Baselines (re-verified at `75fff18`)

| Suite | Result |
|---|---|
| `cargo test --locked -p nexa-desktop --lib --tests` (local 1.97.0; CI: buffer gate 1.97.0 + 1.100.1) | **48 passed / 0 failed** (impl-2: 21; +26 input-path integration, +1 lib unit) |
| `cargo clippy --offline -p nexa-desktop --all-targets -- -D warnings` (local 1.97.0) | **exit 0** (after §6 fix); CI clippy **1.100.1** (OQ-1) and **1.97.0** (MSRV floor) **success** at `75fff18` |
| fmt scoped gate (first-party, non-frozen, non-vendored crates; CI policy) | **exit 0** (`cargo fmt -p nexa-desktop` applied and re-checked; frozen `compiler/nexa-parser|nexa-sema|nexa-hir` untouched; vendored sources byte-exact) |
| Doctests | executed by CI (OQ-1 "Doc-tests" step **success** at `75fff18`); not executed locally (the 1.97.0 wheel ships no rustdoc — documented, unchanged from impl-2) |
| `python3 tools/security/unsafe_inventory.py --check` | **106 sites / 39 crates — OK** (`nexa-desktop`: 0 sites; impl-3 added **no** unsafe sites; Δ0) |
| `python3 tools/verify/framebuffer_check.py <dump>` | **golden match** — `fnv1a64 c23f0e9c79cdf1ee`, `sha256 89d5281cff1c130c643383bc07483d156e726a26ce5c817942751f22d84fe03a` (golden **UNCHANGED** from impl-2; `tests/framebuffer_golden.v1.json` untouched) |
| Frozen stages vs base (`compiler/nexa-parser|nexa-sema|nexa-hir`) | **0 files** (filtered diff `15229c3..HEAD`) |
| `Cargo.lock` vs impl-2 head (`edb5990`) | **+1 line** — `nexa-desktop` gains the `rustix 1.0.8` workspace **path** edge (PD-46/ADR-0061 amendment); **zero** `source =` lines added (PD-7 intact) |
| `Cargo.lock` vs base | impl-2's 149 additive path entries + this 1 line; zero `source =` |
| Leg A (`node --test`) / 13D web legs | exercised by CI at `75fff18` — all **success** (§11); no desktop-specific delta |
| Fixtures (`tests/web/fixtures/`) | untouched |
| Toolchains | local 1.97.0 PyPI wheel (rustfmt/clippy present); CI 1.97.0 (MSRV) + 1.100.1 (OQ-1, 13F job) |

## 3. Step 1/4 — docs-first (commit `aebd6f0`)

- **ADR-0061 impl-3 amendment** (accepted 2026-12-31, owner commission): authorizes (§1) the `poll(2)` event loop on the X11 connection fd via the already-vendored `rustix` (`rustix::event::poll`, `PollFd` over the `AsFd` exposed by `x11rb`'s stream; no new dependency, no new unsafe site; no tokio/reactor; one present per loop iteration; no frame timer armed — 9F §6.3 idle-stop preserved trivially); (§2) the core-protocol event set only (no XKB extension, no `libxkbcommon`, no XInput2, no XIM/IME); (§3) the normalization contract — `px`→LU integer floor; reverse paint-order hit test with ADR-0052 v2 inverse translation scopes (`hit_test`, unchanged engine code); `dispatch_input` (ADR-0051 write-then-dispatch; `ValueNotWritten` ⇒ drop, handler NOT invoked; stale-target discard ⇒ no-op); focus-follows-pointer for focusable nodes; `Tab`/`Shift-Tab` derived preorder (OQ-RND-03); `Enter`/`Space` ⇒ `Click` at the focused node's engine rect center iff it declares `on_click` (`Enter` inside a focused `TextField` ⇒ `Submit`); `Escape` deliberately unmapped; printable keys (ASCII 0x20–0x7E, Latin-1 0xA0–0xFF, LTR only) insert at the cursor; `Backspace` deletes; `Left`/`Right` move the cursor; everything else unmapped; `TextField` editing **engine-owned**; (§4) the scripted `send_event` verify scenario and the `clicks=<n>` marker field — **the CI window leg greps it**; (§5) not authorized — MIT-SHM, Wayland, IME/XIM/compose, clipboard/selections, XInput2, wheel/scroll (OQ-RND-07), hover dispatch, level-shift beyond keymap levels 0/1, decorations beyond the existing `WM_NAME`/`WM_PROTOCOLS`/`WM_DELETE_WINDOW` set, new unsafe sites (Δ0 expected), new external dependencies, impl-4/closure material; (§6) verification posture — window leg CI-authoritative; local absence recorded honestly.
- Amendment lands before any code (AGENTS docs-first). Frozen stages untouched; RC tag `v0.1.0-rc.1` unmoved; PR #49 untouched.

## 4. Step 2/4 — event loop + input path (commit `6c206f0`)

**Files:** `runtime/nexa-desktop/Cargo.toml` (adds the sanctioned `rustix` path edge only), `Cargo.lock` (+1 line, zero `source =`), `.github/workflows/ci.yml` (window leg gains `grep -q "clicks=1"` with a named `::error::` annotation), `runtime/nexa-desktop/src/{lib.rs,input.rs,session.rs,fixture.rs,x11_present.rs,bin/nexa-desktop-verify.rs}`.

**Architecture (ADR-0061 amendment verbatim):** single UI thread; `next_event()` drains buffered X11 events then blocks in `rustix::event::poll` on the connection fd (`AsFd` from `x11rb`); every loop iteration repaints **at most one** frame (dirty flag ⇒ relayout when the viewport changed, else re-lower/repaint ⇒ `XPutImage`). MIT-SHM deliberately not used (PD-45 item 3) — identical bytes via core `XPutImage`.

**Two-layer dispatch split:** `handle_x_event(session, keymap, atoms, &Event) -> Result<bool /*exit*/, PresentError>` — a **pure** function with no X I/O; the integration tests drive it with synthetic `x11rb` event structs (§5). `WindowSession` owns the connection/window/GC/keymap/atoms and provides `present`, `poll(2)` blocking, the scripted scenario, and clean `destroy`. WM atoms (`WM_PROTOCOLS`/`WM_DELETE_WINDOW`) are interned and set on the window (impl-1 behavior preserved).

**Keymap:** `GetKeyboardMapping` (levels 0/1 only) mapped to a `Keymap` (stride-2 rows) with reverse lookup (`find_keysym`) for scripting; keycodes below/above min–max are safe misses. Character keys are mapped keysym→`DesktopKey` (printable ASCII `0x21–0x7E` + Latin-1 letters; `Space`/`Tab`/`Enter`/`Escape`/`Backspace`/`Delete`/arrows resolved first); everything else is `DesktopKey::Unmapped` and a semantic no-op. `Escape` unmapped **by design** (amendment §3).

**Session (`session.rs`, rewrite):** owns the committed tree/scene/display list/semantics (built once via the same 9B/9C/9D/9F path as before), the engine focus, the engine-owned TextField (`value: PropValue::State(bound)`; `cursor`), and the counters (`click_count`, `submit_count`, `focus_count`, `input_count`, `motion_count`, `ignored_button_count`, `primary_clicks`, `motion_lu`) for the verify binary and tests. Behavior notes:
- `Tab`/`Shift-Tab`: derived preorder from the semantics `focus_order` with wraparound (start: the focused node's order; unfocused ⇒ Tab starts at order 0); focus indicator is rebuilt from the engine focus on every change (the v2 `FocusIndicator` display-list command is emitted for the engine-focused node).
- `Enter`/`Space` on a focused `Button` with `on_click` ⇒ `on_click` dispatched via `dispatch_input` with a `Click { x, y }` at the engine rect center (px → LU integer floor); `Primary` press/release pairs dispatch the click **at the release point** (DOM `click`-like pair rule), press recorded host-side, release without matching primary press ⇒ no dispatch.
- `Enter` in a focused `TextField` with `on_submit` ⇒ `Submit`; `Space` in a `TextField` is inert; printable keys/`Backspace`/`Left`/`Right` route to the engine-owned edit path (`TextEdit` via `dispatch_input`, write-then-dispatch; `ValueNotWritten` ⇒ drop); `cursor` moves in code units of the committed string (LTR only).
- `FocusOut` (host blur) clears engine focus exactly like the web proxy's `blur` path (engine + indicator cleared; nothing resurrects on `FocusIn` — bookkeeping-only); `ConfigureNotify` reruns `layout_committed` at the new logical viewport (zero-sized configure keeps the previous viewport) and **kills stale focus** (target vanished ⇒ focus `None`, never dispatched); `MapNotify` ⇒ first paint; `Expose` ⇒ repaint.
- Stale-target discard (§8.4): a focus target no longer in the scene is dropped **before** any dispatch (Click/Submit/TextEdit); it is never dispatched and the focus is cleared.
- Motion: recorded (`motion_count`, `motion_lu`), never dispatched (wheel remains OQ-RND-07; hover uncommissioned).
- Buttons 2/3/4/5: recorded (`ignored_button_count`), never dispatched.
- Repaints: dirty flag set by dispatch/focus/relayout/Expose/Map; frame emitted at most once per drain cycle.

**Fixture & marker (`fixture.rs`):** now builds on `DesktopSession` (same composed scene: title / focused Button / two labels / bound TextField); marker **gains** `clicks=<n>` (impl-1/2 marker fields unchanged):

```
NEXA_DESKTOP_OK nodes=6 dl_cmds=7 text_cmds=4 placeholders=2 focus_cmds=1 sema_diags=0 clicks=0   (--dump-framebuffer path; clicks always 0)
NEXA_DESKTOP_OK … clicks=1                                                                  (window leg after the scripted scenario — CI-enforced, §8/§11)
```

**Verify binary (`bin/nexa-desktop-verify.rs`):** `--verify` (default) now creates the window **and** queues the scripted scenario to its own window (`send_event`): `Tab` (Button→TextField), `h`, `i` (engine edits `"hi"`), `Tab` (TextField→Button), `Return` (activates Button ⇒ `clicks=1`), then `WM_DELETE_WINDOW` (clean shutdown; the loop exits; window destroyed). The marker is printed from the **final presented frame** (post-scenario; `fnv1a64` of the presented bytes — on this fixture the frame equals the initial paint; the golden is unaffected). `--dump-framebuffer` is unchanged (clicks=0; golden leg byte-identical). `note_visibility` consumes `MapNotify`/`UnmapNotify` as window state (present suppression while unmapped; §7 semantics).

**Dependency posture (PD-7 / PD-46):** `Cargo.toml` gains only the sanctioned `rustix` workspace **path** edge (`vendor/rustix`, `event` feature; already in the impl-1 approved closure); `Cargo.lock` gains exactly one line (`rustix 1.0.8` under `nexa-desktop`); **zero** `source =` entries; the other closure crates untouched; `vendor/` byte-exact.

## 5. Step 3/4 — input-path integration tests (commit `0b58ec9`)

26 tests (`runtime/nexa-desktop/tests/input.rs`), all driving `handle_x_event`/`DesktopSession` host-independently — no X server: keymap two-level lookup + reverse lookup + unmapped CJK keysym; keysym classification (incl. `ISO_Left_Tab` ⇒ unmapped); button normalization; `px_to_lu` floor (incl. 3×/2× density); initial focus (Button) ≡ semantics focused ≡ focus indicator; Tab/Shift-Tab preorder wraparound; Enter/Space activate the Button (`clicks` counter); Enter-in-TextField ⇒ Submit (Space inert there); **on_focus engine contract pinned** (both edges carry `on_focus`; Button→TextField = 1 invocation, TextField→Button = second (false-edge) invocation); click hit-test dispatch at the **release point**; press/release mismatch ⇒ no activation; wheel/2nd/3rd buttons recorded-not-dispatched; motion recorded-not-dispatched; resize relayout at new LU + zero-axis no-op + stale-focus kill; focus-loss (blur) clears engine focus and the indicator; stale-target discard for Click/TextEdit; `WM_DELETE_WINDOW` / `DestroyNotify` exits; a scripted Tab/h/i/Tab/Return round trip through synthetic X11 events; `KeyRelease` accepted and inert; a different `ClientMessage` type does not close the loop. impl-1/2 regression additive: 21 painter tests untouched and green.

## 6. Clippy gate fix (commit `75fff18`) — honest record

The push at step 3 (`0b58ec9`) produced two red jobs in Nexa CI (run `52978211103`): **OQ-1 Clippy (1.100.1)** and **MSRV clippy (1.97.0)** — both `missing-debug-implementations` on `DesktopSession` (`UiRuntime`/`Scene`/`DisplayList` do not derive `Debug`). Diagnosed via the **steps API** (no log download — the sandbox network refuses log blobs); fmt was green in both; the fix is a manual `Debug` impl (mirrors `WindowSession`'s). Push `75fff18` re-observed green on both pinned channels (§11). No other gate regressed; the golden was re-verified after the fix (`c23f0e9c79cdf1ee`). Recorded here so the step-3 head's transient red is not silently dropped from the record.

## 7. Verification evidence (this head, local)

- `cargo test --locked -p nexa-desktop --lib --tests` — **48 passed / 0 failed** (21 painter + 26 input + 1 unit).
- `cargo clippy --offline -p nexa-desktop --all-targets -- -D warnings` — exit 0 (local 1.97.0).
- `cargo fmt -p nexa-desktop` then `--check` — exit 0.
- Two fresh `--dump-framebuffer` runs — byte-identical; `framebuffer_check.py` → **golden match** (`c23f0e9c79cdf1ee`).
- `python3 tools/security/unsafe_inventory.py --check` — **106 sites / 39 crates, all classified** (Δ0; `nexa-desktop` contributes 0 sites; the only `unsafe` occurrence is a doc-comment mention).
- Frozen-stage filtered diff `15229c3..HEAD` (`compiler/nexa-parser|nexa-sema|nexa-hir`) — **0 files**.
- `git diff Cargo.lock` vs impl-2 — one additive path line; **zero `source =`**.
- Local window leg: **not executed** — this sandbox has no X server (`Xvfb`/`xvfb-run`/`Xorg`/`Xephyr`/`weston` all absent; `which` returns nothing). The window path is exercised by CI under Xvfb (PD-38 posture); see §11.

## 8. The scripted scenario and the `clicks=` marker (what CI enforces)

`xvfb-run -a cargo run --locked -p nexa-desktop --bin nexa-desktop-verify` (CI window leg) creates the window, maps it, and delivers the scripted scenario to the window itself (`send_event`, server-delivered synthetic core events — no human input). Expected marker (CI quotes the identical local invocation format; the window leg's exact bytes are not quoted here — §11):

```
NEXA_DESKTOP_OK nodes=6 dl_cmds=7 text_cmds=4 placeholders=2 focus_cmds=1 sema_diags=0 clicks=1
```

The CI window leg now **requires** `grep -q "NEXA_DESKTOP_OK"` **and** `grep -q "clicks=1"` (new annotation titled `13F scripted scenario incomplete` on failure). Because the job **succeeded** at `75fff18` (both Nexa CI runs), the marker at the window leg contained `clicks=1` — the only path to that value is the full scenario completing: `Tab` → `h` → `i` → `Tab` → `Return`, with the `on_click` dispatched through `dispatch_input` at the engine rect center, plus `WM_DELETE_WINDOW` handled as a clean shutdown. The **dump/golden leg is unchanged** and its marker reports `clicks=0`. The golden (`tests/framebuffer_golden.v1.json`) is byte-unchanged — no PD-47 regeneration act was required or taken.

## 9. Limitations (honest)

- **No X server exists in this sandbox** — locally the window/event loop is unexercised beyond compile+unit/integration level; the window leg is **CI-authoritative** (PD-38). This is a resource limitation, recorded as such — not as a pass.
- **No pixel parity, no text-rasterization parity, no a11y parity** of any kind (ADR-0061/0062/0063). The golden pins this build on the CI host only.
- **Subset remains closed** (Latin/Greek/Cyrillic LTR); complex scripts remain labelled placeholders (3F/RND-INV-11); RTL/BiDi, level ≥ 1 runs, emoji/CJK excluded (OQ-TXT-03); no hinting claims.
- **Input v0.1 maps the core event set only**: no XKB extension, no `libxkbcommon`, no XInput2, no XIM/IME/compose, no clipboard/PRIMARY, no wheel/scroll (OQ-RND-07 — button 4/5 are reserved and recorded), no hover dispatch, no Tab focus ring on `Caps Lock`. `Escape` is unmapped by design. `Delete`, arrows other than Left/Right, `Caps Lock`/`Num Lock` level shifts beyond keymap levels 0/1, and all other keysyms are semantic no-ops.
- **TextField editing is engine-owned, LTR only**, code-unit cursor over the committed `State<String>`; no selection, no clipboard, no IME, no paragraph ops; the leaf paints the committed placeholder (no value pixels), as in impl-2.
- **Focus model:** focus follows pointer on primary press (parity with 10.5i/13D); blur clears engine focus; focus-in re-asserts without transition; `ConfigureNotify` relayout kills stale focus. No spatial focus navigation beyond `Tab`/`Shift-Tab`; no focus trap; no `WM` decoration negotiation (existing `WM_NAME` + `WM_PROTOCOLS` only).
- **MIT-SHM deferred** (PD-45 item 3); `XPutImage` identical bytes; **Wayland absent**; macOS/Windows remain `planned`-only; no GPU/Vulkan/GL.
- **No packaging, no release claim**; `v0.1.0-rc.1` unmoved; PR #49 owner-only; **13F-impl-4 not started** (DESKTOP_RENDERER.md + closure); **13H deferred; 13E blocked; OQ-UI-20/OQ-INV-01 deferred; 13C impl-3/4 deferred; 13D closed.**
- The marker reports **this fixture on this build** only; `clicks=1` is end-to-end scenario evidence for this scene, not a general input-conformance certification.
- `swfb_check.py` remains superseded by `tools/verify/framebuffer_check.py` (as recorded in impl-2 §9).

## 10. Scope conformance (commission criteria → disposition)

| Commission criterion | Disposition |
|---|---|
| ADR-0061 amendment accepted docs-first before code (§1–6 scope only) | **MET** — `aebd6f0`; no ambiguity required a STOP; amendment is the only operative impl-3 wording |
| X11 event loop: core events; no tokio; poll(2) on the fd; one present per iteration; no frame timer | **MET** — §4; §2 table (13F job green twice) |
| KeyPress/Release; keycode→keysym via `GetKeyboardMapping` levels 0/1 | **MET** — §4; tests pin levels/reverse lookup |
| Button 1 activates; 2/3/wheel reserved, recorded-not-dispatched; DOM-`click` press/release pair (release point) | **MET** — §4/§5 tests |
| `MotionNotify` recorded-not-dispatched | **MET** — `motion_count`/`motion_lu`; no dispatch path exists |
| `ConfigureNotify` ⇒ relayout at new logical viewport; zero-axis no-op; stale focus killed | **MET** — §5 tests |
| `FocusIn`/`FocusOut` ⇒ engine focus sync; blur clears focus (web parity); focus-in re-asserts without transition | **MET** — §5 tests |
| `Expose` repaint; `MapNotify` first paint | **MET** — impl-1 behavior preserved + visibility gating |
| `ClientMessage`/`WM_DELETE_WINDOW` + `DestroyNotify` clean shutdown | **MET** — §5 tests; window leg exits this way |
| `px`→LU integer floor normalization | **MET** — `px_to_lu` reused; tests incl. 3/2 density |
| Hit test with ADR-0052 v2 inverse scopes; `dispatch_input` write-then-dispatch; stale-target discard | **MET** — engine code unchanged; tests pin both paths |
| `Tab`/`Shift-Tab` preorder (OQ-RND-03); Enter/Space ⇒ Click at engine rect center iff `on_click`; Enter in TextField ⇒ Submit | **MET** — §5 tests; marker `clicks=1` (§8/§11) |
| Printable ASCII/Latin-1 + Backspace + Left/Right engine-owned edit (LTR) | **MET** — §5 round-trip test |
| `Escape` unmapped; IME/clipboard/hover/wheel/BiDi out of scope | **MET** — no code paths exist; ADR-0061 §5 |
| `nexa-desktop-verify --verify` runs real-connection scenario; marker gains `clicks=`; CI window leg greps it | **MET** — §4/§8; CI green with `clicks=1` grep at `75fff18` |
| Golden unchanged (any golden need ⇒ STOP/PD-47) | **MET** — `c23f0e9c79cdf1ee` re-verified twice; untouched; no regen act |
| Unsafe cap 106/39 held (Δ0) | **MET** — §7; `nexa-desktop` 0 sites |
| `Cargo.lock`: no `source =`; path-dep edge only (rustix) | **MET** — +1 line, verified in §1/§7 |
| MSRV 1.97.0 holds | **MET** — local 1.97.0 (build/fmt/clippy/tests); CI MSRV job **success** at `75fff18` |
| Tests before→after reconciliation | **MET** — 21 → 48 (+26 integration +1 lib unit); none weakened/deleted |
| One commit per step; push if reachable; zero commits = BLOCKED; no force-push; PR #49 untouched; tag unmoved | **MET** — `aebd6f0` → `6c206f0` → `0b58ec9` → `75fff18` + this report; all pushed; (§6 records the step-3 transient red and its fix) |
| CI observed via API conclusion only (no log download) | **MET** — §11 |
| No raster/parity/marketing claims; frozen stages zero touches | **MET** — §7/§9 |
| Report written | **MET** — this file |

## 11. CI evidence at `75fff18` (observed via API, not asserted; logs never downloaded)

- **Nexa CI (push, `52978424531`) — completed success; every job success**, incl. **`13F desktop (headless X11 smoke) — xvfb-run` success** (`164031319691`, incl. the new `clicks=1` grep and the golden re-check), **OQ-1 Rust Toolchain Provisioning Gate (1.100.1)** success (build/fmt/clippy/tests incl. doc-tests), **MSRV floor (1.97.0)** success, all 13D legs success.
- **Nexa CI (PR, `52978431391`) — completed success; every job success** (same job list; `13F desktop` success).
- **Nexa Release Gates (push `52978424534`; PR `52978431370`) — both completed success** (Reproducibility, SBOM, Sanitizers, Supply chain, Workflow hygiene).
- **Android 9G Integration (PR `52978431396`) — completed success.**
- **Honest disclosure — the step-3 head (`0b58ec9`) push CI (`52978211103`) was red:** `OQ-1 Clippy (1.100.1)` and `MSRV clippy (1.97.0)` — both the `missing-debug-implementations` lint on `DesktopSession` (steps API: step 7/6 `failure`; fmt and build steps `success`; 13F desktop leg **success** at that head too). Fixed in `75fff18` (§6); both channels re-observed green. Per-job 13F outcome at `75fff18` observed only at **conclusion** level — the CI job logs are not downloadable from this sandbox (`results-receiver.actions.githubusercontent.com` EOF; unchanged limitation from impl-1/2), so the per-line marker bytes from CI are **not** quoted; the `clicks=1` enforcement lives in the job's `grep -q` and the job is green.
- Previous known-good heads (`6498ddf`, `89a9564`, `edb5990`) had Nexa CI 3/3 green; `75fff18` extends the 13F-leg streak at the impl-3 head.
- Earlier queued/in_progress runs belonging to the superseded step-3 head (`52978217373`) are recorded as superseded, not as current-state evidence.

## 12. Open items handed to the owner

- PR #49 merge decision (owner-only); `v0.1.0-rc.1` tag unmoved.
- 13F-impl-4 (`docs/ui/DESKTOP_RENDERER.md` + closure material) — **not started, by design**.
- Decision point: whether any future slice re-attempts local X11 observation (e.g. a different sandbox image with Xvfb) — currently CI-authoritative by necessity.
- `Tab` focus wraparound with a single focusable node, and `Space` activation of a disabled-but-focused button, are covered by engine guards but could gain explicit tests in a later slice if the owner wants a frozen scenario matrix.
- Supply-chain / SBOM legs remain informational-only, never a release gate flip.

## 13. Sources

`docs/decisions/ADR-0061-linux-display-subsystem-x11-first.md` (impl-3 amendment, `aebd6f0`), `docs/architecture/PHASE_13_13F_DESKTOP_RENDERER_DESIGN.md` §5/§7/§8/§12, `.github/workflows/ci.yml` (13F desktop job, L404–479), `runtime/nexa-desktop/{src/input.rs,src/session.rs,src/x11_present.rs,src/fixture.rs,src/lib.rs,src/bin/nexa-desktop-verify.rs,tests/input.rs,tests/painter.rs}`, `tools/verify/framebuffer_check.py`, `tools/security/unsafe_inventory.py`, `reports/PHASE_13_13F_IMPL_2_REPORT.md`, CI runs enumerated in §11.
