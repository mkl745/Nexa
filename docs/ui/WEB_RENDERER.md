# Web Renderer (Phase 13 / 13D, v0.1)

Status: in-scope, normative for the `runtime/nxr-web` wasm Canvas-2D web
renderer as of 13D-impl-4 (2026-12-30). Normative sources:
`docs/architecture/PHASE_13_13D_WEB_RENDERER_DESIGN.md` (the design; rationale,
not user-facing), `docs/decisions/ADR-0058-web-renderer-canvas2d-pull.md` and its
amendments (incl. the 2026-12-30 impl-4 amendment), ADR-0059, ADR-0060, and
PD-36/PD-37/PD-38 (`docs/release/PHASE_13_DECISIONS.md`). The Android Canvas
renderer remains the glyph-faithful reference; this document is **not** a
release artifact and makes **no packaging claim** (PD-6/PD-1; the wasm bundle
is not published).

## 1. What the web renderer is (and is not)

The 13D web renderer draws engine-produced **DisplayLists** (the same
integer-LU command buffers the Android path consumes) onto a 2D canvas, inside
a verify page
(`tools/web/verify/`: `index.html`, `host.js`, `painter.mjs`, `faces.mjs`,
`events.mjs`, `proxy.mjs`, `a11y.mjs`). It does **not** execute Nexa programs
in the browser; there is no app runtime in the web path. The interface
boundary is the DisplayList, the canonical frame artifact
(`runtime/nxr-web`, §3), and the event boundary (§4).

It is a **v0.1 subset**: exactly what this document lists. Anything not
listed does not exist — no Nexa-to-wasm app compilation, no IME, no
scroll/gesture model, no live regions, no packaging, no parity and no
screen-reader claim (§7, §8).

## 2. The frame artifact (what the host consumes)

Per frame, the wasm exports (pull boundary — the host pulls, the engine never
pushes): `nxr_web_frame`, `nxr_web_artifact_ptr/len`,
`nxr_web_frame_sequence`, `nxr_web_error_ptr/len`, `nxr_web_set_scenario`,
`nxr_web_event_reserve`, `nxr_web_dispatch_event`. The canonical artifact is
deterministic JSON (sorted keys, engine-serialized) carrying:

| Key | Content |
|---|---|
| `artifact_version` | `1` (additive-only changes; old readers unaffected) |
| `frame` / `frame_sequence` | Frame counter (integer) |
| `capabilities` | Static capability table (`native_slots: false`, `v2_commands: true`, `a11y: false`; the a11y projection in §6 is a host behavior carried by this document, not a table flag) |
| `theme_id` + `theme` | Theme identity + resolved token table (v0.1: `nexa-light`) |
| `faces` + `faces_license` | Bundled Noto Sans subset faces (weight 400), byte-verified against the manifest at load; OFL 1.1 |
| `list` | The DisplayList (`list_version` 1/2, integer-LU commands, v2 transform/opacity scopes; additive §6.5 glyph payload for `draw_text`) |
| `semantics` | **(impl-4, additive)** The engine's canonical Semantics IR document (A11Y §3.1: `{version, layout_version, viewport_dir, root, diagnostics}`), spliced verbatim from `SemanticsIr::to_json()` — never re-derived or re-mapped inside the engine. Validation (`parse_and_validate`) requires the key and fails closed on any violation. Older fixtures without it are refused. |

Determinism: same inputs ⇒ byte-identical artifact (no wall clock, locale,
randomness, threads; the host clock is `rAF` floored to integer ms, or the
`?now_ms=<int>` pin for deterministic replay). Fixtures
(`tests/web/fixtures/*.json`) are committed goldens, re-verified byte-identical
by `dump_fixtures --check`.

## 3. Supported subset — commands

The capability table and the painter agree on exactly these twelve commands
(fail-closed on anything else — an unknown command is a
`[structural-error]` throw, never a silent skip):

