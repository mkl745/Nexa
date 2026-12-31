# Phase 13F — Closure Report (Desktop renderer, Linux first; impl-1..impl-4)

**Date:** 2026-12-31 (UTC)
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Base:** `15229c38d3ce5d92ba54fc4c66881ee801135687` · **Head at report time:** `d077444` (13F-impl-4 docs commit; this report: audit commit on top)
**Scope of this audit:** the 13F sub-milestone only (design → impl-1 → impl-2 → impl-3 → impl-4), per the design §12 execution order (`docs/architecture/PHASE_13_13F_DESKTOP_RENDERER_DESIGN.md`). Phase 13 is **not** closed by this report.
**Status (Contract §15):** **PASSED_WITH_DOCUMENTED_LIMITATIONS** — 13F-impl-1..4 closed at the final head; every exit gate of the design's §15 reconciliation table is met or recorded honestly (§6). Material limitations are enumerated in §8 — none of them is a code defect; the material one is the **CI-authoritative display leg** (no X server exists in this sandbox; the window path is verified only by the Xvfb CI leg, conclusion-level). PR #49 merge remains owner-only; `v0.1.0-rc.1` unmoved.

## 2. Primary status (honest, Contract §15)

13F delivered a v0.1 Linux desktop renderer inside `runtime/nexa-desktop`: a software CPU framebuffer with a hand-written integer rect/clip/transform/opacity painter (ADR-0062, `#![forbid(unsafe_code)]`), X11 presentation via the vendored `x11rb` (`XPutImage` only; MIT-SHM deliberately deferred — PD-45 item 3), a closed Latin/Greek/Cyrillic LTR text subset via vendored swash 0.2.11 with a sha256 startup face gate (ADR-0063), the impl-3 input path (single UI thread, `poll(2)` on the X11 fd; Tab/Shift-Tab preorder; Enter/Space activation at the engine rect center; Enter-in-TextField ⇒ Submit; engine-owned TextField editing; focus-follows-pointer; blur clears engine focus; resize relayout with stale-focus kill; `WM_DELETE_WINDOW` clean shutdown; scripted verify scenario with `clicks=<n>` in the marker), and this closure (normative `docs/ui/DESKTOP_RENDERER.md`, parity split, audit). It is a **subset renderer**: exactly what `docs/ui/DESKTOP_RENDERER.md` lists exists; everything else does not exist and is not implied.

## 1. Baselines (re-verified at `d077444`)

| Suite | Result |
|---|---|
| `cargo test --locked -p nexa-desktop --lib --tests` (local 1.97.0; CI: 1.97.0 buffer gate + 1.100.1) | **48 passed / 0 failed** (impl-1: 14 → impl-2: 21 → impl-3: **48**; nothing weakened or deleted) |
| fmt scoped gate (CI policy; first-party, non-frozen, non-vendored) | exit 0 |
| `cargo clippy --offline -p nexa-desktop --all-targets -- -D warnings` (local 1.97.0; CI 1.100.1 OQ-1 + 1.97.0 MSRV) | exit 0 |
| `python3 tools/security/unsafe_inventory.py --check` | **106 sites / 39 crates — OK** (Δ0 across 13F; `runtime/nexa-desktop` contributes 0 sites, `#![forbid(unsafe_code)]`; registered additive in `UNSAFE_INVENTORY.md` at impl-1, commit `cff6f68`) |
| `python3 tools/verify/framebuffer_check.py <dump>` | **golden match** — `fnv1a64 c23f0e9c79cdf1ee`, `sha256 89d5281c…`; two consecutive dump runs byte-identical |
| Frozen stages vs base (`compiler/nexa-parser|nexa-sema|nexa-hir`) | **0 files** — filtered diff empty across both `15229c3..HEAD` and the 13F range `6004634~1..HEAD` |
| Engine edits in 13F (`runtime/nexa-ui`, `6004634~1..HEAD`) | **0 files** — the desktop crate consumes the engine unchanged (construction parity basis) |
| `Cargo.lock` vs base | **+213 lines, all additive PATH entries; zero** `source =` **lines** (PD-7 holds); the one impl-3 edge is `rustix 1.0.8 → vendor/rustix` (sanctioned path edge) |
| `tools/release/ui_inventory_check.py --check` (+ self-tests) | **OK** — 15 sections, 104 limitation bullets itemised; 11 self-tests green (extension additive-only: `Phase 13F impl-4` qualifies; `SURFACES += desktop-renderer`) |
| Docs link gate (CI inline rule replicated) | **0 broken links** — 335 first-party files |
| Doctests (CI OQ-1, 1.100.1) | executed and green in CI; not executed locally (1.97.0 wheel ships no rustdoc) |
| Toolchains | local 1.97.0 PyPI wheel (rustc 2d8144b78); CI 1.97.0 + 1.100.1 |

