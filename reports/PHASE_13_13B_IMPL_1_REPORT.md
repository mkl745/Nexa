# Phase 13B-impl-1 Report — Reactor Core + Unsafe Carve-Out

- **Date:** 2026-12-28
- **Branch:** `arena/7debe82d-nexa` (HEAD at session start: `a6f2767`)
- **PR:** #49 (open; merge = owner; never merged here)
- **Commission:** 13B-impl-1 (brief 2026-12-28). Plan-normative:
  `docs/architecture/PHASE_13_PLAN.md` §5.13B. Design-normative:
  `docs/architecture/PHASE_13_13B_DESIGN.md` + `reports/PHASE_13_13B_DESIGN_REPORT.md`
  (§"13B-impl-1"). ADR-0053 (Proposed → Accepted **for 13B-impl-1 scope
  only** this session).
- **Status:** see §15 (final status at report commit). **13B-impl-2 is NOT
  started.**

---

## 0. Pre-conditions

### 0.1 Drift recovery (incident #3, 2026-12-28)

At session start, HEAD was found at **`15229c3` (main)** with a dirty tree —
a recurrence of the external `.git` rollback class (incidents #1/#2 same
day). Recovery:

1. `git fetch origin arena/7debe82d-nexa` → `a6f2767` (as expected).
2. Backup of the dirty tree: `/tmp/nexa-13b1-backup/drift.patch`
   (347,891 B), `vs-origin.patch` (1,288,721 B), `vs-origin-files.txt`
   (89 entries), `worktree.tar` (21 MB). `/tmp` is volatile — not durable.
3. Content-equality verification: every path git reported as differing
   between worktree and origin was classified. The 89 paths in the
   vs-origin diff were all "deleted" entries = **arena-branch files left
   on disk as untracked leftovers** (not in HEAD=main); each was verified
   **byte-identical** to `origin/arena/7debe82d-nexa` via `cmp` against
   `git show`. **Zero CONTENT-DIFFERS.**
4. `git reset --hard origin/arena/7debe82d-nexa` → clean `a6f2767`.
   No force-push, no history rewrite; `recovery/13c-animations-096042d-drifted`
   untouched.

Note: after the reset, the tree is clean (`git status --short` = 0); the
untracked leftover files adopted the branch's tracked copies exactly.

### 0.2 Baselines

| Item | Result |
|---|---|
| Rust 1.100.1 (`--workspace`, doctests; bfd recipe; `--locked --offline`) | Baseline at `a6f2767` **source-identical** to `7852482` measured in 13B-design: **166 test-result lines / 1350 passed / 0 failed** (`/tmp/13b-baseline-1100.log`, `CARGO_EXIT=0`). The 13B-design commits (`2384104`, `a6f2767`) changed only Markdown; no re-run before impl. Full re-run is performed at the 13B-impl-1 head (§13). |
| Rust 1.97.0 | **CI `msrv-floor-1-97` evidence is authoritative** (owner decision, 13C-animations; PyPI has no 1.97.0 `rustc-bin` wheel — confirmed again: only 1.100.0/1.100.1/1.101.0). CI at `a6f2767`: **MSRV PASS** (2m44s). |
| CI at `a6f2767` | **Docs, Links & Phase 1-2 Spikes — FAIL (15s)** — defect introduced by the 13B-design commit (3 relative links in ADR-0053 pointing at non-existent filenames). Root-caused and **fixed in this session's docs commit** (scan now reports 0 broken relative links). MSRV and all other jobs pass. |
| Doctest path | RUSTDOCFLAGS with bfd flags per 12B recipe (13C-established); part of the 166 lines. |

Frozen parser/sema/HIR: **zero touches** in this session.

## 1. Owner decisions PD-15 … PD-19 (docs-only commit, FIRST)

Recorded in `docs/release/PHASE_13_DECISIONS.md` (new file, per brief
"or nearest equivalent per repo convention" — PHASE_12_DECISIONS.md is
Phase-12-scoped; Phase 13 gets its own record). Summary:

| PD | Decision | Revisit |
|---|---|---|
| PD-15 | **Raw `extern "C"`** — no vendored `libc` (would break the ≤ 12-site cap) | new ADR + PD-7 if > cap FFI needed or macOS runner appears |
| PD-16 | **System OpenSSL 3** for TLS (plan-normative); vendored rustls+ring **rejected for 13B** (ring unsafe would break the cap); hermetic-TLS gap documented as limitation | hermetic-TLS proposal → separate ADR + carve-out |
| PD-17 | **Linux-only closure**; kqueue design-only/unverified (PD-9; no macOS); additive-backend API so kqueue can be added without breaking change | macOS runner availability |
| PD-18 | **≤ 12 sites / +1 crate APPROVED**; PD-3 dispositions each; zero unbounded; no blanket lift; exceed → STOP → BLOCKED | any >cap site / 2nd crate / unbounded ⇒ immediate PD-18 review |
| PD-19 | **Reactor opt-in for 13B closure**; thread-per-connection default preserved; flip requires later owner ADR + parity evidence | post-parity owner commission |

**Correction of a 13B-design CI defect (same docs commit):** ADR-0053's
relative links to ADR-0006/ADR-0016/ADR-0020 pointed at filenames that
do not exist; fixed to the actual filenames; repo-wide relative-link
scan now reports **0 broken links**. This was the cause of the Docs job
failure at `a6f2767`.

## 2. Step commits

_(one entry per commit; each pairs code/docs with its report section)_

1. `13B-impl-1: PD-15..PD-19 owner decisions (docs-only) + fix 3 ADR-0053 relative links`
   — PD record + `docs/architecture` untouched + this report §0–§2.

_(subsequent sections appended by later commits; see §14)_
