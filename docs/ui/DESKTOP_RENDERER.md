# Desktop Renderer (Phase 13 / 13F, v0.1)

Status: in-scope, normative for the `runtime/nexa-desktop` Linux desktop
renderer as of 13F-impl-4 (2026-12-31, 13F closure). Normative sources:
`docs/architecture/PHASE_13_13F_DESKTOP_RENDERER_DESIGN.md` (the design;
rationale, not user-facing), `docs/decisions/ADR-0061-linux-display-subsystem-x11-first.md`
(impl-1 acceptance + the 2026-12-31 impl-3 amendment),
`docs/decisions/ADR-0062-linux-rendering-backend-software.md`, and
`docs/decisions/ADR-0063-linux-text-pipeline.md` (impl-2 acceptance), plus
PD-45/PD-46/PD-47 (`docs/release/PHASE_13_DECISIONS.md`). The Android Canvas
renderer remains the glyph-faithful reference; this document is **not** a
release artifact and makes **no packaging claim** (PD-1/PD-6; nothing is
published, signed or distributed).

## 1. What the desktop renderer is (and is not)

The 13F desktop renderer draws engine-produced **DisplayLists** (the same
integer-LU command buffers the Android and web paths consume) into a single
X11 top-level window on Linux, and owns that window's event loop. It does
**not** execute Nexa programs; there is no app runtime in the desktop path.
The interface boundary is the DisplayList, the Scene, the Semantics IR, and
the X11 core protocol (§2, §5).

It is a **v0.1 subset**: exactly what this document lists. Anything not
listed does not exist — no Wayland, no GPU path, no IME, no scroll/gesture
model, no clipboard, no live regions, no packaging, no parity and no
screen-reader claim (§6–§9). macOS and Windows are `planned` only (one line:
nothing is implemented or verified there).

## 2. The window contract (X11)

One top-level window, created at startup, ever:

- **Display:** X11 core protocol only, via the vendored `x11rb` (path
  dependency; zero crates.io — PD-7/PD-46). MIT/Apache-2.0. One connection,
  one window, one GC. No XCB/Xlib/EGL anywhere.
- **Depth gate (fail-closed):** the screen must report **24/32-bit
  TrueColor**; anything else is a startup error naming the depth. There is
  no degraded-paint path. Hosts with non-TrueColor visuals are unsupported
  in v0.1, not "supported with artifacts".
- **Byte order:** little-endian hosts only (x86_64 CI and all current
  targets); a big-endian host fails closed rather than presenting wrong
  colours.
- **Presentation:** core `XPutImage` only. **MIT-SHM is deferred** (PD-45
  item 3) — never negotiated, never probed, never silently selected. The
  ZPixmap bytes presented are identical to the buffer-golden leg's bytes.
- **Window manager:** `WM_NAME` (UTF-8) and `WM_PROTOCOLS`/`WM_DELETE_WINDOW`
  are set; WM-provided decorations are owned by the WM — **the app draws no
  chrome (documented non-claim, ADR-0061 §6)**. No `_NET_WM`
  negotiation beyond this set exists in v0.1.
- **Event loop:** a single UI thread (ADR-0057) blocks in `poll(2)` on the
  X11 connection fd (via the vendored `rustix` path edge; no tokio/reactor;
  no frame timer armed in v0.1). Event bursts drain fully, then **at most
  one frame is presented per loop iteration** (dirty-flag rule).
- **Lifecycle:** `MapNotify` ⇒ first paint; `UnmapNotify` ⇒ stop presenting
  (process stays alive; no suspend/resume policy is claimed);
  `Expose` ⇒ repaint; `ConfigureNotify` (width/height ≠ 0) ⇒ root viewport
  change ⇒ `layout_committed` rerun ⇒ new DisplayList ⇒ repaint/present
  (a zero-sized `ConfigureNotify` keeps the previous viewport);
  `FocusIn`/`FocusOut` ⇒ engine focus sync (§5); `ClientMessage` carrying
  `WM_DELETE_WINDOW`, or `DestroyNotify` ⇒ clean shutdown (window destroyed,
  exit 0). A close request never leaves the process half-torn-down.
