# Phase 13F — 13F-impl-1 Implementation Report (Linux/X11 desktop renderer: vendored x11rb present path, integer software painter, Xvfb CI smoke)

**Date:** 2026-12-31 (UTC)
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Base:** `15229c38d3ce5d92ba54fc4c66881ee801135687` · **Head at report time:** `8439786` (this report: docs-only commit on top)
**Commission:** PHASE 13 — 13F-impl-1 (desktop/Linux renderer slice per design §5 + ADR-0061/0062/0063, **impl-1 scope only**). Owner decisions F1–F14 (recorded as PD-45/46/47 in `6004634`) normative. `DrawText` paints labelled placeholders — **swash text rasterization EXCLUDED (blocked, PD-46)**; no 13F-impl-2/3/4 work started.
**Status:** **PASSED_WITH_DOCUMENTED_LIMITATIONS** — every scoped item landed and every CI gate is green at `8439786` (Nexa CI push run `52939156982`: **all jobs success**, observed; PR #49 run `52939165680`: **all success**; Release Gates push `52939157045` / PR `52939165774`: **success**; PR checks: pass). Limitations enumerated in §9–§11 — the two material ones: **no real text** (PD-46/swash blocked; placeholders only) and **no a11y projection** (owner-ratified F6 non-claim). 13F is **not closed**; impl-2 remains blocked on the owner's PD-46 decision.

## 2. Primary status (honest, Contract §15)

13F-impl-1 delivered: the `runtime/nexa-desktop` slice (software integer CPU painter into an RGBA framebuffer; X11 presentation via vendored `x11rb` 0.14.0 using `XPutImage`; MIT-SHM deferred), a deterministic fixture + committed golden (FNV-1a64 `f7b5955a3a8c61bd`; sha256 `7c910c5795735bd2c9c581e402fdd610ef9ce11a99e080a75dc7694a8c42bfc1`), the `NEXA_DESKTOP_OK` marker contract, the CI-authoritative `13F desktop (headless X11 smoke) — xvfb-run` job (never `continue-on-error`; evidence artifact), and the unsafe-baseline registration (`0` sites; **106 sites / 39 crates**, PD-44 site cap Δ0). Claims are limited to what CI observed (PD-38). Nothing here implements text, input, resize-relayout, native slots, AT-SPI/ATK, Wayland, macOS or Windows; none of those is claimed.

## 1. Baselines (re-verified at final head `8439786`, unless noted)

| Suite | Result |
|---|---|
| `cargo test --locked -p nexa-desktop` (local, 1.97.0; also the CI **13F buffer gate**) | **14 passed / 0 failed** |
| `cargo clippy --workspace --all-targets -- -D warnings` (local, 1.97.0) | **exit 0** (workspace incl. `nexa-desktop`) |
| fmt scoped gate, all first-party non-frozen non-vendored crates (local, `cargo fmt --check`, rustfmt 1.9.0-stable) | **exit 0** (byte-clean; see §6 for the route there) |
| Doctests (local) | **not executed locally — 1.97.0 wheel ships no `rustdoc`** (documented in `docs/tooling/SANDBOX_RUST_SETUP.md`); CI "Tests incl. doc-tests" / clippy steps are authoritative and are green at `8439786` |
| `python3 tools/security/unsafe_inventory.py --check` | **106 sites / 39 crates — OK** (`runtime/nexa-desktop`: 0 sites, `forbid`, disposition `none`; scanner **byte-identical** to pre-impl-1 state) |
| `python3 tools/verify/framebuffer_check.py <dump>` | **golden match** (fnv1a64 + sha256; 320×480 RGBA8, 614,400 bytes) |
| Frozen stages vs base (`compiler/nexa-parser|nexa-sema|nexa-hir`) | **0 files** (verified `git diff --name-only 15229c3..HEAD` filtered, count 0) |
| `Cargo.lock` / `Cargo.toml` vs `78a851f` (13F-design closure) | +50 lock entries / +24 manifest lines: workspace **path** entries only; **zero `source =` additions**; PD-7 holds; no crates.io fetch anywhere (vendored trees are **not workspace members**) |
| Toolchains | local 1.97.0 PyPI wheel (`arena-rust-toolchain[all]==1.97.0`, includes rustfmt/clippy — restored this session after the workspace reset, §7); CI 1.100.1 (OQ-1, 13F job) and 1.97.0 (MSRV) via `dtolnay/rust-toolchain` |
| Fixtures (`tests/web/fixtures/`) | untouched this slice |
| Leg A (`node --test`) | exercised by CI (13D legs green); not re-run locally this slice (no desktop-relevant change) |

## 3. What landed (13F-impl-1 scope, all committed)

- **`6004634`** — docs-first: owner decisions F1–F14 recorded as **PD-45/46/47** (`docs/release/PHASE_13_DECISIONS.md`), ADR-0061/0062/0063 flipped Proposed→**Accepted for 13F-impl-1 scope only** (`docs/decisions/`), `KNOWN_LIMITATIONS.md` 13F addendum added in the same commit, decisions index updated.
- **`cf2db02`** — vendored the X11/display stack as **path deps** (`vendor/x11rb` 0.14.0, `vendor/x11rb-protocol` 0.14.0, `vendor/rustix` 1.0.8, `vendor/linux-raw-sys` 0.9.4, `vendor/libc` 0.2.168, `vendor/errno` 0.3.10 — pinned tarball sha256 in `vendor/DESKTOP_X11.md`; `gethostname` is an **in-tree documented deviation** (shim reading `/proc/sys/kernel/hostname`; zero unsafe; recorded, not silent)). MIT-SHM presentation **not** taken (PD-45 item 3). All permissive licenses. Scanner unmodified; vendored trees not workspace members (shaper precedent, ADR-0028).
- **`439b2de`** — the slice: `runtime/nexa-desktop` = `Painter` (integer CPU, RGBA8, clip/transform/opacity scopes compose floor-permille, fail-closed on unknown theme token / unbalanced scope / unterminated scope — `PaintError`, never silent), `Framebuffer` (opaque-black init), `fixture` (deterministic `paint_fixture()` + `marker_line()`), `x11_present` (X11 connect → 24/32-bit TrueColor screen gate, fail-closed error naming the depth; `XPutImage` present path; little-endian only — big-endian hosts error, documented), `src/bin/nexa-desktop-verify.rs` (prints `NEXA_DESKTOP_OK nodes=6 dl_cmds=7 text_cmds=4 placeholders=5 focus_cmds=1 sema_diags=0`; `--dump-framebuffer <path>`), `tests/painter.rs` (14 tests incl. golden conformance and fail-visibility), committed `tests/framebuffer_golden.v1.json` (fnv1a64 `f7b5955a3a8c61bd`; sha256 `7c91…`). `#![forbid(unsafe_code)]`. Reuses `nexa-ui` display-list/theme/token machinery; **no frozen-stage edits**.
- **`cb9a548`** — CI leg PD-47: `desktop-x11` job in `.github/workflows/ci.yml` (Nexa CI only): checkout → pinned toolchain 1.100.1 → **buffer gate** (`cargo test --locked -p nexa-desktop`, failure = `::error`) → **buffer golden check** (`--dump-framebuffer` + `tools/verify/framebuffer_check.py`) → **window leg under headless Xvfb (CI-authoritative)** (`xvfb-run -a cargo run --locked -p nexa-desktop --bin nexa-desktop-verify`; requires `NEXA_DESKTOP_OK` on stdout; golden re-check after) → `if: always()` artifact `desktop-smoke-evidence` (framebuffer dump + legs' logs). Never `continue-on-error`. `.gitignore` gained `desktop-smoke-evidence/`.
- **`cff6f68`** — `runtime/nexa-desktop` registered in `tools/security/unsafe_baseline.json` (`"none"`, +0 sites); `docs/release/UNSAFE_INVENTORY.md` regenerated (**39** crates); `KNOWN_LIMITATIONS.md` addendum amended to **106 sites / 39 crates** (PD-44 site cap unchanged; "38" in PD-44 names the ratification-time crate set, which grew by exactly one zero-site crate).
- **`67f5058`, `3aa180e`, `377cd45`, `fbdc773`** — fmt close-out (§6): `cargo fmt -p nexa-desktop` canonical pass after three CI-annotation-driven hand-format rounds; `fbdc773` uses the authoritative tool end-to-end and re-verified the whole scoped gate locally (exit 0).
- **`8439786`** — `clippy::chunks_exact_to_as_chunks` (rust-1.100.0, `-D warnings`): `chunks_exact(_mut)(4)` → `as_chunks(::<4>()).0` (stable since 1.88; MSRV 1.97 unaffected). Two call sites; no behavior change.

## 4. Scope-item conformance (F1–F14 → PD-45/46/47; design §5; ADR-0061/62/63)

| Item | Disposition |
|---|---|
| F1 Linux/X11 only; Windows/macOS `planned`-only | MET (docs + code; KNOWN_LIMITATIONS addendum) |
| F2 X11-first (not Wayland); x11rb 0.14.0 over raw-protocol fallback | MET (ADR-0061 Accepted impl-1) |
| F3 MIT-SHM **not** taken; `XPutImage` present path only | MET (ADR-0061/62; no MIT-SHM code exists) |
| F4 Vendored, pinned, checksummed, not workspace members; PD-7 path deps; zero crates.io closure at any build step | MET (§3 `cf2db02`; `Cargo.lock` path entries only) |
| F5 Text = placeholder only (PD-46; swash blocked) | MET + **blocked for impl-2** (§10) |
| F6 No a11y projection (non-claim) | MET (docs-only non-claim; no AT-SPI/ATK code) |
| F7 Fail-closed depth/visual gate (24/32-bit TrueColor) | MET (startup error names the depth; observed only in code review + unit paths — **the failure branch is not exercised by CI** (Xvfb provides 24-bit TrueColor); recorded as a limitation, not a claim of verification) |
| F8 Golden = FNV-1a of the RGBA dump; CI-authoritative; never silently regenerated | MET (golden sha256/fnv1a64 above; `framebuffer_check.py`; regeneration requires explicit reviewed edit (test failure) — observed by mutation probe, §5) |
| F9 Fixture determinism (byte-identical paints) | MET (`fixture_is_deterministic`; CI buffer gate green) |
| F10 CI X11 smoke; Nexa CI only; Release Gates unchanged; never continue-on-error | MET (§3 `cb9a548`; observed green at six consecutive heads) |
| F11 Unsafe cap unchanged; vendored tree outside cap scope | MET (Δ0; §8) |
| F12 No release/marketing claim; PR #49 merge owner-only | MET (this report makes none; PR #49 untouched) |
| F13 gethostname in-tree shim = documented deviation | MET (recorded in `vendor/DESKTOP_X11.md` + PD-46 lineage in `PHASE_13_DECISIONS.md`) |
| F14 swash exclusion is PD-46's; impl-2 stays blocked | MET (§10) |

Leg-A structural equivalent: everything host-independent lives in `tests/painter.rs` + the buffer gate (no X server, no fonts, no filesystem beyond the committed golden); the window leg is never faked locally — locally the X leg is impossible (no X server in this sandbox) and is verified only via CI (PD-47/PD-38).

## 5. Verification evidence beyond the suites (local, this head)

- **Golden drift fail-closed probe (mutation):** flipped the placeholder constant `PLACEHOLDER_FILL.a` `0x80 → 0x81` in `src/painter.rs`, ran `cargo test --locked -p nexa-desktop --test painter fixture_matches_committed_golden` → **FAILED** with `assertion failed: golden FNV-1a drift (PD-47)` (exit 101) as required; restored the constant; re-ran → **14/14 pass**; `framebuffer_check.py` → `golden match`. (Run in the post-reset toolchain, see §7.)
- **Marker line (CI window leg + local dump path):** `NEXA_DESKTOP_OK nodes=6 dl_cmds=7 text_cmds=4 placeholders=5 focus_cmds=1 sema_diags=0`.
- **Framebuffer geometry/size:** 320×480 RGBA8 = 614,400 bytes; fnv1a64 `f7b5955a3a8c61bd`; sha256 `7c910c5795735bd2c9c581e402fdd610ef9ce11a99e080a75dc7694a8c42bfc1`.
- **Frozen stages:** 0 files changed vs base (filtered diff above).

## 6. CI evidence at final head `8439786` (observed, not asserted) — and the honest failure history

Runs at `8439786`: **Nexa CI push `52939156982` — every job success** (OQ-1 1.100.1; MSRV 1.97.0; Docs, Links & Phase 1-2 Spikes; Feature-enabled 13B; Interop; 13D web ×3 + wasm32 probe; 13F desktop (xvfb-run); OQ-3 skipped by design). **Nexa CI PR #49 `52939165680` — every job success** (PR checks: pass). **Nexa Release Gates push `52939157045` / PR `52939165774` — success.** **Android 9G (PR `52939165700`) — success.** `gh pr checks 49`: all shown checks pass (OQ-3 `skipping`, by design).

13F desktop job green in **every** run since it landed (`52920730066`, `52921315660`, `52921792371`, `52922001232`, `52938616674`, `52939156982` — all success).

Failure history on the path to `8439786` (each recorded, none smoothed over):

1. `cb9a548` — OQ-1/MSRV **fmt** failure (rustfmt hunks in `runtime/nexa-desktop/{tests/painter.rs,src/painter.rs,src/x11_present.rs,src/fixture.rs}`); Docs/Links exit 1 (root cause: unsafe inventory gate ran against `cb9a548`, which lacked the `nexa-desktop` baseline registration — fixed by `cff6f68`; Docs/Links green from `52921315660` on).
2. `67f5058`, `3aa180e`, `377cd45` — three hand-format rounds driven by check-run annotations. Root cause of the toil: the local PyPI 1.100.1 toolchain ships **no** rustfmt/clippy, and the hand-applied formatting was repeatedly wrong; GitHub's failure annotation also truncates, so only the tail of the diff was visible per round.
3. `fbdc773` — restored the authoritative tool: the **1.97.0** PyPI wheel *does* ship `rustfmt 1.9.0-stable`; `cargo fmt -p nexa-desktop` applied verbatim; the **whole scoped gate** (all first-party non-frozen non-vendored crates) re-checked locally: **exit 0**; Docs/Links, MSRV, 13F desktop all success — but OQ-1 (1.100.1 clippy) then failed on two `clippy::chunks_exact_to_as_chunks` lints (rust-1.100.0, `-D warnings`).
4. `8439786` — the two call sites switched to `as_chunks(::<4>()).0`; **OQ-1 success**; full green (§6 top).

Lesson applied and recorded: **never hand-format; run the gate's tool.** The 1.97.0 wheel is now the local dev toolchain (restored after the reset, §7).

## 7. Incident record (this session): workspace silently reset to a fresh single-branch clone — detected, contained, recovered

Between turns, `/home/user/Nexa` was re-provisioned as a **fresh single-branch clone of `main` at `15229c38`** (reflog: `clone` → `checkout: moving from main to arena/7debe82d-nexa` at `15229c3`; `origin/arena/7debe82d-nexa` unknown to the clone; `/tmp` — including the locally installed 1.100.1 toolchain — lost). The working tree (untracked at reset) persisted, so the next `git add -A && git commit` captured **1286 files / 792,504 insertions** as a new commit `721ba72` on top of `main`; the push was **rejected** (non-fast-forward), so nothing published moved.

Detection & recovery (no remote history affected):
1. `git ls-remote origin` → remote branch intact at `377cd45` (push target had never moved).
2. `git fetch origin arena/7debe82d-nexa`; `git diff --stat 377cd45 721ba72` → **only** `runtime/nexa-desktop/src/painter.rs` differed (the fourth fmt pass).
3. Local branch reset to `377cd45` (dropping local-only `721ba72`; it was never pushed); the painter.rs delta re-applied via `git checkout 721ba72 -- runtime/nexa-desktop/src/painter.rs`; then canonicalized with `cargo fmt` (`fbdc773`).
4. Toolchain reinstalled from PyPI (`arena-rust-toolchain[all]==1.97.0`; §1).

Follow-ups for the owner (not 13F-impl-1 scope, recorded as recommendations): re-clone with all branches (`--no-single-branch`) in future sessions; treat any turn boundary as `git rev-parse HEAD && git status` mandatory before mutating the index; prefer explicit-path `git add` over `git add -A`. The abandoned `721ba72` remains as an unreachable local object; it contains nothing sensitive (the branch content) and affects nothing.

## 8. Unsafe-cap accounting (PD-44) — Δ0

`tools/security/unsafe_baseline.json` gains exactly one line: `"runtime/nexa-desktop": "none"`. `unsafe_inventory.py --check` → **106 sites / 39 crates — OK** (39 = 38 at PD-44 ratification + `runtime/nexa-desktop`, which contributes **0** sites, `#![forbid(unsafe_code)]`). Vendored trees are not workspace members and are outside the cap's scope (ADR-0028 shaper precedent). Scanner byte-identical. `UNSAFE_INVENTORY.md` regenerated; `KNOWN_LIMITATIONS.md` amended with the 106/39 note (additive). PD-11/14/2/25 preserved; PD-25 (no in-tree crypto) untouched; no unsafe added anywhere; `unsafe {}` count in `runtime/nexa-desktop` = **0**.

## 9. Non-claims / limitations (this slice)

Verbatim intent of the `KNOWN_LIMITATIONS.md` 13F addendum (2026-12-31): Linux/X11 only (v0.1); Wayland is a documented, gated follow-up and is **never claimed**; macOS/Windows `planned`-only; window decorations are WM-owned; **software rendering only — no GPU claim, no performance figure exists** (13H deferred); **text is NOT implemented** — `DrawText` paints a labelled placeholder + diagnostic counter (RND-INV-11); the Latin/Greek/Cyrillic subset port is 13F-impl-2 and is **blocked on the PD-46 swash-0.2.11 availability decision**; **no AT-SPI/ATK projection** (owner-ratified F6 non-claim — screen readers cannot see the window in v0.1); the CI leg is Xvfb, Nexa CI only, never `continue-on-error`; the committed golden pins **this build on this runner only** (not pixel parity, not text correctness); input path, resize relayout and pointer dispatch are **impl-3** — nothing about keyboard/mouse/resize is claimed; unsafe cap 106 sites / 39 crates; native leaves paint labelled placeholders (`PresentNativeLeaf`; no OS-native widget embedding).

Additional implementation-level notes: F7's fail-closed depth branch is not exercised under Xvfb (24-bit TrueColor always present) — tested only by code inspection and the unit-level error type; big-endian hosts are explicit unsupported (error, not emulation); `DrawText`/`DrawImagePlaceholder`/native-leaf diagnostics counters are the contract surface (`placeholders=5`), not visual output claims; the golden was regenerated zero times (generated once at `439b2de`, reviewed, and byte-identical ever since — verified by the CI buffer gate and the mutation probe in §5).

## 10. What is NOT done (blocks / deferrals, by design)

- **13F-impl-2 (text port) — BLOCKED on PD-46 (swash-0.2.11).** Owner decision required; this slice neither unblocks nor works around it. `DrawText` placeholders remain until then.
- **13F-impl-3 (input: keyboard/pointer/resize relayout)** and **13F-impl-4 (docs/UI parity)** — not commissioned; nothing started.
- **13H** (performance), **OQ-INV-01** (scanner refinement, deferred non-blocking), **OQ-UI-20** — untouched.
- **13D/13C/13A/13B** scopes untouched this slice; **PR #49** is not merged, closed, retitled or retargeted; **`v0.1.0-rc.1` tag** unmoved; **recovery branch** untouched.
- **13C-impl-3/4** — not started, not touched.
- No release/marketing claim is made anywhere; no artifact here publishes anything.

## 11. Commit list (13F-impl-1) + pointers

`6004634` (docs-first: PD-45/46/47, ADRs Accepted impl-1 scope, KNOWN_LIMITATIONS) → `cf2db02` (vendor + lock; `vendor/DESKTOP_X11.md` provenance) → `439b2de` (slice: crate + fixture + golden + verify bin) → `cb9a548` (CI `desktop-x11` job, PD-47) → `cff6f68` (unsafe baseline registration; 106/39) → `67f5058` → `3aa180e` → `377cd45` → `fbdc773` (fmt close-out; whole scoped gate locally clean) → `8439786` (clippy `chunks_exact_to_as_chunks`; final head). This report lands on top as a docs-only commit.

Pointers: design `docs/architecture/PHASE_13_13F_DESKTOP_RENDERER_DESIGN.md`; design report `reports/PHASE_13_13F_DESIGN_REPORT.md`; decisions `docs/release/PHASE_13_DECISIONS.md` (PD-45/46/47); ADRs `docs/decisions/ADR-0061/0062/0063*.md`; limitations `docs/release/KNOWN_LIMITATIONS.md` (addendum, 2026-12-31); inventory `docs/release/UNSAFE_INVENTORY.md`; vendoring `vendor/DESKTOP_X11.md`; CI job `.github/workflows/ci.yml` (`desktop-x11`); golden `runtime/nexa-desktop/tests/framebuffer_golden.v1.json`; evidence artifact `desktop-smoke-evidence` (CI artifact, per-run).

## 12. Handoff

1. **Owner decision PD-46** (swash-0.2.11 availability for the Linux text port) — the single unblocking decision for 13F-impl-2; everything else for impl-1 is done and green.
2. **PR #49 merge** — owner-only; all checks green at `8439786` (nexa CI push+PR, Release Gates push+PR, Android 9G, PR checks).
3. Recommended remote hygiene (§7) for future sessions.

Claims limited to what CI observed. No §15 completion for 13F; 13F-impl-2 not started (blocked, PD-46).
