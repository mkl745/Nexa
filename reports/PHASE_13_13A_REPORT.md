# Phase 13 — 13A Closure Report (Audit & Handoff)

**Date:** 2026-12-26
**Branch:** `arena/7debe82d-nexa` (PR #49, OPEN; merge is an owner action)
**Scope:** Phase 13 sub-phase **13A** closure audit — audit-and-handoff only.
**This report closes 13A (a sub-milestone); it is NOT a Phase 13 closure report.**
Phase 13 closure (13Z consolidation), if ever commissioned, follows the
21-section Part V format at phase scale; the status vocabulary is Contract §15
(`docs/architecture/PHASE_13_PLAN.md` §2).
**Status (Contract §15, honest):** **`PASSED_WITH_DOCUMENTED_LIMITATIONS`**
(§15 below; every limitation declared, with owner + next action). It is not
`PASSED`: see the unmet/special criteria list in §15. It is not `INCOMPLETE`
or `BLOCKED`: every commissioned item of 13A is implemented and evidenced;
nothing is waiting on an external precondition.

---

## 1. Pre-conditions: checkout, branch, RC tag

- **Drift recovery (this session).** Session start found the checkout at the
  stale base `15229c3` with a ~113-file dirty/untracked tree. Per the brief,
  the drift tree was backed up **before** any reset
  (`git stash -u -m "13A-closure pre-audit drift backup 2026-12-26 (base
  15229c3)"` → `stash@{0}`, kept in place, not dropped), the tree was
  re-aligned with `git reset --hard origin/arena/7debe82d-nexa` (local only;
  **no force-push, no history rewrite**), and the backup was then verified
  **byte-identical to HEAD `a16dc36`** for every one of the 113 files
  (34 tracked + 79 untracked; zero differences, zero missing). No unrelated
  dirty file existed to lose; the stash preserves them regardless.
- **Branch/head.** `arena/7debe82d-nexa` at **`a16dc36`**
  ("13A-impl-4: record observed CI at 6a4ca54"), `origin/arena/7debe82d-nexa`
  in sync; tree clean after reset.
- **RC tag.** `v0.1.0-rc.1` (annotated tag `46103e793310110c131af56522102b8f6996e9c9`)
  points at commit **`9d9814b`** — unchanged and untouched by all 13A sessions.

## 2. Primary status, honestly (Contract §15)

`PASSED_WITH_DOCUMENTED_LIMITATIONS` for 13A. The declared limitations
(all owner-commissioned or design-recorded, none newly discovered):

| # | Limitation | Owner / next action | Severity |
|---|---|---|---|
| L-1 | **B-1 stays open.** B-1 (Core ownership/memory-safety debt register, NFR-COR-04) is not closed by 13A. 13A closes the four named debts *bounded*, not the register item. | Owner: per-item PD-2 amendments at the 13A closure review, then B-1 disposition at a later owner-commissioned session. | High (register) |
| L-2 | **Per-item PD-2 wording not amended.** `KNOWN_LIMITATIONS.md` PD-2 bullet (safe-subset only) remains verbatim; no per-item amendment was authorized. | Owner sign-off + recorded PD amendment per item, at the closure review. | Process |
| L-3 | **E0910 on user `impl Drop` in UI source files** — new open finding (owner decision #2 this session). UI-profile source files with a component reject user `impl Drop` at MIR verify with `E0910` ("MIR function `drop` has no basic blocks"). Not fixed here (out of scope); reproducer recorded in `reports/PHASE_13_13A_IMPL_4_REPORT.md` §3.2; KLM entry added this session (§10). | Owner: future fix session (proper diagnostic or lowering fix); tracked in `KNOWN_LIMITATIONS.md` (Phase 13A Closure Addendum). | Medium-low (ergonomics; no soundness impact known) |
| L-4 | **P0.2 expected-type closure-parameter mode inference deferred** (ADR-0050 §Decision 3): ordinary closure parameters stay `ParamMode::Borrow`; revisit trigger recorded (a second by-value erased dispatch site, e.g. `Handler::new_async` under X-29/`E0603`). Not a 13A defect — an explicit deferral with evidence. | Owner: fires only on the recorded trigger; then registry entry + matrix extension + scoping ADR if sema/HIR inference is wanted. | Design-accepted deferral |
| L-5 | **`SECURITY_REVIEW.md` unchanged by 13A** (no 13A finding exists; register updated in place when any session records one, per plan §8). No register growth is claimed. | Each future session: add PD-3-formatted findings in place. | Process |
| L-6 | **Fail-before absent for P0.1 (ADR-0047) and P0.2 (ADR-0050)** — recorded, honest absence: no defect reproduces pre-fix (10.5c/ADR-0020 mechanism already covers both); both ADR verification protocols accept this ("no invented failing case"). P1.1 (ADR-0048) and P0.3 (ADR-0049) carry fail-before evidence. | None — accepted per ADR verification text. | Informational |

No criterion is silently unmet: §11 (Contract §15 criteria) records each
mandatory criterion with its evidence; the two nuances (L-5, L-6) are listed
there with pointers, not hidden.

## 3. Baseline verification (this session, at `a16dc36`)

| Head | 1.97.0 (`--workspace --locked --offline --lib --tests -j 3`) | 1.100.1 (`--workspace --locked --offline -j 2`, doctests, `RUSTDOCFLAGS`/`RUSTFLAGS` bfd recipe) |
|---|---|---|
| 13A-design head `992d539` | 1,248 / 0 / 128 | 1,318 / 0 / 164 |
| impl-1 head (`8bee158`) | 1,253 / 0 / 128 (+5 `enum_match_ownership`) | 1,323 / 0 / 164 (+5) |
| impl-2 head (`9ce5763`; incl. CI-fix `c64fec7`) | 1,261 / 0 / 128 (+8 `nexa-mir::ownership_path_tests`) | 1,331 / 0 / 164 (+8) |
| impl-3 head (`82a94c0`) | 1,267 / 0 / 128 (+5 `ownership_path_tests` 30→35; +1 `state_one_shot_cleanup` 4→5) | 1,337 / 0 / 164 (+6, same split) |
| impl-4 head `a16dc36` | **1,268 / 0 / 128** (+1 `native_tests` 37→38) | **1,338 / 0 / 164** (+1, same) |
| **13A cumulative** | **+20 / 0** | **+20 / 0** |

- This session re-ran the 1.97.0 baseline at `a16dc36`: **1268 passed /
  0 failed / 128 targets** (`CARGO_EXIT=0`; fresh `/tmp/target-closure-197`;
  128 `test result:` lines, zero failures — log retained at
  `/tmp/closure-baseline-197.log`; target dir removed afterwards to reclaim
  space — results persist in the log). The 1.100.1 baseline at `a16dc36`
  (doctests, bfd recipe) is re-run in this session; see §3a for the honest
  outcome (first attempt died on `/tmp` capacity at the link step with zero
  tests executed — recorded, not rounded up); the resumed attempt finished
  green: **1,338 / 0 / 164, `CARGO_EXIT=0`** (§3a).
  Per-suite deltas match the impl-session records exactly (table above);
  unexplained mismatch: **none**.
- 13A total = +20 tests per toolchain, fully attributed per suite (above).
- Note (1.100.1): this session hit the same `/tmp` capacity failure mode at
  the link step (`No space left on device`, zero tests run). Recovered by
  removing the 1.97.0 target dir (results persisted in its log) and resuming;
  the full honest record is **§3a**. Not rounded up, not silently retried.
- `cargo fmt --check` clean for touched crates; `cargo clippy` clean for
  touched crates (clippy ran in impl-4 and on the CI floor; MSRV floor job
  green, §4).
- Docs link gate (CI's own recipe) run after this session's docs edits:
  **291 markdown files, 0 broken relative links.** (§20.)

## 3a. 1.100.1 baseline — honest re-run record (this session)

- **Attempt 1** (fresh `/tmp/target-closure-1100`, `cargo test --workspace
  --locked --offline -j 2`, doctests included, bfd recipe): compiled the full
  workspace, then died at the final link of `nexa-mir` (lib test) with
  `rustc-LLVM ERROR: IO failure on output stream: No space left on device`
  (`CARGO_EXIT=101`); **zero tests were executed and nothing is observed
  green from that attempt.** The failure was `/tmp` capacity, not a code
  failure: root filesystem hit 100% (target dir 8.2 GB).
- **Recovery:** the completed 1.97.0 baseline was verified in its log (128
  suites green) and its target dir (`/tmp/target-closure-197`, 8.9 GB) was
  removed — no 13A claim rests on that directory; source and log were
  preserved. Disk back to 56%.
- **Attempt 2** (resume, same target dir and command; `cargo` reuses
  completed units): **GREEN — 1,338 / 0 failed / 164 targets**
  (`CARGO_EXIT=0`; 164 `test result:` lines, zero non-`0 failed` lines;
  log `/tmp/closure-baseline-1100b.log`). Matches impl-4 exactly; the
  unexplained mismatch that would force BLOCKED did **not** occur.
  Doctests are included in the 1.100.1 recipe (workspace default); the
  doctest suite was observed green in this run (all `test result:` lines
  above include the workspace doctest targets).

## 4. CI at the final 13A head (`a16dc36`) — observed, not inferred

`gh pr checks 49` at `a16dc36`: **exit 0** (15 `pass` + 1 `skipping` (OQ-3,
by design)). Check-runs API at
`repos/mkl745/Nexa/commits/a16dc36/check-runs` (26 runs, both event groups,
all `success`; `OQ-3` `skipped` ×2 by design; zero other non-success):

- push — Docs/Links `52239299493`; `Nexa Release Gates` `52239299505`;
  `Nexa CI` `52239308238` (MSRV floor 1.97.0 3m5s; OQ-1 1.100.1 3m7s;
  Reproducibility 2m19s; Sanitizers 1m23s; Supply chain 4m1s; SBOM 1m19s;
  Workflow hygiene 7s; Interop 37s).
- pull_request — Android 9G Integration `52239308234` (API 26/30/31/35,
  NDK r28+ build 1m38s, debug APK 1m37s, Canvas + shaped-text jobs all
  success); `Nexa CI` `52239308265` (all success incl. MSRV 3m5s and OQ-1 3m7s).

Both 13A-impl-4 heads were likewise observed green (`6a4ca54` and `a16dc36`;
`gh pr checks 49` exit 0 at both). Earlier 13A heads: impl-1 `b351338`
(committed-only record: `gh pr checks 49` observed exit 0 at `8bee158`);
impl-2 `644ad7e` (CI green at `c64fec7`, recorded; `9ce5763` had 2 failed
jobs — needless_borrow lint + UI inventory lint — fixed in `c64fec7` and
re-observed green; recorded, not hidden); impl-3 `4024969` (CI observed
green at `82a94c0`); impl-4 `a16dc36` (this head).

**Also observed at the closure commit `dfa2e16` (this session, after push):**
`gh pr checks 49 --watch` → **all `pass` except OQ-3 `skipping` (by design);
`EXIT=0`** — Docs/Links 15s; Interop 40s; MSRV floor (1.97.0) 3m5s;
OQ-1 1.100.1 2m24s; Reproducibility 2m25s; Sanitizers 1m14s; Supply chain
4m8s; SBOM 1m43s; Workflow hygiene 6s; Android jobs (API 26/30/31/35, NDK
r28+ build, debug APK) all pass. Both heads fully green.

## 5. Per-debt audit

### P0.1 — enum match on non-Copy payloads (ADR-0047; 13A-impl-1; head `b351338`)

- **ADR status:** Accepted for 13A-impl-1 / P0.1 only (2026-12-27, `1f7edbb`).
- **Commit chain:** `1f7edbb` (accept) → `8bee158` (implementation + evidence + report) → `b351338` (CI record).
- **Implementation:** test/docs-only — no compiler source change (`enum_match_ownership.rs` +264; `KNOWN_LIMITATIONS.md` P0.1 entry; `MEMORY_MODEL.md` §1.1 additive note; report).
- **Gate ledger:** none removed, none reworded; `E0920`/`E0201`/`E0913`/`E0915` fences retained verbatim; `SECURITY_REVIEW.md` unchanged (no finding). Ratified fences match ADR-0047 §Gate-removals=None.
- **Evidence:** extended nested/remainder fixtures green O0/O2 ASan+UBSan+LSan; exact-drop `(DDDDDD)` accounting; **no fail-before case exists** (honest absence, ADR-0047 verification §1). Evidence completions pinned behavior; no regression introduced (±0 non-test source).
- **Baselines:** +5/+5 per toolchain, all `enum_match_ownership`.
- **Audit result:** closure matches ADR-0047 exactly; allowlist consumed exactly; no out-of-allowlist edits by this item.

### P1.1 — static-field projected reinitialization (ADR-0048; 13A-impl-2; head `644ad7e`)

- **ADR status:** Accepted for 13A-impl-2 / P1.1 only (2026-12-27, `f42ded7`).
- **Commit chain:** `f42ded7` (accept) → `9ce5763` (implementation) → `c64fec7` (CI fix) → `644ad7e` (CI record).
- **Implementation:** `verify.rs` (overlap-rule split; owned-path reinitialization state machine; +534), `emit.rs` (per-leaf re-arm bits; +67), `partial_move_cleanup.rs` (+149), `verify.rs` tests 22→30, `KLM` P1.1 entry, `MEMORY_MODEL.md` §1.1 additive note.
- **Gate ledger:** verifier write-overlap `E0913` **narrowed** for the static full-overwrite/prefix/root full-cover case only (per ADR-0048); every other rejection retained (`rejects_write_overlapping_a_moved_static_field` rewritten in-place to the new accept/reject matrix — never deleted). `memory_model`/`CORE_DEBT_PLAN §3.2` semantics now match the ADR-0048 rule; no other diagnostic touched.
- **Fail-before:** recorded pre-change (MIR `E0913` at the reinitialization sites; `reports/PHASE_13_13A_IMPL_2_REPORT.md` §4). **Pass-after** at O0/O2 ASan+UBSan+LSan incl. branch-join and async-cancellation parity.
- **Out-of-allowlist edits (recorded, not silent):** `c64fec7` — two `clippy::needless_borrow` call sites in `emit.rs` (mechanical, no semantic change) and a mandatory Phase 12G UI-inventory sync (`UI_CAPABILITY_INVENTORY.md`, 12G gate `test_ui_inventory_check.py` requires exact live bullet counts). Neither touched a frozen path, gate, fence, or dependency; both are recorded in the impl-2 report §9/§11. Flagged here for completeness of the allowlist audit (§6).
- **Baselines:** +8/+8 per toolchain, all `nexa-mir::ownership_path_tests`.
- **Audit result:** matches ADR-0048; allowlist consumed as recorded; the two `c64fec7` edits are documented exceptions to the ADR allowlist, accepted and recorded at the time, not silently introduced.

### P0.3 — capture-partial-move (ADR-0049; 13A-impl-3; head `4024969`)

- **ADR status:** Accepted for 13A-impl-3 / P0.3 only (2026-12-27, `729b1f6`).
- **Commit chain:** `729b1f6` (accept) → `82a94c0` (implementation) → `4024969` (CI record).
- **Implementation:** `emit.rs` (per-leaf `_owned{N}_{path}` capture bits + flag-aware drop glue; +324/−13), `verify.rs` (capture-rooted static paths enter the ordinary consumed-path state machine; +437/−20), `state_one_shot_cleanup.rs` (+169), `KLM` P0.3 entry (89-bullet budget respected).
- **Gate ledger:** capture partial-move `E0920` **narrowed** to the unsupported remainder (`Index`, non-env `Deref`, `VariantField`, user-`Drop`/borrowed roots); capture reinitialization stays fail-closed `E0913` (`E0913` reinit for capture roots: not enabled — correct per ADR-0049 Decision 4); `partial_moves_inside_nested_captures_remain_fenced` retargeted, never deleted; nested-capture `E0920` diagnostic text byte-identical.
- **Fail-before:** recorded pre-change (codegen `E0920` at capture sub-move sites; `reports/PHASE_13_13A_IMPL_3_REPORT.md` §4). **Pass-after** at O0/O2 ASan+UBSan+LSan (static capture-sub-move matrix; remainder drop exact).
- **Baselines:** +6/+6 per toolchain (+5 `ownership_path_tests` 30→35; +1 `state_one_shot_cleanup` 4→5).
- **Audit result:** matches ADR-0049; allowlist consumed exactly; no out-of-allowlist edits by this item.

### P0.2 — Handler owned-event dispatch (ADR-0050; 13A-impl-4; head `a16dc36`)

- **ADR status:** Accepted for 13A-impl-4 / P0.2 only (2026-12-26, `be72409`).
- **Commit chain:** `be72409` (accept, docs-only) → `c9ceb89` (registry + matrix) → `2b24002` (docs §14.1 ×2 + KLM) → `6a4ca54` (report) → `a16dc36` (CI record).
- **Implementation:** `lower.rs` (`DISPATCH_SITE_REGISTRY` replacing the `Handler::new` name-match; `mark_dispatch_site_closure`; `dispatch_site_closures`), `native_tests.rs` (+1 additive matrix test; 37→38), `handler_abi_smoke.rs` re-run only (unchanged), `RUNTIME_API.md`/`STATE_MODEL.md` §14.1 (additive registry clarification), `KLM` P0.2 entry (registry + revisit trigger).
- **Gate ledger:** **none removed, none narrowed, none reworded** (ADR-0050 §Gate removals = None); `ParamMode::Borrow` default retained; `E0801`/`E0920`/`E0201`/`E0913`/`E0915` untouched; stale/rejected runtime drop path unchanged (re-run green). Registry conversion behavior-preserving (`EEE` matrix green pre/post; new matrix passes pass-before at `4024969` and pass-after).
- **Evidence:** dual-handler / mixed Copy+non-Copy component / nested ordinary `Borrow` closure / forwarded-onward cases green O0/O2 ASan+UBSan+LSan with exact drop accounting; **no fail-before case exists** (behavior-preserving conversion; recorded honestly, ADR-0050 verification §1).
- **Baselines:** +1/+1 per toolchain (`native_tests` 37→38).
- **Audit result:** matches ADR-0050; allowlist consumed exactly; no out-of-allowlist edits by this item.

## 6. Allowlist audit vs accepted ADRs (no silent narrowing)

Full 13A diff file set vs `992d539` at `a16dc36` (pre-closure): exactly the
20 paths listed in §7 — every one in some accepted ADR's allowlist **except**
the two `c64fec7` follow-ups (§5-P1.1; recorded in the impl-2 report, restated
here). Gate narrowings:
exactly two, both ADR-sanctioned, neither wholesale (§5-P1.1 `E0913` static
full-cover write overlap; §5-P0.3 `E0920` capture roots). No `E0920` site was
removed; no fence wording changed; no test was weakened, deleted,
quarantined or reordered; all count deltas additive (§3). Frozen crates
(`nexa-parser`, `nexa-sema`, `nexa-hir`) have **zero** diff vs `992d539`
(command-verified, §7); `nexa-mir/src/ir.rs` zero diff; `verify.rs`/`lower.rs`
changed only per ADR-0048/0049/0050. No PD-11 freeze lift was consumed
anywhere in 13A (as designed; §8).

## 7. Frozen-crate diff vs the 13A-design head (`992d539`)

```
$ git diff 992d539..a16dc36 --name-only -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir
(empty)
$ git diff 992d539..a16dc36 --name-only -- compiler/nexa-mir/src/ir.rs
(empty)
$ git diff 992d539..a16dc36 --name-only
compiler/nexa-codegen-c/src/emit.rs
compiler/nexa-codegen-c/tests/enum_match_ownership.rs
compiler/nexa-codegen-c/tests/native_tests.rs
compiler/nexa-codegen-c/tests/partial_move_cleanup.rs
compiler/nexa-codegen-c/tests/state_one_shot_cleanup.rs
compiler/nexa-mir/src/lower.rs
compiler/nexa-mir/src/verify.rs
docs/decisions/ADR-0047-p0-1-enum-match-evidence-completion.md   (acceptance only)
docs/decisions/ADR-0048-p1-1-projected-reinitialization.md       (acceptance only)
docs/decisions/ADR-0049-p0-3-closure-capture-partial-moves.md    (acceptance only)
docs/decisions/ADR-0050-p0-2-dispatch-site-owned-transfer.md     (acceptance only)
docs/release/KNOWN_LIMITATIONS.md
docs/release/UI_CAPABILITY_INVENTORY.md      (c64fec7; 12G mandatory sync, recorded)
docs/runtime/RUNTIME_API.md
docs/specification/MEMORY_MODEL.md           (§1/§1.1 additive notes per ADR-0047/0048)
docs/ui/STATE_MODEL.md
reports/PHASE_13_13A_IMPL_{1,2,3,4}_REPORT.md
```

Zero frozen-stage paths; `UI_CAPABILITY_INVENTORY.md` is the one path outside
ADR allowlists (12G-mandatory, recorded). No `.github/`, no `deny.toml`, no
`COMPATIBILITY_MATRIX.md`, no `SECURITY_REVIEW.md` change in any 13A commit.

**This closure session additionally touches** (owner-decision items of the
closure brief; none pre-exists in the 13A head): `docs/architecture/PHASE_13_PLAN.md`
(§3 assumed order + §5.13A status pointer), the four ADRs (report-path
normalization only), `docs/release/KNOWN_LIMITATIONS.md` (Phase 13A closure
addendum), plus this report. None of these adds new scope, a new gate, a
fence change, or a dependency.

## 8. PD ledger preservation

- **PD-11 (freeze) in force.** Zero freeze-lift ADRs were needed or consumed;
  the plan's BLOCKED-PD-11 posture for 13A was downgraded to "no lift
  required as designed" and the four ADRs carried `Frozen-stage allowlist:
  None` throughout. 12E-2 remains **BLOCKED-PD-11** (see `PHASE_12_DECISIONS.md`
  PD-11 row; KLM §Phase 12D addendum; untouched).
- **PD-14 (F-12D-04, parser recursion depth, Medium).** Disposition
  Deferred/Medium stands; SECURITY_REVIEW §4.1 wording untouched; no 13A
  file touches the parser, a diagnostic path, a depth counter or a recursion
  limit; no escalation trigger fired (abort-from-non-crafted-input, silent
  acceptance/wrong result, soundness impact, DoS on a supported long-running
  surface — all not established); 13N remains F-12D-04's only scheduled home.
- **PD-2 (safe-subset).** The KLM PD-2 bullet is verbatim: "Only an
  ownership/borrowing checked safe-subset is claimed; fenced Core debts
  (P0.1 enum match, P0.2 owned events, P0.3 one-shot closures, P1.1 partial
  moves, retained `E0920` gates) are explicit non-claims." No per-item
  amendment recorded (owner sign-off required; not authorized). **B-1 stays
  open** (L-1).
- **PD-7/PD-9/PD-1/PD-3/PD-8/PD-13:** unchanged; no new crates.io dependency
  entered the tree in 13A (zero `Cargo.*` changes); PD-9 macOS remains
  BLOCKED-resource; no release action, tag or manifest touched.
- **PD-14 trigger for 12E-2:** preserved; 12E-2 stays blocked.

## 9. ADR allowlist — report-path normalization (owner decision #1)

ADR-0047..0050 each name `reports/PHASE_13_13A{N}_P0_N_REPORT.md`-style
paths; the delivered (brief-mandated) reports are
`reports/PHASE_13_13A_IMPL_{1..4}_REPORT.md` (the impl-1..3 precedent and the
plan's `reports/PHASE_13_13A{1..4}_*_REPORT.md` pattern). Per owner decision
#1, this session **normalized the four ADR allowlists to the delivered
paths** (docs-only, one-line table-row edit each; no other wording changed).
The impl reports' "report-path variance" paragraphs remain historically
accurate records of their own sessions (the ADR named the other path at the
time); the ADRs no longer carry a stale filename. No technical content,
allowlist scope, or authorization changed.

## 10. E0910 fixture finding — recorded per owner decision #2

Added as `KNOWN_LIMITATIONS.md` §"Phase 13A Closure Addendum (2026-12-26):
`E0910` on user `impl Drop` in UI source files": a user `impl Drop` declared
in a UI source file fails MIR verification with `E0910` ("MIR function
`drop` has no basic blocks"); identical `impl Drop` in a component-free
module compiles; no `.nx` source in-tree combines `pub component` with a
user `impl Drop`; fixture-design blocker for the mixed Copy/non-Copy
dispatch-site case (13A-impl-4). Severity: medium-low, no known soundness
impact; **not fixed here** (out of 13A closure scope); owner action recorded
for a future fix session with a ready-made reproducer.

## 11. Contract §15 acceptance criteria (13A)

Gates required at a sub-milestone handoff (plan §5 + §8):

| # | Criterion | Result | Evidence |
|---|---|---|---|
| 1 | Both baselines green at head; explained per-suite delta | **Met** | §3 (1268/0/128; 1338/0/164 at `a16dc36`; +20/+20 cumulative, all attributed) |
| 2 | `fmt --check` / `clippy` clean on touched crates | **Met** | impl sessions + this session (MSRV floor CI green; §4) |
| 3 | Docs link gate green | **Met** | 289 files, 0 broken links (both before and after this session's docs edits; see §20) |
| 4 | CI green with run ids (or honest committed-only) | **Met** | §4 (all heads observed green; impl-2's transient red fixed and recorded) |
| 5 | Frozen crates untouched except under approved freeze-lift ADR | **Met** | §7 (empty parser/sema/HIR diff; `ir.rs` empty) |
| 6 | No new crates.io dep without PD-7 | **Met** | zero `Cargo.*` changes in 13A |
| 7 | No test weakened/deleted/quarantined; additions explained | **Met** | §3/§5/§6 (+20/+20, all additive; `ownership_path_tests` rewritten pinning cases keep place, recorded) |
| 8 | Registers updated in place (`KLM`) | **Met** | KLM P0.1/P1.1/P0.3/P0.2 entries updated in place; E0910 addendum added this session; `SECURITY_REVIEW.md` **unchanged — zero new findings**; `UNSAFE_INVENTORY.md` unchanged; `COMPATIBILITY_MATRIX.md` unchanged |
| 9 | No new claim without evidence; no comparative language | **Met** | No comparative wording anywhere in 13A; PD-2 unchanged |
| §5.13A exit (1) | Per-item exact-drop/leak evidence (sanitizer-clean) | **Met** | impl reports §4/§5; O0/O2 ASan+UBSan+LSan matrices green |
| §5.13A exit (2) | Both baselines green; regression tests fail pre-fix/pass post-fix per item | **Met with L-6** | P1.1/P0.3 fail-before recorded; P0.1/P0.2 honest absence (accepted per ADR verification protocols); see §15 |
| §5.13A exit (3) | `E0920` fence list updated only for proven items | **Met** | Two ADR-sanctioned narrowings; no wholesale removal (§6) |
| §5.13A exit (4) | `KNOWN_LIMITATIONS.md` updated in place | **Met** | P0.1/P1.1/P0.3/P0.2 entries in place + this session's addendum |
| §5.13A exit (5) | `SECURITY_REVIEW.md` register updated | **Met — with L-5** | No new finding exists; no update required by the ladder ("every new finding PD-3-formatted"); recorded honestly |
| §5.13A exit (6) | CI green with run ids | **Met** | §4 |
| Design §6.3 | 13A closure review is a separate owner-commissioned session | **Partially honored** | This session is the commissioned audit-and-handoff; the *PD-2 per-item amendments* at a review are **not** authorized and **not recorded** (L-1/L-2); no claim beyond `PASSED_WITH_DOCUMENTED_LIMITATIONS` |

Mandatory criteria unmet: **none silently**; the two judgment calls (exit-2
fail-before absence; exit-5 SECURITY_REVIEW unchanged) are explicit
limitations L-6 and L-5 with owners. If the owner adjudicates either as a
gate failure, the honest status reverts to `INCOMPLETE` for the affected
item — flagged here for explicit owner decision.

## 12. Registers and dependencies (13A as a whole)

- `KNOWN_LIMITATIONS.md`: four debt entries updated in place + Phase 13A
  Closure Addendum (E0910, this session).
- `SECURITY_REVIEW.md`: unchanged (zero new findings).
- `UNSAFE_INVENTORY.md`, `COMPATIBILITY_MATRIX.md`, `deny.toml`,
  `COMPATIBILITY_MATRIX.md`, CI config, `CORE_DEBT_PLAN.md`: unchanged.
- `MEMORY_MODEL.md`: §1/§1.1 additive notes only (ADR-0047/0048).
- Dependencies added anywhere in 13A: **zero** (PD-7 unused).
- Benchmark/workloads: untouched.

## 13. Open questions preserved

None resolved, narrowed, reworded or scheduled by any 13A session —
including `OQ-RND-05`, `OQ-ANI-03`, `X-29` (OPEN; `E0603` unchanged),
`OQ-UI-*`, `A-12G-07` (OPEN), `OQ-EDT-*`, `OQ-PLG-*`, `OQ-A11Y-*`,
`OQ-REC-*`, `OQ-PKG-01`, `OQ-03` (skipping by design; opt-in manual run).
`OQ-UI-16` (RESOLVED by ADR-0020) and `OQ-UI-20` (OPEN) untouched.

## 14. Tag / release state

`v0.1.0-rc.1` → commit `9d9814b` (annotated tag `46103e79…`), unchanged. No
release, tag, manifest, provenance, attestation or publication action exists
or is claimed anywhere in 13A. No comparative or performance claim. No
"memory-safe"/Rust-equivalence claim (PD-2 safe-subset only, L-2).

## 15. Primary status — `PASSED_WITH_DOCUMENTED_LIMITATIONS` (recap)

Why not `PASSED`: L-1 (B-1 open), L-2 (PD-2 not amended — owner sign-off
only). Additionally declared: L-3 (E0910), L-4 (P0.2 inference deferral),
L-5 (SECURITY_REVIEW unchanged — no findings), L-6 (two items carry no
fail-before by design). Why not `INCOMPLETE`/`BLOCKED`: all commissioned
work is implemented and evidenced; zero external preconditions; every
limitation has an owner and a next action.
**Upgrade path to `PASSED`:** owner-commissioned closure review records the
per-item PD-2 amendments (with the exact closed shapes), disposes B-1's
register entry per the amended PDs, and either confirms SECURITY_REVIEW
carries no 13A findings (accepted) or adds them. No 13A session may take
that step on its own.

## 16. Handoff — next commissioned sub-milestone

**Next: 13C-textfield (`OQ-RND-05`)**, per the assumed order recorded in
`docs/architecture/PHASE_13_PLAN.md` §3 (owner decision, 2026-12-26;
revisable): 13C-textfield → 13C-animations → 13B → 13C-pending-future →
13D → 13E/13F → 13G/13H → 13I/13J → 13K–13N.

| Why first | Detail |
|---|---|
| Self-contained & fast | One contract gap (`TextField.value` never reaches semantics); no backend, renderer or async dependency; no freeze-lift. |
| Direct UI/UX value | Forms are the 9E-era credibility surface: controlled `value` reaching semantics, focus/IME behavior, two-way sync with `State<String>`. |
| Prerequisites clear | Needs: UI runtime stable (✓ Phase 09/10), 13A closure (✓ this report), owner confirmation of the DisplayList/semantics wording bump (9E fix, not a new renderer). No 13B reactor needed. |
| Risk bounded | Changes confined to UI surface (`ui` semantics builder + handlers); fences (`OQ-A11Y-02` decided not-MVP-4; `OQ-RND-05` open) are the items under review — the owner must confirm scope and the ADR/PR shape before implementation. |
| Not claimable in 13A | Owner commission required; nothing here or in 13A implies it is done. |

Pointers (existing docs; no paraphrase of their contents):
- `docs/ui/UI_LANGUAGE.md` §4.7 (`TextField`), §6.4 (re-render marking), § two-way binding (`TextField(value: draft)`), property table (~L229, L302, L621, L777, L849).
- `docs/ui/STATE_MODEL.md` §7 (event handling; Compact/Pro pair for `TextField(value: name, …)`), §17 (Compact/Pro two-way equivalence), §19 (open questions). *(The brief's "STATE_MODEL §16" points at "Preview state fixtures" in the current file — the TextField-relevant sections are §7/§17/§19; recorded here rather than paraphrased.)*
- OQ register: `docs/ui/ACCESSIBILITY.md` (`OQ-RND-05` row: "Can a TextField…"; decided-adjacent `OQ-A11Y-02` stays not-MVP-4); `docs/release/KNOWN_LIMITATIONS.md` (Phase 09 9E entry; `TextField.value` always `None`, cannot be disabled; UI-09 inventory row); `docs/ui/ACCESSIBILITY.md` §12.
- Constraints to respect: `docs/decisions/ADR-0024-render-tree-and-hybrid-presentation.md` (9E `value` semantics), `ADR-0027-semantics-ir-and-a11y-requirement-wording.md` (value source open), `PHASE_13_PLAN.md` §5.13C exit gates (controlled `value` reaching semantics; focus/IME; two-way sync tests incl. semantics snapshot).
- 13C-pending-future stays gated on 13B; 13C-animations (`OQ-ANI-03`) is second per the assumed order; neither is authorized or started.

**This session stops at the handoff.** 13C-textfield (and everything else
after 13A) waits for owner commission. No 13C/13B/13D artifact was touched;
no code was written; no OQ was resolved.

## 17. Closure-session commits

| Commit | Content |
|---|---|
| `dfa2e16` | 13A-closure: report + plan §3/§5.13A pointers + ADR-0047..0050 report-path normalization + KLM E0910 addendum |
| (this commit) | 13A-closure: record observed CI at the closure head (`gh pr checks 49 --watch`; all pass except OQ-3 skipping; exit 0) |

Zero commits = BLOCKED per the brief; this commit exists.

## 18. Non-claims (preserved)

No Phase 13 closure claim; no 13B/13C/13D/13Z claim; no PD-2 upgrade claim
(L-2); B-1 not closed (L-1); no E0910 fix claim (L-3); no `Handler::new_async`
/ `nxr-async` / X-29 / `E0603` claim (L-4); no OQ resolved; F-12D-04/PD-14
untouched; PD-11 fully in force; no `unsafe` added; no release, tag, RC,
renderer, performance, platform, certification, production-readiness or
comparative claim; panic/abort cleanup remains exempt per `MEMORY_MODEL.md`
§4; sanitizer evidence covers the named fixture paths only; the `v0.1.0-rc.1`
tag and RC head `9d9814b` are untouched.

## 19. Traceability index

- ADRs: `docs/decisions/ADR-0047-p0-1-enum-match-evidence-completion.md`, `-0048-p1-1-projected-reinitialization.md`, `-0049-p0-3-closure-capture-partial-moves.md`, `-0050-p0-2-dispatch-site-owned-transfer.md`.
- Impl reports: `reports/PHASE_13_13A_IMPL_{1,2,3,4}_REPORT.md`; design: `docs/architecture/PHASE_13_13A_DESIGN.md`; plan: `docs/architecture/PHASE_13_PLAN.md`.
- Baseline logs: `/tmp/closure-baseline-197.log` (this session), `/tmp/impl4-*.log`-equivalents consumed in impl-4 (`/tmp/impl4-baseline-197.log`, `/tmp/impl4-baseline-1100.log`); per-session logs cited in each impl report.
- Drift backup: `stash@{0}` "13A-closure pre-audit drift backup 2026-12-26 (base 15229c3)" — verified byte-identical to `a16dc36`; kept, not dropped.

## 20. Post-edit docs verification

Docs link gate re-run after this session's docs edits (ADR normalization ×4,
`PHASE_13_PLAN.md` §3/§5.13A, `KNOWN_LIMITATIONS.md` addendum, this report):
**OK — 291 markdown files, 0 broken relative links.** `git diff --check`
clean is asserted on commit. (CI on the closure commit re-checks the same
gate.)

*Stop line: 13A closure audit + handoff only. 13C-textfield is not started;
it waits for owner commission.*