## 3. Recovery record (this session, before any change)

The 13F-impl-4 session started against a **re-materialized workspace**: `/home/user/Nexa` re-provisioned as a single-branch clone with the local branch ref moved back to the base `15229c38`, the entire Phase-13 working content persisted as untracked/modified files (`git status`: 77 `M` + 149 collapsed `??` paths; 1880 untracked files counting vendored trees), and `/tmp` (incl. the installed 1.97.0 toolchain) wiped. Remote truth was never in doubt: `git ls-remote origin` showed `arena/7debe82d-nexa` at `45e23bb` throughout; `v0.1.0-rc.1` derefs to `9d9814bc…` (unmoved); `main` at `15229c38`.

Recovery, per the commission's step 1 (impl-1 §7 learning), no history touched:

1. Worktree archived before any mutation (`/tmp/nexa-worktree-backup-pre-impl4.tar.gz`, 18 MB).
2. `git fetch origin` (fresh `origin/arena/7debe82d-nexa`; tag fetched).
3. **Byte-identity audit of every changed/untracked path against `45e23bb`**: all base-tracked modified paths (77) and all untracked files (1880) hash-compared equal to the remote tree blobs — **zero mismatches, zero paths absent from the remote**. (A `git diff origin/…` stat showing "1880 files deleted" is the untracked-paths artifact of comparing against a ref, not a content divergence — recorded so it is not misread.)
4. `git reset --hard origin/arena/7debe82d-nexa`; tree clean at `45e23bb` (pure ref sync; zero worktree bytes lost).
5. Toolchain reinstalled from PyPI (`arena-rust-toolchain[all]==1.97.0` + `zstandard` for the decompress path; `zstd` binary absent), matching impl-1's restoration recipe.

No remote ref was created, moved, deleted or rewritten; PR #49 untouched; recovery branch untouched; force-push never used. `/tmp` backups retained for this session.

## 4. Parity verification (this closure; design §14 / NFR-LAY-01/02)

**Claim status at a glance** (full table: design §14; normative doc `docs/ui/DESKTOP_RENDERER.md` §7):