`fill_rect` · `push_clip` · `pop_clip` · `draw_text` · `text_placeholder` ·
`draw_image_placeholder` · `present_native_leaf` · `focus_indicator` ·
`push_transform` · `pop_transform` · `push_opacity` · `pop_opacity`

- **Clips and transforms/opacity compose exactly as the engine emits them**
  (`push_*`/`pop_*` balanced pairs; permille multiply floor rule; saturating
  add). The shim goldens and the host tests pin the balance.
- **`draw_image_placeholder`**: images never decode; a labelled placeholder is
  drawn and the diagnostic counter increments.
- **`text_placeholder`**: engine `TextPlaceholder` (RND-INV-11) — a labelled
  visible placeholder plus a diagnostics count; never an invisible or silently
  substituted render.
- **`focus_indicator`**: stroked ring painted by the canvas at the
  artifact-supplied rect with the artifact-resolved paint token (9E form);
  focus never changes geometry (RND-INV-10).
- **`present_native_leaf`**: see §5.

## 4. Supported subset — text (ADR-0060)

Text is drawn **per shaped cluster** from the engine's §6.5 payload
(`face`/`script`/`level`/`advance`/`glyphs{id,x,y,cluster}`) with
`fillText`; the JS layer never re-measures (`measureText` is never called for
geometry) and never reorders.

**Admitted v0.1 subset** (closed codepoint set — anything else is a visible
labelled placeholder + counted diagnostic `web-unsupported-script`, never
partial paint-through):

- Scripts: `Latn`, `Grek`, `Cyrl`; paragraph/run direction LTR (`level` 0).
- Codepoints: printable ASCII `U+0020..U+007E`; Latin-1 letters
  `U+00C0..U+00D6`, `U+00D8..U+00F6`, `U+00F8..U+00FF`; Latin Extended-A
  `U+0100..U+017F` and Extended-B letters `U+0180..U+024F`; Greek `U+0370..U+03FF`;
  Cyrillic + Cyrillic Supplement `U+0400..U+052F`; plus the singles
  `U+2013`, `U+2014`, `U+2018`, `U+2019`, `U+201C`, `U+201D`, `U+2026`.
- Font: the bundled vendored Noto Sans subset (`sans-latin` face, OFL 1.1;
  bytes embedded in and verified from the artifact) — no system fonts, no
  fallback, ever.
- Run/cluster structure: cluster slices contiguous and non-empty; faces in
  the manifest; `metrics_id` (shaper/font-scale identity) must match the
  artifact's — mismatch ⇒ frame refused (fail-closed). See
  `docs/architecture/PHASE_13_13D_FONT_FEATURE_DEFAULTS.md` for the shaping
  feature-defaults annex.

**Not text**: RTL runs (Arabic renders as the placeholder), level ≥ 1 runs
(mixed Latin/Hebrew), Devanagari and every complex script, emoji and CJK
(OQ-TXT-03 — not in the bundled stack), glyph substitution *inside* a cluster
on exotic OpenType features, BiDi reordering (engine outputs visual-order
runs; web draws in given order), kerning across cluster boundaries (engine
advances govern, correct by construction), subpixel/hinting/gamma (GFX-R-07),
font fallback beyond the bundle. These are documented non-claims, not bugs.

## 5. Supported subset — input and native leaves

Events are exactly the UI-2027 set, nothing else: `click` (integer px +
density num/den), `text_edit` (value), `submit`, `focus` (`focused` bool),
`key` (`tab` | `enter` | `space`, with `shift`). The host normalizes DOM
events to that JSON; conversion happens inside wasm (`px_to_lu`, integer
floor rule); hit testing is reverse paint order with v2 inverse-scope
translation mapping; a disabled target is dropped; a stale (unmounted)
target is discarded; dispatch is ADR-0051 write-then-dispatch —
`ValueNotWritten` ⇒ dropped, never delivered.

- **Click**: canvas click ⇒ hit test against the committed render; outcome
  codes are recorded on `window.__nxa_outcomes` (outcome `1` ⇒ the host
  re-frames). No hit ⇒ no dispatch.
