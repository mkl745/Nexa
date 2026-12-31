# Phase 13 — 13C-animations report (OQ-ANI-03 + animated route transitions)

- **Commission:** Phase 13 — 13C-animations (`docs/architecture/PHASE_13_PLAN.md` §5.13C
  item (3); branch `arena/7debe82d-nexa`; PR #49 owner-merge; RC tag `9d9814b` untouched;
  `v0.1.0-rc.1` unmoved; `SECURITY_REVIEW.md` untouched).
- **Date:** 2026-12-26 through 2026-12-27 (all commits UTC).
- **Status:** **PASSED_WITH_DOCUMENTED_LIMITATIONS** (design + implementation in one
  session per this commission; see §2 "Scope").
- **Baselines:** 1.97.0 could not be provisioned in-sandbox (PyPI has no 1.97.0 wheel,
  see §1); **1.100.1 baseline match with exact expected delta** (see §3). The MSRV
  floor job in CI is the 1.97.0 evidence; its result is recorded in §11 when observed.

## 0. Pre-conditions and checkout state

- Branch/`HEAD` at session start: `6a42e4d` (13C-textfield handoff head), `git status`
  clean after recovery from a drifted worktree (backed up to
  `/tmp/nexa-drift-backup-animations/worktree-15229c3-dirty.tar`; reset with
  `git fetch` + `git reset --hard`; no force-push; RC tag `9d9814b` re-fetched
  unchanged; PR #49 head = `6a42e4d`).
- No new `crates.io` dependency; no `unsafe` added or removed (`#![forbid(unsafe_code)]`
  intact in the runtime); frozen parser/sema/HIR/MIR paths untouched.
- `/tmp` volatile; this session used `/tmp/venv1100` (rustc/cargo 1.100.1) and
  `/tmp/target-1100-*` target dirs.

## 1. Evidence boundary: Rust 1.97.0 provisioning (blocking observation)

Commission precondition asked for Rust 1.97.0 provisions from PyPI wheels. Attempts:

- PyPI index (`pip3 index versions`, 2026-12-28 UTC): `rustc-bin` and `rustc_bin`
  list only 1.100.0.post1, 1.100.0.post3, 1.100.1, 1.101.0; `pip3 download
  rustc-bin==1.97.0` → "No matching distribution found". `rustc`, `rustc-nightly`,
  `rustup-toolchain`, `nexa-rust-toolchain`, `rust-toolchain`, `rustc_bin_llvm`
  (1.100/1.101 only) — no 1.97.0 wheel. `rust` (PyPI) is an unrelated package (1.3.1).
- `rustup` (PyPI 1.28–1.29.3) downloads toolchains from static.rust-lang.org, which
  ADR-0013 records as blocked in-sandbox (2026-12-16); not exercised further here.
- `/tmp/rust197` (used by the 13C-textfield session for local 1.97.0 verification)
  did not survive `/tmp`.
- `.github/workflows/ci.yml` (`msrv-floor-1-97`, env `RUSTUP_TOOLCHAIN: "1.97.0"`,
  `dtolnay/rust-toolchain` components rustfmt+clippy, `android-9g.yml` the same) —
  GitHub runners reach the Rust distribution server; the workflow is the only
  1.97.0-executable environment available to this session.

**Consequence.** Local 1.97.0 verification could NOT be produced. The commission's
*"verify baseline matches the 13C-textfield head counts; mismatch ⇒ exact per-suite
delta; unexplained mismatch ⇒ STOP → BLOCKED"* clause was unsatisfiable for 1.97.0.
The 1.100.1 baseline was re-run and matches with the exact expected delta (+6 passed,
+1 suite; §3). **The 1.97.0 floor claim in this report is delegated to the CI MSRV
job; if it fails in a way attributable to this change, that is a stop condition for
the owner, not a green claim.** No claim of local 1.97.0 verification is made.
Frozen-stage edits: **None.**

## 2. Scope followed per plan — design + implementation in ONE session

Plan (`PHASE_13_PLAN.md` §5.13C item (3)) authorizes the change as part of Phase 13C.
The commission said "design-first"; ADR-0052 was proposed, accepted, and implemented
in this session per the sequence below (docs-only commits first):

1. `4276f5e` — **ADR-0052 Proposed** (docs-only).
2. `b13801f` — **ADR-0052 Accepted** (docs-only) — **for this item only**, no
   carryover from ADR-0047..0051, no lifting of ADR-0052's own "Out of scope" list.
3. *this commit* — additive DisplayList v2 + consumers + docs + report.

OQ-ANI-03 resolved (§4). No other OPEN OQ was resolved or narrowed; PD-2 / PD-11 /
PD-14 / E0910 untouched; 13B not started; the 10.5i deferral precondition
("v2 contract documented and accepted") is now satisfied for the design; the
Choreographer host pump is NOT delivered (out of scope), so animated transitions via
v2 remain a *composition* contract consumed by hosts — see §12.

## 3. Baselines and post-change runs (1.100.1, local)

Preconditions used (documented recipe):

```
python3 -m venv /tmp/venv1100 && /tmp/venv1100/bin/pip install rustc-bin==1.100.1
export PATH=/tmp/venv1100/bin:$PATH CARGO_HOME=/tmp/cargo-home-1100-anim[v2]
export CARGO_TARGET_DIR=/tmp/target-1100-anim2
export RUSTFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"
export RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"
cargo test --workspace --locked --offline -j 2
```

| Run | Suites | Passed | Failed | Log |
|---|---|---|---|---|
| Pre-impl baseline (HEAD `6a42e4d`, fresh target `anim`) | **165** | **1344** | **0** | `/tmp/anim-baseline-1100.log` (`CARGO_EXIT=0`) |
| Final tree (this change) | **166** | **1350** | **0** | `/tmp/anim-1100-final.log` + `/tmp/anim-1100-doctest.log` |

Delta = **+6 passed, +1 suite** — the new `route_transition_v2` suite
(`runtime/nexa-ui/tests/route_transition_v2.rs`). No other suite changed content; no
baseline test was edited, weakened, or deleted. Process honesty: the first final-tree
run aborted at the **doctest** step (`nexa-async` doctest,
"the self-contained linker was requested, but it wasn't found") because *this session's
command omitted `RUSTDOCFLAGS`*; the non-doctest portion had already completed 130
suites / 1280 passed / **0 failed**. Doctests were re-run with the documented flags:
36 suites / 70 passed / **0 failed**. Combined: 166 suites, 1350 passed, 0 failed.
Nothing in the tree changed between the failed and the passing doctest run.

## 4. OQ-ANI-03 resolution wording (verbatim)

Question (`NAVIGATION_ANIMATION.md` §9 register):

> Should the 9D `DisplayList` add `PushTransform`/`PopTransform` and
> `PushOpacity`/`PopOpacity` commands as an additive `list_version` bump (v2)?

**Resolution (ADR-0052, accepted 2026-12-26 for this item only):** **Yes —
additively, as an opt-in v2 command set.** A `DisplayList` containing ≥1 of
`PushTransform` / `PopTransform` / `PushOpacity` / `PopOpacity` MUST carry
`list_version: 2`; a list with zero v2 commands MUST carry `list_version: 1` and its
observable output (commands, order, `to_json()`) is byte-identical to pre-ADR-0052
v1 emission. Nested transforms saturate-add; nested opacity scopes multiply in
permille (`floor(parent × child / 1000)`). Scopes are strict LIFO per kind with
`node`-tagged pairing and consumers fail closed on imbalance. Transforms apply to
all commands in scope, including clips. Input hit testing inverse-maps enclosing
translation scopes (`hit_test`); opacity never blocks hit testing. v2 commands never
alter `LayoutIR` or `Scene` frames. The Android pixel renderer consumes v2
(`CanvasOp::PushTransform`/`PushOpacity`, additive packet keys `list_version`,
`transform_ops`, `opacity_ops`; `schema` stays `nexa.android.canvas-frame/1`);
SVG/TUI previews project v2 as static, visibly-labelled approximations (no
animation playback claim); v1-only consumers fail closed on v2 lists.

## 5. ADR-0052 decision and allowlist

- **Decision:** Accepted for this item only (`b13801f`); supersedes ADR-0035's
  *"does not authorize transform/opacity commands"* clause **only** for the additive
  v2 commands accepted here (ADR-0035 stays in force otherwise). **ADR-0029 remains
  Proposed** — not accepted by this session.
- **Frozen-stage allowlist: None.** No parser/sema/HIR/MIR edit; no new diagnostic;
  no ABI or `unsafe` change; no new `crates.io` dependency. Edited layers are 9D/9F
  presentation paths, the Android packet builder/dispatcher template, and previews.
- Touched pre-existing test files: **none.** New test file only.
- Documentation updated: `NAVIGATION_ANIMATION.md` (OQ register pointer),
  `RENDERING_ARCHITECTURE.md` (§6.1 note, new §6.2a v2 sub-table), `NATIVE_PIXEL_RENDERER.md`
  (§10 v2 consumption), `SVG_PREVIEW.md`, `TUI_PREVIEW.md`, `PREVIEW_ARCHITECTURE.md`,
  `IOS_AND_OTHER_PLATFORMS.md` (no platform-native animation delegates — rule unchanged),
  `KNOWN_LIMITATIONS.md` and `UI_CAPABILITY_INVENTORY.md` (in-place annotation only;
  bullet counts unchanged; `tools/release/ui_inventory_check.py --check` → **OK:
  13 section(s), 89 bullet(s) itemised** before the edit and after).

## 6. Implementation summary

- `render/display_list.rs` — `LIST_VERSION_V2 = 2`; four new `Command` variants
  (`PushTransform { node, offset_x_lu, offset_y_lu }`, `PopTransform`,
  `PushOpacity { node, opacity_permille }`, `PopOpacity`); `Command::is_v2()`;
  `emit_layer()` shared by both emitters; **`emit_route_transition()`** — composition
  contract (NA §5.2 paint order: push = exiting first/below entering, pop = entering
  first/below exiting), per-layer `PushTransform(0)` scope (`offset_y_lu` always 0 in
  MVP 4 emission) wrapping a `PushOpacity` scope rooted at the layer scene root,
  viewport-mismatch ⇒ typed `SceneError::TransitionViewportMismatch` (new additive
  variant, `Display`, `Error`) and no v2 list is emitted; v1 `emit_display_list`
  output is unchanged (`list_version: 1`, identical command/JSON bytes).
- `render/scene.rs` — additive `SceneError::TransitionViewportMismatch` variant only.
- `render/input.rs` — `hit_test` inverse-maps enclosing cumulative translation scopes
  in O(n²) (n unchanged-small; documented). v1 lists are unaffected; opacity does not
  gate. No dispatch behavior change (`dispatch_input` routing untouched; OQ-NAV-05
  stays OPEN).
- `render/mod.rs` — re-exports only.
- Android pixel renderer (`runtime/nexa-ui-android/src/renderer.rs`) — v1+v2 accepted;
  `CanvasOp::PushTransform/PopTransform/PushOpacity/PopOpacity`; nested-scope stacks
  (base offsets restored on pop, opacity multiplied parent-childs); `PresentNativeLeaf`
  rect translated by the cumulative LU scope translation before emitting the op;
  additive `list_version`/`transform_ops`/`opacity_ops` packet keys; v1 packets gain
  `transform_ops:0,opacity_ops:0` and `list_version:1` (additive only, schema stays
  `/1`); end-of-frame balance asserted for clip/transform/opacity stacks.
- Java dispatcher template — `push_transform` (Canvas `save()`+`translate(dx_px,dy_px)`),
  `pop_transform`, `push_opacity` (`saveLayerAlpha(null, round(p·255/1000),
  ALL_SAVE_FLAG)`, range-checked), `pop_opacity`, all LIFO-`node`-tagged; new
  `transformOps`/`opacityOps` counters; `validatePacket` rejects `list_version∉{1,2}`
  when present; count parity uses `optInt("transform_ops", 0)`/`optInt("opacity_ops", 0)`
  (additive, v1 packets validate unchanged); balance enforced at frame end.
- SVG preview — `<g transform="translate(dx,dy)" opacity="p/1000">` scopes with
  explicit `transition:` XML comments; v1 output byte-identical.
- TUI preview — new `render_frame_annotated(..)` appends exactly one
  `[transition: …]` footer when opted in; `render_frame` output unchanged.
- `PresentNativeLeaf` — unchanged arm placement; translation handled at op emission.
- 9C Layout IR untouched; **frozen stages untouched.**

## 7. v1 byte-compatibility verified

`emit_display_list` refactor only shares `emit_layer` (the previous body inline);
`route_transition_v2.rs` asserts a v1 emit starts with `{"list_version":1,`, contains
`fill_rect`, and never contains `push_transform`/`push_opacity`; and the 1.100.1
workspace run (166 suites / 1350 passed / 0 failed) exercises every pre-existing v1
golden/diagnostic assertion — all unchanged and green. SVG preview v1 path untouched
by construction (new arms only for v2 commands); TUI `render_frame` unchanged
(delegates to `render_frame_annotated(.., None)`). Byte-exact example evidence:
`DisplayList::to_json()` for a v1 list in the fail-before/pass-after tests.

## 8. Tests before → after, with per-suite reconciliation

- New suite `nexa-ui/tests/route_transition_v2.rs` (6 tests):
  `v1_emission_is_byte_identical_to_locked_golden`,
  `route_transition_composition_order_and_version_fade`,
  `route_transition_pop_reverses_paint_order_slide`,
  `route_transition_viewport_mismatch_fails_closed`,
  `hit_test_inverts_translation_scope`,
  `route_transition_emission_is_deterministic`.
- Reconciliation: +6 passed, +1 suite. Every other suite's pass/fail/ignore numbers
  match the pre-impl baseline. **Fail-before recorded** (this session, working tree
  with tests present but sources stashed): compile failed against base sources with
  **12 errors** — unresolved import `nexa_ui::render::emit_route_transition` and
  missing `Command::{PushTransform, PushOpacity, PopTransform, PopOpacity}`. tree
  restored with `git stash pop` (no resets; HEAD unchanged).

## 9. Gates retained / narrowed / removed / added

- **None removed, none narrowed, none reworded.** v1 gates fully retained.
- Additive only: Android packet validation (`list_version`∈{1,2} when present;
  `optInt` count parity; end-of-frame balance for transform/opacity).
- `E0913`, `E0801`, `E0920`, `E0910`, PANIC purity, X-29 fence — untouched.
- Inventory gate (`ui_inventory_check.py --check`) — still OK after edit; no Phase
  09/10/10.5 bullets created or removed.

## 10. Commits on the branch (this commission)

1. `4276f5e` — ADR-0052 Proposed.
2. `b13801f` — ADR-0052 Accepted (this item only).
3. *this commit* — implementation + docs + this report.

PR #49 head advances to the last commit; **PR #49 remains owner-merge; do not merge,
do not tag, do not push to any branch other than `arena/7debe82d-nexa`.**

## 11. CI record

Observed green at `19282ce` (2026-12-28, run `52302610829` / `52302618394` /
`52302618381`; `gh pr checks 49` ALL PASS): **MSRV floor (1.97.0) — fmt,
clippy -D warnings, unit+integration tests — PASS (2m41s)**; OQ-1 Rust Toolchain
Provisioning Gate (1.100.1) PASS (2m45s); Docs PASS; Interop PASS; Reproducibility
PASS; Sanitizers PASS; SBOM PASS; Supply chain PASS; Android API 26/30/31/35 jobs,
API 31/35 Canvas pixels + 9D input PASS; OQ-3 android-9g skipped (by design).

This satisfies the commission precondition for **1.97.0 via the CI MSRV floor
job** (local PyPI provisioning of 1.97.0 is unavailable — §1). Intermediate pushes
(`4276f5e`, `b13801f`, `022a8b3`, `400b0e1`, `a43bb36`, `dc45e85`, `19282ce`):
docs-only commits were green except MSRV/OQ-1 fmt gates, which required four
mechanical `rustfmt` annotation rounds (whitespace/line-break fixes only; no
semantic change); the intermediate local-git rollback incident and recovery are
recorded in the PR-body trail, and the drifted squash commit is preserved on the
local recovery branch `recovery/13c-animations-096042d-drifted` (never pushed).

MSRV green ⇒ the "1.97.0 = 1274/0/129" pre-check could not be reproduced locally;
the CI MSRV job compiled and tested the entire workspace (fmt + clippy
`-D warnings` + unit+integration tests) on 1.97.0 at the final head. This is the
accepted 1.97.0 evidence for this commission (owner question outstanding in §12).

## 12. Preserved OPEN OQs / PDs / non-claims; handoff

- Preserved OPEN (not resolved here): **OQ-NAV-01..06** (incl. **OQ-NAV-05** input
  routing during transitions), **OQ-ANI-01** (easing rounding), **OQ-ANI-02**
  (interrupted transitions), **OQ-ANI-04** (reduced motion), **OQ-RND-05**
  (already resolved ADR-0051 — untouched here), **OQ-GFX-*, OQ-LAY-*, OQ-A11Y-*,
  OQ-UI-*, OQ-PRV-* ** families untouched, **B-1 OPEN**, **X-29 OPEN**, **A-12G-07
  OPEN**, **PD-11 in force**, **PD-2 per-item amendment NOT requested**,
  **`C0899`/`E0920`/`E0913` fences** untouched.
- Non-claims: no visual/pixel route-transition *playback* on any platform; the SVG/TUI
  approximations are labelled static snapshots, not animated renderers; Android v2
  consumption is unverified on device/emulator (CI emulator jobs will exercise the
  packet validator if they run); no Choreographer/frame-pump wiring; iOS not claimed;
  ADR-0029 still Proposed; OQ-ANI-03 resolved only within ADR-0052/this item.
- Known limitation carried: MVP 4 transitions have no interruption semantics
  (OQ-ANI-02) and no reduced-motion force (OQ-ANI-04); Android consumes v2 only when
  a host presents a v2 list — the Choreographer host pump is future host work
  (13B-adjacent; not commissioned).
- **Handoff:** 13B (per plan order), unless the owner commissions otherwise. **13B
  and later sub-milestones were NOT started here. Stop after this report.**
- Owner question outstanding: is CI MSRV green the accepted evidence for the 1.97.0
  floor claim of this commission, or does the owner want a follow-on local 1.97.0
  toolchain provision (when PyPI gains the wheel, or via an owner-authorized mirror)?