- **Resize:** relayout at the new logical viewport. Density is a *renderer
  input* only (OQ-RND-09 unchanged); font-scale change = new metrics table =
  relayout with a new `metrics_id` (ADR-0025/0027 posture). Resize never
  re-shapes; shapes stay cached keyed by (committed tree, dir) as elsewhere.
- **Determinism:** there is no wall-clock input anywhere in the dispatch
  path. The same call sequence against the same composition produces
  byte-identical display lists; the scripted verify scenario (Tab/`h`/`i`/
  Tab/Return/`WM_DELETE_WINDOW`, delivered as server-synthetic core events
  to the window — no human input) is the CI gate's input driver.

## 3. Supported subset — commands

The painter fails closed on exactly these twelve commands (an unknown
command is a `PaintError`, never a silent skip; scopes must balance):

`fill_rect` · `push_clip` · `pop_clip` · `draw_text` · `text_placeholder` ·
`draw_image_placeholder` · `present_native_leaf` · `focus_indicator` ·
`push_transform` · `pop_transform` · `push_opacity` · `pop_opacity`

- **Clips and transforms/opacity compose exactly as the engine emits them**
  (`push_*`/`pop_*` balanced pairs; permille multiply floor rule; saturating
  add; inverse translation scopes for hit testing per ADR-0052 v2). The
  shim goldens and the tests pin the balance.
- **`draw_image_placeholder`**: images never decode; a labelled placeholder
  is drawn and the diagnostics counter increments.
- **`text_placeholder`**: engine `TextPlaceholder` (RND-INV-11) — a visible
  labelled placeholder plus diagnostics; never invisible output, never a
  substituted render.
- **`present_native_leaf`**: see §5 — labelled placeholder only; **no
  OS-native widget embedding exists** (engine-owned `TextField` is the only
  native-leaf posture).
- **`focus_indicator`**: stroked ring painted by the CPU painter at the
  engine-supplied rect with the paint token resolved from the list (9E
  form); focus never changes geometry (RND-INV-10).
- Unsupported structural failures refuse the frame (nothing presented);
  renderable failures paint the labelled placeholder and proceed with the
  counter incremented.

## 4. Supported subset — text (ADR-0063)

Text is drawn from the engine's shaped runs (engine measures — rustybuzz —
and is unchanged): the desktop path rasterizes coverage from the **same
bundled faces at the same indices** via the vendored **swash 0.2.11**
(commit-SHA pinned, strict provenance — `vendor/DESKTOP_TEXT.md`). The
desktop never re-shapes, never re-measures, never substitutes, never
falls back — missing faces are a **startup error**, not a per-node
fallback.

**Admitted v0.1 subset** (closed codepoint set — anything else is a visible
labelled placeholder + counted diagnostic `desktop-unsupported-script`,
never partial paint-through):

- Scripts: `Latn`, `Grek`, `Cyrl`; paragraph/run direction LTR (bidi
  level 0); `base_dir == Ltr`.
- Codepoints: printable ASCII `U+0020..U+007E`; Latin-1 letters
  `U+00C0..U+00D6`, `U+00D8..U+00F6`, `U+00F8..U+00FF`; Latin Extended-A
  `U+0100..U+017F` and Extended-B letters `U+0180..U+024F`; Greek
  `U+0370..U+03FF`; Cyrillic + Cyrillic Supplement `U+0400..U+052F`; plus
  the singles `U+2013`, `U+2014`, `U+2018`, `U+2019`, `U+201C`, `U+201D`,
  `U+2026`.
- Cluster slices: contiguous and non-empty; faces in the bundled stack;
  the `metrics_id` (shaper/font-scale identity) must equal the viewport's
  — mismatch ⇒ the frame is refused (fail-closed).
