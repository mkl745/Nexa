# Phase 13 — 13A-impl-3 (P0.3: partial static-field moves out of closure-environment captures) — Report

**Date:** 2026-12-28 (sandbox clock; session spanned 2026-12-26 → 2026-12-28 UTC)
**Branch:** `arena/7debe82d-nexa`
**Status:** **PASSED — ADR-0049 accepted (Proposed → Accepted for P0.3 only, docs-only
commit `729b1f6`); implementation executed strictly within its allowlist; fail-before
recorded against the pre-change compiler (re-established post-incident, see §4 and
§11); pass-after green at O0 and O2 under ASan+UBSan with LSan for the static
capture-sub-move matrix; both baselines re-verified at the session head; zero
frozen-stage files touched; B-1 remains open.**
**Decisions:** ADR-0049 (Accepted for this item only), ADR-0036 (pre-existing,
bounded P0.3), ADR-0048 (pre-existing, bounded P1.1 — ordering respected, see §5).

---

## 1. Scope executed (exactly what the brief authorized; nothing else)

Per `docs/architecture/PHASE_13_13A_DESIGN.md` §5.13A and ADR-0049's recorded
allowlist: **partial (static-`Field`) moves out of closure-environment captures
for the static shape set only.** Delivered:

1. **ADR-0049 Proposed → Accepted** for P0.3 only (docs-only commit `729b1f6`;
   ADR-0050 (P0.2) remains Proposed untouched). This was done before this
   session's implementation work; it is not part of this commit.
2. **Codegen** (`compiler/nexa-codegen-c/src/emit.rs`, ADR-0049 Decision 2 and
   Decision 5 only): per-**leaf** `_owned{i}_{path}` bits for captures whose type
   is a decomposable aggregate (struct/tuple, no user-defined `Drop` anywhere in
   the strict prefix), keyed by `(capture_index, leaf_path)`; a complete-capture
   move clears the capture's complete bits (local-style whole-capture behavior
   preserved); a static-field capture sub-move clears exactly the moved subtree's
   leaf bits; closure drop glue drops only still-owned leaves, in declaration
   order, after which the environment continues to the existing post-adapter
   cleanup points (UiStateSlot freshness branch, `State::with`/`State::update`
   adapter completion) — unchanged. `Assign` (after the RHS evaluates, before the
   store) drops the still-owned leaves under the written path flag-aware, then
   the store happens, then the per-leaf bits under the written path are re-armed
   (ADR-0048 Decision 4(a)/(c) analogue for capture leaves). The `Drop` arm
   emits flag-aware leaf drops under a capture-rooted dropped path; unsupported
   capture-root paths keep the fail-closed `E0920` diagnostic.
3. **MIR verifier** (`compiler/nexa-mir/src/verify.rs`, ADR-0049 Decision 3
   only): places rooted at a closure-environment capture deref whose remaining
   projections are all static `Field`s (strict aggregate containers must have no
   user-defined `Drop`) are admitted into the ordinary `consumed_paths` state
   machine — sibling disjointness, overlap/read-after-move rejection,
   conservative branch joins, whole-move remainder drop allowed. The
   `is_closure_capture_place` exclusion is narrowed accordingly (the bypass
   remains only for the unsupported shapes). `place_has_non_structural_dynamic_or_deref`
   refines the E0915 disjointness check so a capture root's own environment
   `Deref` is treated as structural for this rule. Five new unit tests
   (accepts sibling moves + complete-capture remainder drop; rejects
   read-after-moved-field; accepts capture-leaf reinitialization after an
   explicit covered drop; branch-join reject/accept pair).