| Claim | Disposition at impl-4 |
|---|---|
| Structural geometry bit-identity vs Android/web (NFR-LAY-01 box-model clause) | **Holds — construction claim, stated as such.** Same engine crate (`nexa-ui` path dep; `git diff 6004634~1..HEAD -- runtime/nexa-ui` = 0 files), same integer-LU math, same density rule; the desktop adds no geometry code. **Not a measurement:** no shared Android↔desktop corpus was ever commissioned (F14 deferred, identical to the 13D/D5/D6 handling). Identity of implementation + three-host CI green is the evidence that exists; it is recorded, not rounded up. |
| Layout purity / platform independence (NFR-LAY-02) | **Holds** — no platform layout/text-layout API anywhere in the layout path; density/window size are renderer inputs only; font scale selects the metrics table (relayout), per ADR-0025/0027 |
| metrics_id identity gate | **Holds** — startup sha256 face gate (impl-2) + viewport metrics check per frame (mismatch ⇒ frame refused; impl-2 tests) |
| Command interpretation parity (paint order, balance, permille opacity, v2 inverse hit-test) | **Holds (behavioral)** — shared algorithm; byte-pinned fixtures + 48 host-independent tests; CI leg |
| DisplayList determinism (same inputs ⇒ byte-identical list) | **Holds (measured, this host)** — consecutive dump runs byte-identical (`cmp` clean; `fnv1a64 c23f0e9c79cdf1ee`, `sha256 89d5281c…`); no wall-clock in the dispatch path |
| NavStack/AnimationClock determinism | **Holds (construction)** — engine-owned; v0.1 arms no frame timer on desktop |
| Focus preorder (OQ-RND-03) / Semantics IR (roles/labels/order) | **Holds** — shared code; pinned by impl-3 tests (initial focus ≡ semantics focused ≡ indicator) |
| Text position/advance within the §4 subset | **Holds (construction)** — pen positions agree across hosts by construction; **ink/coverage do not** |
| Pixel parity vs any host | **NOT CLAIMED** (anti-aliasing/coverage differ; golden pins this build on the CI runner only; PD-38/PD-47 posture) |
| Text-rasterization parity | **NOT CLAIMED** (ADR-0063 §8) |
| Native-leaf rendering parity | **NOT CLAIMED** — three mechanisms, one semantic contract, zero pixel equality (web DOM proxy / Android host overlay / desktop engine-owned TextField paints a placeholder) |
| AT-SPI/TalkBack/ARIA parity | **NOT CLAIMED** (§6 of the normative doc; F6 non-claim) |
| Window decoration/theme parity | **NOT CLAIMED** (WM-owned; ADR-0061 §6) |
| Cross-distro/cross-WM rendering | **NOT CLAIMED** (X11 core + TrueColor 24/32 only) |
| Performance/latency vs Android/web | **NOT CLAIMED** (13H deferred) |
| iOS clause (NFR-LAY-01 iOS) | **NOT CLAIMED** (13E blocked-resource, PD-9) |

**Conclusion:** every NFR-LAY-01/02 clause that design §14 admits for desktop v0.1 is either **Holds (construction)** or **Holds (measured on this host)**; every pixel/rasterization/AT/decoration/cross-host claim is a documented non-claim. No new parity claim was fired; no golden was regenerated; nothing was asserted without observation (PD-38 pattern).

## 5. 13F closure audit (impl-1..impl-4)

**Commit chain (21 commits, `6004634~1..45e23bb`; no force-push, no rewrite, no rebase):**

| Slice | Commits | ADR/PD anchor |
|---|---|---|
| design | `e29e992` design + feasibility; `78a851f` CI-observed addendum | ADR-0061/0062/0063 (Proposed) |
| impl-1 (crate + painter + X11 + CI leg) | `6004634` step 0 docs-first (PD-45/46/47; ADRs accepted impl-1 scope); `cb9a548` step 3 CI job; `cf2db02` step 2 vendor X11 stack; `439b2de` step 4 slice; `cff6f68` unsafe-baseline registration; `377cd45` `3aa180e` `67f5058` `fbdc773` rustfmt chain; `8439786` clippy (1.100.1); `6498ddf` report | ADR-0061 (impl-1), ADR-0062, ADR-0063 (F3 default), PD-45/46/47 |
| impl-2 (text pipeline) | `36d734e` docs-first (PD-46 amendment; ADR-0063 impl-2 acceptance); `b89fdc4` vendor swash 0.2.11 (GitHub codeload, commit `4c467b70…`; strict provenance; path deps; zero crates.io); `89a9564` text pipeline (golden regenerated — reviewed act, mutation probe re-run); `edb5990` report + KNOWN_LIMITATIONS impl-2 addendum | ADR-0063 (impl-2), PD-46 amendment |
| impl-3 (input path) | `aebd6f0` step 1/4 ADR-0061 amendment; `6c206f0` step 2/4 loop+session+scripted scenario (marker `clicks=`); `0b58ec9` step 3/4 tests; `75fff18` clippy gate fix (honest transient-red record, re-observed green); `45e23bb` step 4/4 report | ADR-0061 amendment (§1–6), ADR-0051/0052 (consumed unchanged) |
| impl-4 (closure — this head) | `d077444` normative `docs/ui/DESKTOP_RENDERER.md` + KNOWN_LIMITATIONS impl-4 addendum + UI-15 + checker extension | closure; Contract §15 |