- **Keyboard**: `Tab`/`Shift-Tab` move engine focus in preorder of focusable
  nodes (derived order; OQ-RND-03 unchanged). `Enter`/`Space` on a focused
  `Button` ⇒ `Click` at the engine rect center. `Escape` is **not
  mapped** (no back semantics on web — recorded). Hover, pointer-move,
  scroll, wheel, gestures: **not modelled** (RA §8.5; OQ-RND-07).
- **Native leaves** (`present_native_leaf`): v0.1 supports the
  `TextField` slot only. The `TextField` semantic/native leaf is a
  host-owned, uncontrolled DOM `<input type="text">` absolutely positioned
  at the engine rect in integer px — never content-resized, never
  re-geometried (RND-R-11; engine owns geometry, host owns editing
  mechanics). `native_slots` stays **`false`** in the capability table:
  native leaves are DOM elements the host owns; they are not engine-painted
  slots. An unsupported slot kind renders a labelled placeholder + counter
  (never silently dropped); a `TextField` that cannot be established is a
  **hard diagnostic — the frame is aborted** (fail-closed). `Button` stays
  canvas-painted + a11y-projected (a proxy button is a legal later
  addition, not scheduled). Secret (password) proxies exist only behind
  the verify page's `?secret=1` hint — the artifact carries no secrecy
  signal in v0.1.
- **IME**: none of any kind. Editing flows only through the proxy's
  `text_edit` boundary; no keydown-to-text assembly.

## 6. Supported subset — accessibility projection (impl-4)

The frame carries the engine Semantics IR in `semantics`. The verify host
projects it onto a **visually-hidden ARIA shadow layer** — a parallel
semantics surface, not a second UI — plus the proxy embodiment for
`text_input`:

- The canvas carries `aria-hidden="true"` and is removed from the tab
  order; the layer
  (`#nxr-a11y-layer`, `clip`-style visually-hidden CSS, `pointer-events:
  none`, never painted or resized) carries `aria-hidden="false"`.
- **One element per semantic node**, except `text_input` — the `text_input`
  node is embodied by the DOM `<input>` proxy (implicit `role="textbox"`,
  synced `aria-label` from the engine-resolved label, `aria-disabled`,
  `tabindex`). A hidden duplicate textbox would be an unusable duplicate
  focus stop; the layer omits `text_input` nodes. Every other node gets
  exactly one layer element. The proxy manager keys leaves by the
  DisplayList spelling (`1:0`) while the semantics tree spells the same
  committed identity as `context:1@0`; the verify host bridges the two
  serializations with a fail-closed codec
  (`tools/web/verify/ids.mjs`; the artifact bytes are untouched).
- Roles map 1:1: `button`→`role="button"`; `text`→`role="text"`;
  `heading`→`role="heading" aria-level="1"` (the v1 role vocabulary has no
  level — always 1); `image`→`role="img"`;
  `scroll_view`→`role="region"` (plus `aria-label` when any);
  `container`→`role="group"` (structural).
- Labels are the engine-resolved §3.2 strings, in full — screen readers see
  words, never per-glyph fragments (design §6.4). Missing labels on
  interactive nodes remain **engine diagnostics** (RND-INV-9), surfaced by
  the host (`console.info`) and counted — never invented, never faked.
- `aria-disabled` mirrors `state.disabled`. Tab order equals the engine
  `focus_order` preorder via `tabindex = focus_order + 1` on tabbable host
  elements (positive tabindex inside a closed verify-host widget — not a
  general-web pattern).
- **Live regions do not exist in v0.1**: `checked`/`expanded`/`busy` are
  always `null` in the artifact (the validator rejects anything else) and
  the projection never emits `aria-live`/`role="status"`/`role="alert"`. No
  announce vocabulary exists or is invented.