- **Startup face gate:** the ten bundled faces are sha256-checked at
  startup against the committed `vendor/fonts/noto` record; any drift
  refuses startup. OFL 1.1 faces, shipped in-tree.
- **Hinting posture:** `.hint(false)` — no grid fitting, no hinting
  programs, default outline scaling. No hinting/autohinting quality bar is
  claimed; `metrics_id` is unchanged (shaping is unchanged).

**Not text** (documented non-claims, not bugs): RTL runs and bidi reordering
(engine outputs visual-order LTR runs; embedded RTL is placeholder),
Devanagari, Arabic, Hebrew, Thai and every complex script, emoji and CJK
(OQ-TXT-03 — not in the bundled stack), mixed-level runs, glyph
substitution inside a cluster on exotic OpenType features, kerning across
cluster boundaries, subpixel/hinting/gamma claims (GFX-R-07), font fallback
beyond the bundle, text-rasterization parity with any host (ADR-0063 §8).
Glyph pen positions agree across hosts by construction; coverage and ink
do not (anti-aliasing differs by rasterizer).

## 5. Supported subset — input and native leaves

Events are exactly the v0.1 set, nothing else. All conversions happen
integer-floor `px`→LU (`px_to_lu`, RA §8.2); hit testing is reverse paint
order with v2 inverse-scope translation mapping; a disabled target is
dropped; a stale (unmounted) target is discarded before any dispatch;
dispatch is ADR-0051 write-then-dispatch — `ValueNotWritten` ⇒ dropped,
never delivered.

- **Click** (button 1 only): `ButtonPress` records the position;
  `ButtonRelease` performs the click **at the release point** iff the
  press/release pair is primary (DOM-`click`-like pair rule); a release
  with no matching press dispatches nothing. Dispatch lands via hit
  testing; an enabled `on_click` target is activated.
- **Keyboard**: `Tab`/`Shift-Tab` move engine focus in preorder of
  focusable nodes (derived order; OQ-RND-03 unchanged; wraps).
  `Enter`/`Space` on a focused `Button` ⇒ `Click` at the engine rect
  center (px → LU integer floor), iff the node declares `on_click` and is
  enabled. `Enter` in a focused `TextField` with `on_submit` ⇒ `Submit`.
  `Escape` is **not mapped** (deliberately — same posture as web).
- **TextField editing (engine-owned, LTR only)**: printable keys
  (ASCII/Latin-1), `Backspace`, and `Left`/`Right` act on a focused
  `TextField` — the desktop client never edits pixels or overlays a
  widget; the engine inserts/deletes/moves the cursor in the bound
  `State<String>` through `dispatch_input(TextEdit …)` before the handler
  runs. No selection, no clipboard, no IME, no paragraph ops.
- **Focus**: focus-follows-pointer on primary press (parity with 10.5i /
  13D); `FocusOut` (host blur) clears engine focus exactly as the web
  proxy's `blur` path does; `FocusIn` re-asserts without transition;
  `ConfigureNotify` relayout kills stale focus (target vanished ⇒ focus
  cleared, never dispatched); the focus indicator is engine-painted.
- **Motion/wheel**: `MotionNotify` is recorded and **never dispatched**
  (hover semantics are not commissioned). Wheel buttons 4/5 (and 6/7) are
  reserved — recorded, never dispatched (OQ-RND-07). Buttons 2/3 are
  recorded, never dispatched. Unmodified `Caps Lock`/`Num Lock`
  level-shift handling beyond keymap levels 0/1 does not exist.
- **Native leaves** (`present_native_leaf`): v0.1 paints a **labelled
  placeholder** for anything that renders a native slot (no OS-native
  widget embedding exists). The `TextField` is engine-owned and painted by
  the renderer — **three mechanisms across hosts (DOM proxy / Android host
  overlay / engine-owned here), one semantic contract, zero pixel
  equality**. Secret leaves do not exist.