4. **`state_one_shot_cleanup.rs`**: the fixture harness now instruments owned
   `String` destruction with `STR|<bytes>` markers in addition to the global
   drop counter; `run_c_capture` returns per-opt-level stdouts for marker
   assertions. New regression
   `static_submoves_from_captures_release_moved_and_remainder_exactly_once`
   covers `State::with` (fresh branch), `State::update` (early `return` path
   out of the adapter closure) and a nested-capture sub-move; each asserts the
   moved subtree drops exactly once (by its destination) and each capture
   remainder drops exactly once, at O0 and O2 under ASan+UBSan with LSan.
   `partial_moves_inside_nested_captures_remain_fenced` is retained (retargeted
   to a `Box<String>` deref capture shape, which stays unsupported) — the
   unsupported-subset fence is not weakened.
5. **`KNOWN_LIMITATIONS.md`**: P0.3 entry only — lifted for the static shape
   set; retained boundaries restated (reinit stays fail-closed; see §5);
   bullet count unchanged (89 bullets / 13 sections; the Phase 12G UI
   inventory gate still passes).
6. **`verify.rs` unit tests**: `ownership_path_tests` (= the whole `nexa-mir`
   lib suite) grew 30 → 35 (+5 additions, −0; no pinning test weakened).

No other path was edited: no `runtime/`, no `compiler/nexa-parser|sema|hir`
(frozen under PD-11 — §7), no `lower.rs` or `ir.rs`, no ADR other than ADR-0049's
status transition, no dependency change, `deny.toml` untouched, no gate removed
or relaxed beyond the one authorized E0920 narrowing, no State fence touched.

## 2. Baselines (verified fresh this session, both heads)

Two incidents shaped this section; both are disclosed so the numbers are
self-interpreting.

**Incident A — sandbox `/tmp` loss.** Mid-session the sandbox's ephemeral `/tmp`
was wiped (toolchain prefixes `/tmp/rust197`, `/tmp/venv1100`, `/tmp/venv197`,
`/tmp/cargo-home-*`, target dirs and **all** `/tmp` logs were deleted).
Consequences: (a) the fail-before log was lost — re-established, §4; (b) both
toolchains were re-provisioned from PyPI (`arena-rust-toolchain[all]==1.97.0`
for 1.97.0 — the 1.97.0 package ships only data1–data3 and its `install()`
hardcodes a nonexistent data4, so the extraction was driven manually with the
`zstandard` package; `rustc-bin`/`rustc-bin-driver`/`rustc-bin-llvm==1.100.1`
for 1.100.1); (c) all baseline claims below were **re-measured after the loss** — the 1.97.0
full workspace three times in total (two pre- and one post-clippy-fix;
1,267/0/128 every time), and the 1.100.1 full workspace: one pre-wipe run
green at 1,337/0/164 (log destroyed; measured before the wipe), one post-wipe
run that failed exactly one `rustdoc`-linked doctest (environmental cause,
disclosed in §2 — no source change), then green re-runs at 1,337/0/164 both
before and after the clippy-mechanical fix.

**Incident B — checkout drift.** The same event reset the checkout and its index
to the base commit `15229c3`; every branch commit's files appeared as
untracked/modified and the branch point *was* the local `HEAD`
(`git log` showed a single line). Recovery (local only; no force-push): the
four impl-3 files were backed up; `git fetch origin arena/7debe82d-nexa`
(remote head `729b1f6`); `git reset --hard origin/arena/7debe82d-nexa` — the same
procedure recorded in `reports/PHASE_13_13A_IMPL_2_REPORT.md` §2; the four
impl-3 files were restored from the backup. **Post-recovery `git diff
origin/arena/7debe82d-nexa --stat` reported exactly the four impl-3 files
(914 insertions), i.e. the pre-recovery disk tree was byte-identical to the
post-recovery one, so evidence collected before the incident remains valid;
both full-workspace suites were additionally re-run after the incident and
after the clippy-mechanical fix (see below) and are reported from those runs.**