- **Focus sync is round-trip, never a steal**: the artifact's
  `state.focused` node drives DOM `focus()` on its element (the proxy for
  `text_input`, else the layer element), only when `document.activeElement`
  differs — no stealing, no redundant `focus()` calls. DOM `blur` mirrors
  back as `Focus{focused:false}` through the impl-3 boundary **only while
  the latest artifact still marks that node focused** (the host updates its
  held artifact *before* applying DOM focus, which is what disambiguates
  genuine blurs from sync artifacts). Focus restoration on unmount remains
  unimplemented (the engine clears focus to none — unchanged).
- Engine diagnostics (missing labels etc.) are surfaced on the apply path
  and counted; they are not fatal on their own (the frame was committed by
  the engine). A structurally invalid semantics document refuses the frame
  before any host dereferences it (fail-closed).
- Determinism: the layer is a pure function of the artifact bytes (no wall
  clock, no locale, no randomness); re-applying the same artifact is a
  no-op.

**Non-claims (hold in v0.1, verbatim from the design's non-goal list):**
no screen-reader verification was performed on any host (no
NVDA/VoiceOver/TalkBack session) — the projection is asserted **structurally
only** (Leg A recording-DOM assertions, CI pixel-smoke structural markers);
no accessibility parity with Android/TalkBack or any platform behavior;
NFR-A11Y-01 wording unchanged; `OQ-A11Y-*` untouched; live regions not in
v0.1; `native_slots: false` unchanged. See
`docs/release/KNOWN_LIMITATIONS.md` ("Phase 13D impl-4 addendum") and
`docs/release/UI_CAPABILITY_INVENTORY.md` row **UI-14**.

## 7. Parity scope (what holds vs Android, and what never does)

Layout is NFR-LAY-01-shaped by construction — the same Rust code, the same
integer LU math, the same density-ratio rule. Holds for the web path:

- Layout geometry for identical inputs; scene structure/identity/order
  (RND-INV-1/2/3); DisplayList determinism and canonical serialization;
  `list_version` rules.
- Density conversion exact-integer rule (absolute edges).
- Command paint order; balanced clip/transform/opacity; v2 scope composition.
- Hit testing semantics (reverse paint, v2 inverse map, disabled drop,
  ADR-0051 write-then-dispatch, fail-closed `ValueNotWritten`).
- NavStack/AnimationClock determinism (same input sequence ⇒ same stack /
  progress / list) — verified by scripted-`now_ms` golden frame sequences.
- Semantics tree roles/labels/order; focus preorder.
- The `metrics_id` gate (mismatch ⇒ frame refused).
- Text position/advance exactness **within the §4 subset** (positions come
  from the engine; JS never re-measures).

**Never claimed:** pixels/rasterization/hinting/gamma/glyph substitution
(GFX-R-07); glyph fidelity outside the §4 subset (placeholder + diagnostic
is the specified behavior); emoji/CJK (OQ-TXT-03); accessibility parity;
IME/RTL policy; scroll/gesture/hover/pointer-move; frame pacing
(RA §11.1 — only per-tick integer math is claimed); feature parity with any
framework; performance/frame-time figures (13H deferred); release or
packaging of any kind. **Same-source parity smoke vs Android is plan-scoped
and subset-only** (shared committed-scenario fixtures, structural
expectations) — no parity claim beyond that subset; it is an impl-5
closure-milestone activity and is not implied here.

## 8. Verification, CI posture, and the blocked pixel leg

- **Leg A** — `node --test tests/web/` (zero dependencies): recording-shim
  goldens for the painter/op streams; event round-trip tests; proxy tests;
  the impl-4 a11y suite (`a11y.test.mjs`: recording-DOM assertions of this
  projection — layer build, role/aria mapping, focus sync both ways, blur
  gating, determinism, three fixture scenarios). CI job
  `13D web (recording-shim)`.
- **Leg B** — `cargo test -p nxr-web`: host-side artifact/semantics/event
  round-trip contract tests (`artifact_contract.rs`, `event_contract.rs`),
  including the focus-projection round trip
  (idle → Tab → TextField focused → Tab → Button focused → blur clears).
- **CI pixel smoke job** `web-pixel` ("13D web (pixel smoke,
  CI-authoritative)", PD-38): builds the wasm artifact, assembles the verify
  page, runs pinned Playwright + headless Chromium, and asserts **exact
  colors at integer-pixel coordinates or whole-region fill presence**
  sampled from the committed fixtures (scenarios 1, 2, 4, 6, 8, 9, 10, 11,
  12, 13 — no font rasterization assertions), plus screenshot artifacts.
  Scenarios 2 and 12 also assert the §6 ARIA contract structurally (canvas
  `aria-hidden`, layer presence, the artifact-focused node holding DOM
  focus, the proxy carrying the textbox role, the genuine-blur mirror) —
  structural facts only, never pixels of the DOM overlay, never font
  rasterization (PD-38 unchanged). **CI is the authoritative observer of
  the pixel gate; there is no local pixel claim** — the sandbox has no
  browser, jsdom rasterizes nothing, and node-canvas does not install
  here. If the Playwright/Chromium job cannot provision in CI, the job is
  not weakened and no pixel evidence is fabricated: the pixel gate is
  reported **UNMET** honestly (PD-38 posture, option-3 default until the
  owner decides otherwise for closure).
- **Idle-stop behavior** (9F §6.3): the host re-requests animation frames
  only when a dispatch reports outcome `1` (consumed/dirty). When nothing is
  dirty, no rAF is pending and the verify page is idle — zero busy loop;
  the rAF restarts on the next event/dirty. Animation pacing is not
  claimed; only the deterministic per-tick integer math is, verified by
  scripted-clock goldens.
- Both cargo baselines (CI, 1.97.0/1.100.1), fmt/clippy, the unsafe
  inventory (**106/38** — Δ0; zero unsafe operations in this slice), the
  docs link gate, and `python3 tools/release/ui_inventory_check.py --check`
  hold. Local full-workspace `cargo test` is not run (disk-bound sandbox);
  local claims are limited to the suites actually executed.

## 9. What this document does not cover

`impl-5` (closure, parity smoke, plan status line) is not started; the pixel
gate's final disposition is the owner's closure-report call; 13C-impl-3/4
remain deferred/unstarted; 13H/13E/13F/13G untouched; the frozen
parser/sema/HIR are untouched; PR #49 (open, owner-only merge), tag
`v0.1.0-rc.1`, and the recovery branch are untouched; no release, packaging,
marketing or comparative claim is made or implied. No open question
(`OQ-UI-20`, `OQ-INV-01`, `OQ-A11Y-*`, `OQ-TXT-03`, `OQ-RND-*`,
`OQ-PRV-*`) is resolved by this document.

## 10. Pointers (rationale, not normative for consumers)

- Design: `docs/architecture/PHASE_13_13D_WEB_RENDERER_DESIGN.md` (§4 text,
  §5 parity scope, §6 text pipeline, §8 input, §9 a11y projection, §10 CI
  verification, §12 execution order, §14 exit-gate reconciliation).
- ADRs: `docs/decisions/ADR-0058-web-renderer-canvas2d-pull.md` (incl. the
  2026-12-30 impl-4 amendment), `ADR-0059-wasm-toolchain-boundary.md`,
  `ADR-0060-web-text-port-per-cluster.md`.
- Limits/inventory: `docs/release/KNOWN_LIMITATIONS.md` ("Phase 13D impl-4
  addendum"), `docs/release/UI_CAPABILITY_INVENTORY.md` (UI-14).
- Feature defaults annex: `docs/architecture/PHASE_13_13D_FONT_FEATURE_DEFAULTS.md`.
- Verify harness: `tools/web/verify/`; fixtures: `tests/web/fixtures/`;
  pixel smoke: `tools/web/pixel_check.mjs`; CI: `.github/workflows/ci.yml`
  (`web-recording-shim`, `web-pixel`).