- **IME**: none of any kind. **Clipboard/PRIMARY**: none. **XInput2 raw
  events**: none (X11 core suffices v0.1). **Level ≥ 1 biDi**: none.

## 6. Accessibility (v0.1)

**Accessibility (v0.1): no screen-reader support; keyboard-operable; not AT-SPI exposed; other desktop OSes `planned`.**

**No parity claim with Android TalkBack or web ARIA.**

- There is **no AT-SPI/ATK projection** in v0.1 (owner-ratified non-claim,
  F6): no at-spi2-core, no `libatspi`/`libatk` FFI, no D-Bus client, no
  registry daemon, no Orca participation is claimed, tested or implied.
  Headless CI has no a11y bus; asserting one would be a claim with zero
  evidence (PD-9/PD-38).
- **In scope and claimed (smoke-observed only):** keyboard operability
  inside the app — focus order (Tab/Shift-Tab), activation
  (Enter/Space on a focused Button), the visible focus indicator
  (engine-painted stroke), focus sync on `FocusIn`/`FocusOut` — asserted
  by the headless dispatch tests and the scripted CI scenario, never by an
  external assistive technology.
- Restoration (AT-SPI projection) is its own commission (own ADR; reopens
  this non-claim; touches the crate allowlist).
- Recorded limitations: `docs/release/KNOWN_LIMITATIONS.md` ("Phase 13F
  impl-4 addendum"), `docs/release/UI_CAPABILITY_INVENTORY.md` row UI-15.

## 7. Parity scope (what holds vs Android/web, and what never does)

Layout is NFR-LAY-01-shaped by construction — the same `nexa-ui` engine,
the same integer LU math, the same density-ratio rule; the desktop crate
adds no geometry math of its own. Holds for the desktop path:

- Layout geometry for identical inputs (integer LU; absolute edges via the
  exact density rule). 9C Layout IR unchanged; the desktop consumes
  `layout_committed`.
- Scene structure/identity/order (RND-INV-1/2/3); DisplayList determinism
  and canonical serialization; `list_version` rules (v1 + v2 transform /
  opacity scopes from 13C-animations, consumed unchanged via ADR-0052).
- Command paint order; balanced clip/transform/opacity; saturating ops.
- Hit testing semantics (reverse paint, v2 inverse map, disabled drop,
  ADR-0051 write-then-dispatch, fail-closed `ValueNotWritten`,
  stale-target discard).
- NavStack/AnimationClock determinism (same input sequence ⇒ same stack /
  progress / list) — the v0.1 loop arms no frame timer; animations are
  composed by the engine, not driven by the desktop host.
- Semantics tree roles/labels/order (Semantics IR §3.1); focus preorder
  (OQ-RND-03).
- The `metrics_id` gate (mismatch ⇒ frame refused).
- Text position/advance exactness **within the §4 subset** (positions come
  from the engine; pen positions agree by construction; ink does not).
- **Deterministic frame artifacts on this host:** two consecutive
  `--dump-framebuffer` runs are byte-identical; the committed golden
  (`c23f0e9c79cdf1ee`) pins this build's bytes on the CI runner.

**Measured vs by construction (honest split):** identity of implementation
(same engine crate, zero engine edits in 13F) plus both-hosts CI green is
the *measurement* that exists today; an Android↔desktop artifact-corpus
cross-check was **never commissioned** (F14 deferred — identical to the
13D/D5/D6 handling). Layout-geometry identity is therefore a
**construction claim**, not a measurement; it is stated as such and not
rounded up.

**Never claimed:** pixels/rasterization/hinting/gamma/glyph substitution
(GFX-R-07); glyph fidelity outside the §4 subset (placeholder + diagnostic
is the specified behavior); emoji/CJK (OQ-TXT-03); accessibility parity;
IME/RTL policy; scroll/gesture/hover/pointer-move; frame pacing (only the
deterministic per-tick integer math is claimed, and none is exercised in
v0.1); feature parity with any framework; performance/frame-time figures
(13H deferred); window decorations/themes (WM-owned); cross-distro/cross-WM
rendering (X11 core only; compositors differ); release or packaging of any
kind; iOS parity (NFR-LAY-01 iOS clause; 13E blocked, PD-9).

## 8. Verification, CI posture, and the blocked pixel leg

- **Buffer/golden leg (local + CI):** `cargo test --locked -p nexa-desktop
  --lib --tests` (48 tests: 21 painter + 26 input-path + 1 unit) and
  `cargo run --locked -p nexa-desktop --bin nexa-desktop-verify --
  --dump-framebuffer <path>` then `python3 tools/verify/framebuffer_check.py
  <path>` — **golden match required** (`fnv1a64 c23f0e9c79cdf1ee`); the
  golden pins this build on this runner only (not parity evidence).
- **Window leg (CI-authoritative, PD-38/PD-47):** the `13F desktop
  (headless X11 smoke) — xvfb-run` job (Nexa CI only; never
  `continue-on-error`) creates the window, maps it, and runs the scripted
  scenario (`Tab`/`h`/`i`/`Tab`/`Return`/`WM_DELETE_WINDOW` sent to the
  window itself via `send_event`; **no human input**). The job requires
  the marker `NEXA_DESKTOP_OK … clicks=1` (button `on_click` invocations at
  the end of the script) and re-runs the golden check after the window
  leg. If the job cannot provision, the 13F display gate is recorded
  **UNMET** — never green-by-default.
- **Marker contract:** `NEXA_DESKTOP_OK nodes=<n> dl_cmds=<n>
  text_cmds=<n> placeholders=<n> focus_cmds=<n> sema_diags=<n>
  clicks=<n>`. `clicks` counts button `on_click` activations at marker
  time (always `0` on the dump path). The marker is engine counts, not
  pixels; pixel correctness lives in the framebuffer golden.
- **Both baselines:** CI on 1.97.0 (MSRV floor job) and 1.100.1 (OQ-1),
  incl. fmt (scoped, first-party) and clippy `-D warnings`; locally
  exercised on 1.97.0. Local full-workspace `cargo test` is not run
  (disk-bound sandbox); local claims are limited to the suites actually
  executed.
- **Unsafe inventory:** **106 sites / 39 scanned crates** (PD-44 cap
  unchanged; `runtime/nexa-desktop` contributes **0** sites;
  `#![forbid(unsafe_code)]`). `python3 tools/security/unsafe_inventory.py
  --check` is green.
- **Local sandbox has no X server** (`Xvfb`/`Xorg`/`Xephyr`/`weston`
  absent; no root; debian repos unreachable). The window leg is not
  locally exercisable here and is recorded as CI-authoritative only; the
  dump/golden leg is local-verified. CI job conclusions are observed via
  the GitHub API; job log bytes are not quoted (sandbox network refusal —
  unchanged from impl-1/2/3).
- The docs link gate, `python3 tools/release/ui_inventory_check.py
  --check`, and both Release Gates workflows hold. Fixture corpus
  (`tests/web/fixtures/`) is untouched.

## 9. Non-goals, deferrals, and revisit criteria

| Item | Status | What unblocks (revisit criterion) |
|---|---|---|
| Wayland | **Never claimed in v0.1** (ADR-0061) | Own commission + ADR-0061 amendment; a headless compositor leg (e.g. weston) in CI; XWayland behaviour documented, not verified |
| MIT-SHM presentation | **Deferred** (PD-45 item 3) | PD-3 disposition + cap decision (or a crate wrapping it safely); zero-capability-gain FFI rejected |
| AT-SPI/ATK projection | **Not in v0.1** (F6 non-claim) | Own commission + own ADR; at-spi2-core/libatspi availability in CI; crate allowlist review — reopens the §6 non-claim |
| XInput2 / XIM / IME / compose | None | Own commission per surface; v0.1 core protocol suffices for the scenario set |
| Clipboard (`PRIMARY`/`CLIPBOARD`) | None | Own commission; avoided in v0.1 deliberately (PD-14-adjacent surface) |
| Wheel/scroll (OQ-RND-07) | Reserved, 4/5 recorded-not-dispatched | Own commission; hit-test + dispatch design for scroll views (13C scope) |
| Hover dispatch | Motion recorded-not-dispatched | Own commission; requires hover semantics in the engine input model (RA §8.5) |
| Complex scripts (Arabic/Hebrew/Devanagari/Thai/CJK/emoji) | Placeholder + `desktop-unsupported-script` | F3 sub-decision (admit bundled complex-script faces; one-line classifier change + fixtures); OQ-TXT-03 unchanged |
| BiDi / level ≥ 1 runs | None | New shaping-paragraph commission (engine work, not renderer) |
| macOS / Windows desktop | `planned` only | Own commissions per platform; PD-9 device/runner constraints |
| GPU (EGL/Vulkan/GL/web-gpu) | Never in v0.1 | ADR-0062 revisit only; would be a new backend ADR |
| Packaging / installers / signing | None | PD-1/PD-6 — out of scope for 13F entirely |
| Frame timer / animations on desktop | No frame timer armed in v0.1 | Animation commission (9F) extended to the desktop loop; scripted-clock determinism required |
| `Caps Lock`/`Num Lock` level-shift | Beyond keymap levels 0/1 | Keymap level-shift commission |
| Window decorations / theming | WM-owned (non-claim) | WM integration commission (explicitly not planned; §2) |

## 10. What this document does not cover

13G/13H/13I/13J (and 13E, 13K–13N) are untouched and uncommissioned;
13C impl-3/impl-4 remain deferred/unstarted (PD-31); 13E remains
BLOCKED-resource (PD-9); 13H deferred; 13D closed; PR #49 (open; owner-only
merge), the tag `v0.1.0-rc.1`, and the recovery branch are untouched;
the frozen parser/sema/HIR are untouched; no release, packaging, marketing
or comparative claim is made or implied. No open question (`OQ-UI-20`,
`OQ-INV-01`, `OQ-A11Y-*`, `OQ-TXT-03`, `OQ-RND-*`, `OQ-PRV-*`) is resolved
by this document. The phase is **not** closed — this document closes the
13F sub-phase only.