**Tests before→after, per suite (nexa-desktop):** none existed at base (crate absent) → impl-1 **14** → impl-2 **21** (+7: face gate ×2, ink, placeholder, metrics-id refusal, face-index refusal, canonical empty; impl-1 mutation-probe protocol carried forward) → impl-3 **48** (+26 input-path integration + 1 lib unit). The impl-1/2 suites are green unchanged; **zero tests weakened, deleted or skipped** at any head. CI `13F` job runs the same command under Xvfb on 1.97.0 (buffer gate) and 1.100.1.

**Unsafe:** **106 sites / 39 crates, Δ0 across 13F** (impl-1 registered `runtime/nexa-desktop` with **0** sites, `cff6f68`; impl-2/3/4 add none; vendored closures not scanned roots; `UNSAFE_INVENTORY.md` unchanged apart from the impl-1 registration line).

**Frozen stages:** zero diff (`15229c3..HEAD` and the 13F range). **No frozen-crate edit exists anywhere in 13F.** No freeze-lift ADR was required or consumed.

**PD-7 (lockfile):** base → HEAD `Cargo.lock` gains **213 additive lines, all workspace path entries; zero `source =`** additions (verified by diff grep at `d077444`; the only impl-3 edge is the sanctioned `rustix` path line). No new external crates.io dependency at any point (impl-2's closure is 19 vendored crates via PD-46 provenance; crates.io/Codeberg unreachable and unused for registry resolution).

**PD-25 (in-tree crypto):** untouched (RustLink WS-handshake SHA-1 scope unchanged; nothing added). **PD-2/PD-11/PD-14/PD-19/PD-17/PD-9/PD-31/PD-38** preserved verbatim. **PD-36..47** exactly as recorded. **PR #49** open, owner-only; recovery branch untouched; **`v0.1.0-rc.1` (`9d9814b…`) unmoved**; **181-vs-179 group-count discrepancy carried verbatim, never claimed 181**; X-29 OPEN/BLOCKED; E0603; A-12G-07 open; OQ-UI-20/OQ-INV-01/OQ-TXT-03/OQ-RND-03/OQ-RND-07/OQ-RND-09 unchanged.

**Gates narrowed/removed/retained:** no existing gate renamed or removed; the **additive** `13F desktop (headless X11 smoke) — xvfb-run` job (PD-47) landed at impl-1 (Nexa CI only; never `continue-on-error`); the framebuffer golden contract enforced by `tools/verify/framebuffer_check.py` (impl-1) — golden regenerated exactly once (impl-2, reviewed act); unsafe baseline additive; docs link gate held (335 files at `d077444`); inventory checker additive-extended at impl-4 (UI-15; prior rows byte-identical; self-tests untouched).

**CI observed (conclusion-level, API only; logs never downloaded):**

| Head | Nexa CI push | Nexa CI PR | Release Gates push | Release Gates PR | Android 9G PR |
|---|---|---|---|---|---|
| `6498ddf` (impl-1 report head) | success | success | success | success | success |
| `edb5990` (impl-2 report head) | success | success | success | success | success |
| `75fff18` (impl-3 evidence head) | success | success | success | success | success |
| `45e23bb` (impl-3 closure head) | success (`52979562945`) | success (`52979571092`) | success (`52979562918`) | success (`52979571047`) | success (`52979570977`) |
| `d077444` (impl-4 docs head) | docs-only slice; locally re-verified (§1: tests 48/48, clippy exit 0, golden match, unsafe 106/39, link gate 0 broken); push-run conclusions observed via API after this slice pushes — any red is diagnosed per the impl-3 §6 protocol and fixed in a new commit, never laundered | — | — | — | — |

The impl-3 step-3 transient red (`0b58ec9` push CI: OQ-1/MSRV clippy `missing-debug-implementations`) was recorded in the impl-3 report §6, fixed in `75fff18`, and re-observed green; it is restated here so the closure audit does not launder it into a clean streak that never existed. At every 13F head the `13F desktop` xvfb leg was **success**; at `45e23bb` it carried the new `clicks=1` grep.

**A11y per impl-4 obligation:** normative non-claim landed verbatim in `docs/ui/DESKTOP_RENDERER.md` §6 (exact line pair); `KNOWN_LIMITATIONS.md` impl-4 addendum; inventory row UI-15 (`desktop-renderer` surface; owner 12H release review); no screen-reader verification exists or is claimed.

## 6. Acceptance reconciliation (design §15 / plan §5.13F exit gates)

| Gate | Disposition |
|---|---|
| ADR acceptance | **MET** — ADR-0061 (impl-1 acceptance `6004634`; impl-3 amendment `aebd6f0`), ADR-0062 (impl-1), ADR-0063 (impl-2 acceptance `36d734e`) |
| Desktop consumes 9C/9D (v1+v2)/9E/9F/Semantics; no parallel stack | **MET** — path dep on `nexa-ui`; zero engine edits in 13F; cargo tree shows one engine, no duplicated layout/render code |
| Text pipeline per ADR-0063 (closed Latin/Greek/Cyrillic LTR subset; fail-closed placeholder; sha256 startup face gate; no substitution) | **MET** — impl-2; marker `placeholders=2`; face gate refuses startup on drift (impl-2 tests) |
| X11 display (core protocol; MIT-SHM deferred); CPU framebuffer (ADR-0062) | **MET** — impl-1; depth fail-closed gate; zero unsafe sites |
| Input path (Tab/Shift-Tab/Enter/Space, click, resize, focus, window close) | **MET** — impl-3; 48/48; scripted `clicks=1` scenario observed by the CI xvfb leg |
| CI desktop/xvfb-run observed green | **MET** — §5 table; conclusion-level; per-line bytes not quoted (network) |
| Parity per design (structural + bit-identical geometry; documented non-claims for pixel/text/AT/decorations) | **MET** — §4; construction-claim split stated in doc §7 and KNOWN_LIMITATIONS impl-4 addendum |
| `docs/ui/DESKTOP_RENDERER.md` exists (normative); design doc remains rationale | **MET** — `d077444`; link gate 0 broken (335 files); UI-15 records the a11y non-claim |
| Closure audit + report; plan status line; handoff | **MET after this report + plan commit lands** — see §7 |
| Both baselines (1.97.0/1.100.1) green; fmt/clippy; unsafe 106/39; frozen zero; PD-7 | **MET** — §1 |
| PR #49 merge | **Owner-only** — not performed, not implied |

No acceptance criterion was silently unmet; none was re-scoped. (Per-slice rule "both workflows green before report" held at every 13F head observed above; for the docs-only impl-4 head, see the §5 table note.)

## 7. Deliverables checklist

- `docs/ui/DESKTOP_RENDERER.md` — **done** (`d077444`, link gate green).
- `docs/release/KNOWN_LIMITATIONS.md` — additive impl-4 addendum (8 bullets) — **done**.
- `docs/release/UI_CAPABILITY_INVENTORY.md` — UI-15 + `tools/release/ui_inventory_check.py` additive extension (`desktop-renderer` surface; `Phase 13F impl-4` qualifies) — **done**; checker OK (15 sections/104 bullets); self-tests green.
- `reports/PHASE_13_13F_REPORT.md` — **this file**.
- `docs/architecture/PHASE_13_PLAN.md` — §5.13F status → *Complete (impl-1..4 closed; see this report)* + next-eligible pointer — **landing in the next (final) commit of this slice** (kept separate from this file so each commit is independently green).
- **Handoff (next commissioned sub-milestone):** per plan §3's assumed order, 13D is closed, 13E is **BLOCKED-resource (PD-9; macOS runner + Xcode + iOS simulator; owner authorization required)**, and 13F is now closed — the **next eligible sub-milestone is 13G (LLVM or Cranelift backend, Priority 3)**, and it is **not commissionable without an owner decision**: it requires its own ADR **and a PD-5 revisit** before any code (plan §5.13G). 13H (benchmarks) follows 13G per §3. **Nothing about 13G/13H/13I/13J is started by this report; owner commission required.** 13C impl-3/impl-4 remain deferred (PD-31); 13E remains blocked; 13H deferred; 13I/13J not reached.
- Dependency note: 13G does not depend on 13F (sibling branches off the same UI substrate); the dependency that *does* bind is PD-5 (LLVM/Cranelift are post-RC) and the master-prompt Stage 7 method constraint for 13H. No 13F artifact is a prerequisite for any of them; the desktop path simply stops claiming anything beyond Linux/X11 v0.1.

## 8. Limitations (honest, carried and added)

- The **window leg is CI-authoritative** (PD-38/PD-47): this sandbox has no X server (`Xvfb`/`Xorg`/`weston` absent; no root; debian repos unreachable). Locally, only the dump/golden leg is exercised; CI is the observer of the window path. Recorded, not rounded up.
- **No pixel, text-rasterization, or a11y parity** claim of any kind; the golden pins this build on the CI runner only.
- **Input v0.1 is core-protocol only**: no XInput2, XIM/IME, clipboard, wheel/hover dispatch; `Escape` unmapped; TextField editing is engine-owned LTR with no selection.
- **MIT-SHM deferred** (`XPutImage` only; PD-45 item 3); Wayland absent; decorations WM-owned; 24/32-bit TrueColor required (else startup error); little-endian hosts only.
- **Subset is closed** (Latin/Greek/Cyrillic LTR only); complex scripts paint the labelled placeholder (`desktop-unsupported-script`); no BiDi (level ≥ 1); no emoji/CJK; OQ-TXT-03 unchanged.
- **Layout-geometry identity is a construction claim** (no shared corpus commissioned; F14 deferred) — stated, not measured.
- **No packaging, no release, no marketing, no comparative claim**; PR #49 owner-only; tag unmoved; 13F-impl-4 introduces no PD, resolves no OQ, lifts no freeze, touches no 13C/13E/13G/13H/13I/13J/13K–13N scope.
- Local full-workspace `cargo test` is not run (disk-bound); local claims limited to executed suites.

## 9. Open items handed to the owner

1. PR #49 merge decision (owner-only).
2. None of 13G/13H/13I/13J is started; **13G additionally needs the PD-5 revisit + its own ADR before any code** — recorded, not scheduled.
3. 13E (iOS) remains blocked-resource; 13C impl-3/impl-4 remain deferred; 13H deferred; 13D closed (2026-12-30).
4. Optional future commissions (never implied): Wayland leg (ADR-0061 amendment + headless compositor in CI), MIT-SHM (PD-3 disposition + cap decision), AT-SPI projection (own ADR; reopens F6), complex-script admission (F3 sub-decision), shared Android↔desktop corpus (design F14).
5. `KNOWN_LIMITATIONS` 13F impl-1..3 addenda stay outside the inventory enumeration (owner-ratification-gated, by design).

## 10. Sources

`docs/architecture/PHASE_13_13F_DESKTOP_RENDERER_DESIGN.md` (§5, §7–§10, §12–§15); `docs/ui/DESKTOP_RENDERER.md`; `docs/decisions/ADR-0061-linux-display-subsystem-x11-first.md` (+2026-12-31 impl-3 amendment); `ADR-0062-linux-rendering-backend-software.md`; `ADR-0063-linux-text-pipeline.md`; `docs/release/PHASE_13_DECISIONS.md` (PD-45/46/47); `docs/release/KNOWN_LIMITATIONS.md` (impl-4 addendum); `docs/release/UI_CAPABILITY_INVENTORY.md` (UI-15); `.github/workflows/ci.yml` (`13F desktop (headless X11 smoke) — xvfb-run`); `tools/verify/framebuffer_check.py`; `tools/security/unsafe_inventory.py`; `tools/release/ui_inventory_check.py`; `runtime/nexa-desktop/**`; per-slice reports `reports/PHASE_13_13F_IMPL_{1,2,3}_REPORT.md`; `reports/PHASE_13_13F_DESIGN_REPORT.md`; `reports/PHASE_13_13D_REPORT.md` (closure precedent); plan `docs/architecture/PHASE_13_PLAN.md` §3/§5.13F; CI runs enumerated in §5.