| Toolchain | At ADR-acceptance head (`729b1f6`, docs-only since impl-2; baselines carried from impl-2's session head) | At this report's commit (final tree) |
|---|---|---|
| Rust 1.97.0 (`cargo test --workspace --locked --offline --lib --tests`) | **1,261/0/128** (carried from impl-2 §2; docs-only commits `644ad7e`/`729b1f6`) | **GREEN — 1,267/0/128** (`TEST_EXIT=0`; verified at the final tree: 128 `test result:` lines, 0 non-zero-failure lines, sum=1,267; two earlier full runs at the pre-clippy tree also yielded 1,267/0/128, identical) |
| Rust 1.100.1 (`cargo test --workspace --locked --offline`, doctests included) | **1,331/0/164** (carried; docs-only commits since) | **GREEN — 1,337/0/164** (`CARGO_EXIT=0`; full re-run at the final tree; 164 `test result:` lines, 0 non-zero-failure lines; 1,337 = 1,267 + 70 doctest passes) |

**Per-suite delta (both toolchains): +6, fully attributed.** `nexa-mir` lib
(`ownership_path_tests`) 30 → 35 (+5, the new capture tests, confirmed in both
logs); `state_one_shot_cleanup` 4 → 5 (+1, the new `static_submoves_…` test,
confirmed by `git show origin/arena/7debe82d-nexa:…state_one_shot_cleanup.rs`
listing four `#[test]` fns). Every other suite is unchanged; the 128/164
result-line counts are unchanged; no suite was lost, weakened or skipped. The
ADR-0049 gate text cites the pre-impl-1 totals (1,248/1,318); the authoritative
pre-13A-impl-3 baselines are 1,261/1,331 (impl-2 §2) and the session-head
totals are 1,267/1,337; there is no unexplained mismatch. The ADR text is not
edited post-acceptance.

**1.100.1 doctest-link note (environmental; disclosed).** The full 1.100.1
re-run initially failed exactly one doctest
(`runtime/nexa-async/src/lib.rs`, line 54) with
`the self-contained linker was requested, but it wasn't found in the target's
sysroot, or in rustc's sysroot`. Doctests are built by `rustdoc`, which does
not inherit `RUSTFLAGS`; the pre-wipe green run evidently carried equivalent
linker flags to `rustdoc` (lost with `/tmp`). Fix: re-run with
`RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"`
(the same flags as `RUSTFLAGS`) — the doctest and the full suite then pass
(1,337/0/164). This is not a gate relaxation: identical system linker (cc+bfd,
no self-contained) applied uniformly to rustc and rustdoc; nothing was
removed, allowed or skipped. One further self-inflicted environmental detour,
also disclosed: renaming a target directory mid-session invalidated the
`env!("CARGO_BIN_EXE_nexa")` path baked into the `agent_cli` integration test
(2 failures, `NotFound`); renaming the directory back restored the baked path
and the suite passed; **no source change was made for either detour.**

## 3. ADR-0049 acceptance (docs-only commit `729b1f6`)

`docs/decisions/ADR-0049-p0-3-closure-capture-partial-moves.md`:
`Status: Accepted for 13A-impl-3 / P0.3 only (2026-12-27), by owner authorization
recorded in the 13A-impl-3 session brief.` ADR-0050 (P0.2) remains Proposed.
The accepted ADR's recorded non-frozen allowlist (consumed exactly):

| Path | Authorized change | Result |
|---|---|---|
| `compiler/nexa-codegen-c/src/emit.rs` | Decision 2 and 5 only: per-leaf capture bits, narrowed `E0920` for the unsupported capture roots | done (§1.2; `git diff --numstat`: +311/−13) |
| `compiler/nexa-mir/src/verify.rs` | Decision 3 only: capture-rooted static paths enter the ordinary moved-path state machine; `is_closure_capture_place` narrowed accordingly; tests extended, not weakened | done (§1.3; +417/−20) |
| `compiler/nexa-codegen-c/tests/state_one_shot_cleanup.rs` | Add static-field capture-partial-move regressions; keep all existing tests (incl. `partial_moves_inside_nested_captures_remain_fenced` — retargeted, not deleted) | done (§1.4) |
| `docs/release/KNOWN_LIMITATIONS.md` | P0.3 entry only: lift the capture-partial-move boundary for the static shape set; retained boundaries restated | done (§1.5) |
| `reports/PHASE_13_13A3_P0_3_REPORT.md` | Create the 13A-impl-3 report | see variance below |

Frozen allowlist: **None** — and none was consumed; `nexa-parser`, `nexa-sema`,
`nexa-hir` and `nexa-mir/src/ir.rs` are byte-identical to their pre-session
state (`git status --short` shows only the four in-allowlist files). `lower.rs`
is also untouched — see §5.

**Report-path variance (recorded, not silent):** the accepted ADR's allowlist
names `reports/PHASE_13_13A3_P0_3_REPORT.md`; the 13A-impl-3 session brief (the
owner's authorization channel) mandates `reports/PHASE_13_13A_IMPL_3_REPORT.md` —
the same pattern as impl-1 (`1f7edbb`/`8bee158`) and impl-2
(`reports/PHASE_13_13A_IMPL_2_REPORT.md` vs ADR-named `…13A2_P1_1_REPORT.md`).
This report is that mandated file; the ADR file is not edited to match; no
second report is created. Content scope is exactly as authorized.

## 4. Fail-before / pass-after — captured, attributable

**Fail-before** (re-established after the `/tmp` loss, on a detached worktree at
the pre-implementation compiler `729b1f6`, with only the new fixture copied in):

```
test static_submoves_from_captures_release_moved_and_remainder_exactly_once ... FAILED
P0.3 closure fixture must emit C: Diagnostics { entries: [Diagnostic { schema_version: 1,
  code: "E0920", severity: Error, stage: Codegen, primary_span: Some(Span { … start:
  ByteOffset(428) … }), message: "E0920: partial moves from a closure-environment capture
  remain unsupported; move the complete captured value instead (Core drop-flag limitation)"
  … }, Diagnostic { … start: ByteOffset(907) … message: "E0920: … (Core drop-flag
  limitation)" … }, Diagnostic { … start: ByteOffset(1656) … message: "E0920: … (Core
  drop-flag limitation)" … }] }
```

Three diagnostics, one per static capture sub-move site (with-submove §428,
update-submove §907, nested-submove §1656), all at stage **Codegen** with the
verbatim `E0920` message — attributable to the unsupported partial-move capture
path, not to a link/environment/harness failure. The worktree was removed and
pruned; the repository is untouched by this check. (The original in-session
fail-before log was lost in the `/tmp` wipe; this re-establishes the same
observation against the same pre-implementation compiler.)

**Pass-after** (at this report's commit; both opt levels, ASan+UBSan, LSan
`detect_leaks=1`, `exitcode=23`):

```
test partial_moves_inside_nested_captures_remain_fenced ... ok
test persistent_handler_environment_remains_owned_until_handle_release ... ok
test one_shot_state_closures_drop_fresh_skipped_moved_and_remaining_captures ... ok
test persistent_hook_environment_remains_owned_until_runtime_clear ... ok
test static_submoves_from_captures_release_moved_and_remainder_exactly_once ... ok
test result: ok. 5 passed; 0 failed
```

`static_submoves_…` asserts exact `STR|<bytes>` traces on both component mount
invocations: the moved subtree (`with-destination`, `update-destination`,
`nested-destination`) drops exactly once (by its destination), and every capture
remainder (`with-remainder`, `update-remainder`, `nested-remainder`,
`nested-tail`) drops exactly once (by the environment); the early-`return` path
inside the `State::update` adapter is covered. Exact drop-counter assertion
(`DROP|1..=N`) is unchanged. The pre-existing four tests are unchanged in
strength; the fenced unsupported-subset test now models its shape with a
`Box<String>` deref capture (still `E0920`, still codegen-stage, still the
verbatim message).

**Adjacent gate suites at the final tree** (itemized, all green):
`state_one_shot_cleanup` 5/5, `state_update_noncopy` 1/1, `state_interior_gate`
8/8, `state_enum_gate` 23/23, `partial_move_cleanup` 1/1 (O0+O2 ASan/UBSan/LSan),
`owned_reassignment` 1/1 (O0+O2 ASan/UBSan/LSan), `enum_match_ownership` 8/8.
Total 47 adjacent tests, all green. (An earlier in-session sweep of a broader
related-suite set reported 52 tests green; after the `/tmp` incident this
itemized re-run covers the seven directly-adjacent suites and accounts for 47.
No test was deleted or quarantined anywhere: `state_one_shot_cleanup` went
4 → 5 (+1, the new test), every other listed suite kept its expected count.)
`nexa-mir` `ownership_path_tests` 35/35 green within both full-workspace runs.

**ADR-0049 verification-gate items:** (1) fail-before recorded ✓ (§4, verbatim);
(2) pass-after at O0 and O2, ASan+UBSan with LSan — with/update/early-return/
nested-capture paths and exact drop traces ✓; (3) moved subtree forwarded
onward is not dropped by the environment; remaining captures are released; the
environment itself is released exactly once (pre-existing persistent-hook /
persistent-handler tests, green) ✓; (4) negative matrix green and unchanged in
strength (`partial_moves_inside_nested_captures_remain_fenced`; `state_enum_gate`,
`state_interior_gate`, `state_update_noncopy`, `enum_match_ownership`; branch-join
conservatism pinned by new unit tests) ✓; (5) ADR-0048 ordering respected
(§5) ✓; (6) both baselines re-verified (§2) ✓; no test weakened, deleted or
quarantined ✓; no frozen-stage path in the diff ✓.

## 5. Decision-4 (ADR-0048 ordering) and reinitialization — fail-closed, not diverged

ADR-0049 Decision 4 binds capture reinitialization to ADR-0048 and forbids a
divergent capture rule. Honored, with the boundary made explicit and observed:

- **Verifier (MIR level).** A capture-rooted write that covers a moved capture
  leaf is accepted when an explicit covered `Drop` precedes it — pinned by the
  new unit test `accepts_capture_leaf_reinitialization_after_drop`
  (`Assign(Move) → Drop(name) → Assign(name, Move(_))` verifies clean), and the
  branch-join pair `rejects_capture_branch_join_when_only_one_edge_reinitializes` /
  `accepts_capture_branch_join_when_both_edges_reinitialize`.
- **Lowering (source level).** The lowering synthesizes a reinit `Drop` only for
  the P1.2 supported shapes (whole safe `&mut` pointee or static `Field` through
  plain struct/tuple — `lower.rs::supported_reassignment_target`, which is
  **not** extended to capture-rooted places, and `lower.rs` is untouched).
  A source-level reinitialization of a moved capture leaf inside a
  `State::update`/`with` closure therefore rejects with `E0913` today:

  ```
  error: reassignment of initialized drop-bearing place `_1.*.0.0` requires an
  immediately preceding drop
  ```

  Observed during this session while probing a reinit fixture
  (`captured.destination = Probe { … }` after moving `captured.destination`).
  The probe fixture was **reverted in full**; no such behavior is shipped and
  no test coverage references it. Enabling source-level capture reinit requires
  extending the lowering's reinit-drop synthesis to capture-rooted targets —
  its own authorization; it is not in ADR-0049's allowlist and this session
  did not take it.
- **Emission (C level).** When a covered write is verified (all bits armed),
  the `Assign` arm drops the still-owned leaves under the written path in
  declaration order before the store and re-arms their leaf bits after it
  (Decision-2 analogue of ADR-0048 Decision 4(a)/(c)), via
  `emit_capture_drop_leaves_prefix` and `emit_capture_leaf_flags_initialized_for_write`.
  Whole-capture moves clear all of the capture's leaf bits; static-field
  sub-moves clear exactly the moved subtree's bits; closure drop glue drops
  only still-owned leaves in declaration order, then env proceeds to the
  existing post-adapter cleanup. Leaf bits are env-struct `bool` fields, one
  per drop-bearing leaf, in declaration order, named
  `_owned{capture_index}_{path-suffix}` (`capture_leaf_flag_name`);
  `PartialDropLeaf` is reused as the leaf representation (path + type); no
  new key type. Complete-capture moves of non-decomposable captures still
  use the legacy `._owned{i}` bit.

## 6. Gates: removed / narrowed / retained

**Narrowed (authorized): one.** The capture-partial-move `E0920` is retained for
exactly the unsupported remainder: `Index`, non-environment `Deref`,
`VariantField`, user-`Drop` aggregate containers, and borrowed capture roots.
The diagnostic **message is byte-identical** to the pre-change text. The
supported static shape set no longer fires it (§4 pass-after).

**Retained and re-executed green at the final tree (both full workspaces
§2; suites §4):** read-after-move of moved capture leaves (unit), branch-join
conservatism (unit), user-`Drop`/`Box` capture sub-moves (fenced test),
State enum/interior-mutability backstops (23/8), `state_update_noncopy`
non-Copy `update` boundary (1), `enum_match_ownership` (8), `partial_move_cleanup`
and `owned_reassignment` P1.2 contracts (unchanged, green, sanitizer),
`state_one_shot_cleanup` persistent hook/handler runtime-owned release paths
(unchanged). `E0913`, `E0915` (with the added non-structural-capture-root
refinement for the disjointness predicate only), `E0201`, `E0412`, `E0801`,
`E0603`: untouched. No `E0920` backstop moved; State enum/interior gates
unchanged; the P1.2 write-overlap contract unchanged.

**Removed: none.** No test was deleted, weakened or quarantined; one suite grew
(`state_one_shot_cleanup` 4 → 5; `ownership_path_tests` 30 → 35); the fenced
capture test was retargeted to an unsupported shape (`Box<String>` deref),
per the ADR's allowance, keeping its name and its `E0920` assertion.

**Decision-3 interpretation (recorded, not silent):** capture-rooted places
enter the *borrowed-place* exclusion handling exactly as before for
unsupported projections; only the projection shapes in Decision 1 are admitted,
and only when every strict aggregate container on the path (excluding the final
value) lacks user-defined `Drop`. Borrowed capture roots remain non-movable in
all cases (a captured `borrow` is a non-environment `Deref` chain and stays on
the `E0920` side). Whole-capture moves are unchanged from 10.5d semantics.

## 7. Freeze-lift ledger / PD status

- **PD-11: fully preserved.** No `nexa-parser`, `nexa-sema`, `nexa-hir` file
  touched; `nexa-mir/src/ir.rs` untouched; `lower.rs` untouched (no freeze, and
  no change needed — see §5). No lift needed or consumed.
- **PD-14 / F-12D-04: untouched.** No parser change; triggers (1–4) remain
  armed and un-fired; F-12D-04 stays Medium, Deferred.
- **PD-2 / B-1:** unchanged. This session broadens a bounded *static*
  capture-partial-move contract with sanitizer evidence; no memory-safety
  wording upgrade is claimed; B-1 stays open until all four debts close under
  their own impl sessions plus a separate owner-commissioned closure review.
- **PD-9, PD-4, PD-5, PD-6, PD-3:** unchanged. **A-12G-07:** stays OPEN.
  **deny.toml** untouched (2027-12-25 expiry still forces 13L). No new
  dependency; `Cargo.lock` unchanged.

## 8. OPEN OQs preserved

None resolved, narrowed, reworded or scheduled by this session — including
(non-exhaustively) `OQ-RND-05`, `OQ-ANI-03`, `X-29` (stays OPEN; `E0603`
unchanged), `OQ-EDT-01/02`, `OQ-PLG-*`, `OQ-A11Y-*`, `OQ-REC-*`, `OQ-REG-*`,
`OQ-PKG-01`, every `OQ-UI-*`, `A-12G-07`, `E0846`, `E0847`. `OQ-3 Android NDK
r30 Experiment 9A` remains opt-in/skipping by design.

## 9. Registers and dependencies

- `KNOWN_LIMITATIONS.md`: P0.3 entry only (rewritten in place; dated phases
  10.5d + 13A-impl-3, ADR-0036/0049). Bullet count unchanged: the Phase 12G
  inventory gate passes (`UI inventory OK: 13 section(s), 89 bullet(s)`).
  Retained boundaries restated in the same entry: reinit fail-closed (`E0913`);
  `E0920` for `Index`/non-env `Deref`/`VariantField`/user-`Drop`/borrowed roots;
  persistent Handler/hook environments runtime-owned until their existing
  release path; panic/abort exemption per `MEMORY_MODEL.md` §4; the non-Copy
  `update` bounded boundary unchanged.
- `UI_CAPABILITY_INVENTORY.md`: unchanged — UI-03's count stays 11; the P0.3
  bullet was rewritten in place, not added.
- `MEMORY_MODEL.md`: unchanged (per the ADR, it needs none — the move-place
  rules are uniform; this session found no wording that misstates the new
  behavior).
- `SECURITY_REVIEW.md`, `UNSAFE_INVENTORY.md`, `COMPATIBILITY_MATRIX.md`,
  `CORE_DEBT_PLAN.md`: unchanged (no new finding; no `unsafe`; no gate change;
  no register reordering).
- **Later milestones:** 13A-impl-4 may start only on explicit owner commission;
  nothing here authorizes or begins it, nor 13B/13C. ADR-0050 (P0.2, State
  events) remains Proposed.
- Boundary (unchanged from design): 13A may unblock UI *prerequisites* only;
  every 13C item remains gated as recorded (pending futures need 13B's
  reactor; TextField needs `OQ-RND-05`; transitions need `OQ-ANI-03`; async
  handlers need `X-29`/`E0603`/ADR-0022 staging). No 13B/13C claim is made or
  implied. `v0.1.0-rc.1` and declared head `9d9814b` untouched.

## 10. Lint/format status of touched crates

- `cargo fmt --check -p nexa-mir -p nexa-codegen-c` (1.97.0): the three touched
  `.rs` files are **rustfmt-2024 clean** (`rustfmt --edition 2024 --check` on
  `verify.rs`, `emit.rs`, `state_one_shot_cleanup.rs`). `cargo fmt` was **not**
  run globally — the repo carries pre-existing formatting drift vs 1.97 rustfmt
  in unrelated files; reformatting them is out of scope.
- `cargo clippy --workspace --all-targets -- -D warnings` (1.97.0): **clean
  after fix.** The first run failed on exactly one new lint in this session's
  code — `clippy::map_flatten` at `emit.rs:2925` (`.map(Self::capture_static_sub_path).flatten()`),
  fixed to `.and_then(Self::capture_static_sub_path)` (clippy's own suggestion;
  semantics identical). Re-run: `CLIPPY_EXIT=0` (28s). The CI clippy gates
  (MSRV floor / OQ-1 1.100.1) will exercise the same; the 1.100.1 prefix carries
  no `clippy-driver`, so the 1.100.1 channel relies on CI for this lint class.
- Frozen crates: not in scope; untouched.

## 11. Commits and CI record

| Commit | Content |
|---|---|
| `729b1f6` | 13A-impl-3: accept ADR-0049 (P0.3) — Proposed → Accepted for P0.3 only (docs-only; pre-existing) |
| `82a94c0` | 13A-impl-3: impl + tests + docs + this report |
| (this commit) | 13A-impl-3: CI-record docs-only follow-up (observed green at `82a94c0`) |

**Session incident record (kept for the owner, condensed):** the sandbox's
`/tmp` was wiped mid-session (§2, Incident A) and the checkout drift reset
`HEAD` and the index to the base commit with the full branch content present
as working-tree modifications/untracked files (§2, Incident B). Recovery:
impl-3 files backed up; `git fetch`; `git reset --hard origin/arena/7debe82d-nexa`
(local only; no force-push; no history rewrite); impl-3 files restored;
post-recovery `git diff origin/arena/7debe82d-nexa --stat` = exactly the four
impl-3 files (914 insertions), proving content fidelity. A 1.100.1 doctest-link
detour (§2) was resolved with `RUSTDOCFLAGS`; a self-inflicted
`CARGO_BIN_EXE_nexa` path mishap in `agent_cli` (directory rename) was resolved
by renaming back; no source change was made for either. The fail-before
evidence was re-established on a detached worktree at `729b1f6` and the worktree
pruned; no stray files or worktrees remain (`git worktree list` → main only;
`git status --short` → exactly four `M` paths plus this report).

**Observed CI (check-runs API, per head):**

- `82a94c0` (impl-3): **all 26 check-runs succeed across both events**
  (two event groups). `pull_request` group — `Nexa CI` run
  `52227640120` (success), `Android 9G Integration` run `52227640138`
  (success), `Nexa Release Gates` run `52227640124` (success);
  `push` twins — `Nexa CI` run `52227634741` (success), `Nexa Release
  Gates` run `52227634680` (success); no push-event Android 9G run for
  this head (consistent with impl-2). Every gate `success` except
  `OQ-3` (`skipped`, manual/opt-in by design, both events). Includes
  MSRV floor (1.97.0) green (fmt, clippy `-D warnings`, unit+integration
  tests), OQ-1 (1.100.1) green, Sanitizers green, Reproducibility
  green, Supply chain green, SBOM green, Workflow hygiene green,
  Interop green, Docs/Links green, Android 9G build/APK and Canvas
  pixel/input jobs green. `gh pr checks 49` exit 0 (2026-12-28): 15
  `pass` + 1 `skipping` (OQ-3); PR head at time of observation:
  `82a94c0`.
- `729b1f6` (ADR acceptance, docs-only, pre-impl-3): not separately
  observed this session; the `82a94c0` record above is the authoritative
  observation for the current PR head.

Push: `origin/arena/7debe82d-nexa` (no force-push; no history rewrite; no tag;
RC untouched). `gh pr checks 49` reports `pass` (2026-12-28); PR #49 stays
OPEN; merge is an owner action.

## 12. Handoff to 13A-impl-4 (P0.2 — ADR-0050) — not started, and stop

- **Inputs ready:** design doc §5.13A; ADR-0050 (Proposed); this report;
  baselines green at the session head (1,267/0/128; 1,337/0/164); P0.3 closed
  for the supported static shape set (this session complete).
- **Binding on 13A-impl-4 (from the design, not re-litigated here):** accept
  ADR-0050 only in its own session; strictly the recorded allowlist;
  fail-before/pass-after discipline; both baselines re-verified; no freeze
  lift without the ADR's own amendment path; no 13B/13C claim.
- **This session stops here.** No 13A-impl-4 work has been started; no
  13B/13C claim is made.

## 13. Non-claims (preserved)

No dynamic-index/`Deref`/`VariantField`/user-`Drop` capture partial move is
claimed; no source-level capture reinitialization is claimed (fail-closed
`E0913`, §5); no general closure-call ownership claim (ADR-0050 is Proposed,
not started); no persistent Handler/hook environment claim beyond their
existing runtime-owned release path; no whole-program move-path proof is
claimed (the MIR verifier is a lowering-time checker, not a formal soundness
proof); no memory-safety wording upgrade (PD-2) is authorized; B-1 remains
open; nothing is "memory-safe" unqualified; no language-semantics, performance,
platform, certification, production-readiness or comparative claim is made; no
State-operation gate moved; panic/abort cleanup remains exempt per
`MEMORY_MODEL.md` §4; the sanitizer evidence covers the named fixture paths
only, not the whole language.