## 11. Pointers (rationale, not normative for consumers)

- Design: `docs/architecture/PHASE_13_13F_DESKTOP_RENDERER_DESIGN.md` (§5
  execution order, §7 windowing/lifecycle, §8 input path, §9 a11y
  non-claim, §10 CI verification, §12 execution order, §14 parity scope,
  §15 exit-gate reconciliation); design report `reports/PHASE_13_13F_DESIGN_REPORT.md`.
- ADRs: `docs/decisions/ADR-0061-linux-display-subsystem-x11-first.md`
  (impl-1 acceptance + 2026-12-31 impl-3 amendment),
  `docs/decisions/ADR-0062-linux-rendering-backend-software.md`,
  `docs/decisions/ADR-0063-linux-text-pipeline.md` (impl-2 acceptance).
- Limits/inventory: `docs/release/KNOWN_LIMITATIONS.md` ("Phase 13F
  impl-4 addendum"), `docs/release/UI_CAPABILITY_INVENTORY.md` (UI-15).
- Closure audit: `reports/PHASE_13_13F_REPORT.md`. Per-slice reports:
  `reports/PHASE_13_13F_IMPL_{1,2,3}_REPORT.md`.
- CI: `.github/workflows/ci.yml` (`13F desktop (headless X11 smoke) — xvfb-run`;
  Nexa CI only); verification: `tools/verify/framebuffer_check.py`,
  `tools/security/unsafe_inventory.py`; golden: `runtime/nexa-desktop/tests/framebuffer_golden.v1.json`;
  verify binary `runtime/nexa-desktop/src/bin/nexa-desktop-verify.rs`.
