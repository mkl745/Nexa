# Phase 13 — 13A-impl-2 (P1.1: static projected reinitialization) — Report

**Date:** 2026-12-27
**Branch:** `arena/7debe82d-nexa`
**Status:** **PASSED — ADR-0048 accepted (Proposed → Accepted for P1.1 only,
docs-only commit `f42ded7`); implementation executed strictly within its
allowlist; fail-before recorded against the pre-change compiler; pass-after
green at O0 and O2 under ASan+UBSan with LSan for the extended
partial-move matrix; both baselines re-verified at the session head; zero
frozen-stage files touched; B-1 remains open.**
**Decisions:** ADR-0048 (Accepted for this item only), ADR-0037 (pre-existing,
bounded P1.1), ADR-0038 (pre-existing, bounded P1.2 — contract unchanged).

---

## 1. Scope executed (exactly what the brief authorized; nothing else)

Per `docs/architecture/PHASE_13_13A_DESIGN.md` §5.13A and ADR-0048's recorded
allowlist: **projected reinitialization for the static-path shape set only.**
Delivered:

1. **ADR-0048 Proposed → Accepted** for P1.1 only (docs-only commit
   `f42ded7`; ADR-0049 (P0.3) and ADR-0050 (P0.2) remain Proposed untouched).
2. **MIR verifier** (`compiler/nexa-mir/src/verify.rs`, Decision 2 only):
   the overlap rule was split into three cases.
   - *Full overwrite / redefinition* (`AccessKind::Write`): the write place
     identical to a consumed static path, or a whole-local root overwrite,
     is now accepted and the covered path(s) are removed from
     `consumed_paths` by the caller. The remaining write-overlap rejection
     is unchanged for everything else.
   - *Remainder drop* (`AccessKind::RemainderDrop`): a compiler-generated
     remainder drop may cover moved static paths whose strict aggregate
     containers have no user-defined `Drop` (identical or prefix); the
     emitted code destroys only still-owned leaves (§Decision-4).
   - *Read* (`AccessKind::Read`): unchanged — reads overlapping a moved
     path remain rejected.
   - New `check_write_place_access` used for `Assign` targets only;
     `ownership_path_tests` extended by addition; two pinning tests
     rewritten in place (see §6).
3. **Codegen** (`compiler/nexa-codegen-c/src/emit.rs`, Decision 4 only):
   - `Assign` (after the RHS is evaluated, before the store) drops the
     still-owned leaves of the written path flag-aware, in §4 declaration
     order (Decision 4a), then the store happens, then all per-leaf
     `_owned*` bits under the written path are set to owned
     (Decision 4c, pre-existing `emit_partial_drop_flags_initialized_for_write`).
   - `Drop` on a place with static `Field` projections and tracked
     partial-move roots now emits flag-aware leaf drops under the dropped
     path instead of a wholesale `nx_drop_*` on the aggregate (§4 order,
     only still-owned leaves). Whole-local behavior is byte-identical to
     before (empty prefix). Async frames use the same `emit_stmt` path, so
     the cancellation-resume path applies the same rule (Decision 4 parity).
4. **Lowering** (`compiler/nexa-mir/src/lower.rs`, Decision 3): **no code
   change was required** — see §5.
5. **`partial_move_cleanup.rs`**: reinitialization fixtures added to the
   existing O0/O2 ASan/UBSan/LSan matrix (existing tests unchanged):
   whole-local overwrite after a partial move, projected overwrite of a
   moved leaf (`holder.name = …`), sibling-field use after reinit,
   reinitialization on one edge only at a branch join (read on the
   un-reinitialized edge remains rejected), and async-frame
   cancellation-resume parity after an in-place reinitialization.
6. **`verify.rs` unit tests**: `ownership_path_tests` grew 22 → 30
   (+10 additions, −0; the two rewritten pinning tests keep their place).
7. **`KNOWN_LIMITATIONS.md`**: P1.1 entry only — new dated bullet +
   the stale "writes overlap remains invalid" sentence corrected within
   the same entry (no other entry touched).
8. **`MEMORY_MODEL.md`**: §1.1 additive note only; §4 and normative text
   unchanged.

No other path was edited: no `runtime/`, no `compiler/nexa-parser|sema|hir`
(frozen under PD-11 — full ledger in §7), no ADR other than ADR-0048's
Status transition, no dependency change, `deny.toml` untouched, no new
crates.io dependency, no gate removed or relaxed beyond the one authorized
narrowing, no State fence touched.

## 2. Baselines (verified fresh this session, both heads)

Checkout recovery: the sandbox checkout had drifted to the base commit
`15229c3` with a dirty tree (1-line symlink stubs). Spot-checks of the
impl-1 deliverable blob hashes against `origin/arena/7debe82d-nexa`
(impl-1 report, test file, ADR-0047/48, design doc, KLM, MEMORY_MODEL)
all matched; `git reset --hard origin/arena/7debe82d-nexa` restored
`b351338`; tree clean before work (local-only; no force-push).

Toolchains were re-provisioned (the ephemeral `/tmp` prefixes were gone):
1.97.0 from PyPI (`arena-rust-toolchain[all]==1.97.0`), 1.100.1 from PyPI
(`rustc-bin` / `rustc-bin-driver` / `rustc-bin-llvm` 1.100.1;
`-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd`, `-j 2`).

| Toolchain | At pre-implementation head (`f42ded7`, ADR-acceptance docs-only) | At session head (this report's commit) |
|---|---|---|
| Rust 1.97.0 (`cargo test --workspace --locked --offline --lib --tests`) | **GREEN — 1,253/0/128** (`CARGO_EXIT=0`; `/tmp/baseline_197_impl2.log`; 128 suites) | **GREEN — 1,261/0/128** (`CARGO_EXIT=0`; `/tmp/verify_197_impl2.log`; 128 suites) |
| Rust 1.100.1 (`cargo test --workspace --locked --offline`, doctests included) | **GREEN — 1,323/0/164** (`CARGO_EXIT=0`; `/tmp/baseline_1100_impl2.log`; 164 suites) | **GREEN — 1,331/0/164** (`CARGO_EXIT=0`; `/tmp/verify_1100_impl2.log`; 164 suites) |

**Per-suite delta (both toolchains): exactly +8, all in the `nexa-mir` lib
suite (`ownership_path_tests`: 22 → 30). Every other suite is unchanged;
`partial_move_cleanup` stays 1 test (its fixture was extended in place);
128 and 164 result-line counts unchanged.** `enum_match_ownership` (8),
`owned_reassignment` (1), `ownership_path_tests` consumers, all State-gate
suites: unchanged and green.

Doctest note (1.100.1): `--workspace` includes doctests; the 1.97.0 path
remains `--lib --tests` per the standing recipe (no 1.97.0 rustdoc
component); the scopes are reported separately and both match the declared
baselines.

**ADR-0048 gate-text reconciliation.** ADR-0048's verification-gate clause
cites the pre-impl-1 totals (1,248 / 1,318). The impl-1 session landed +5
tests before ADR-0048 was drafted, so the authoritative pre-impl-2 baselines
are 1,253 / 1,323 and the session-head totals are 1,261 / 1,331 (+8 each).
The delta is exactly the eight new unit tests; there is no unexplained
mismatch. The ADR text is not edited post-acceptance; the session brief's
baselines supersede the stale numbers in the gate wording.

## 3. ADR-0048 acceptance (docs-only commit `f42ded7`)

`docs/decisions/ADR-0048-p1-1-projected-reinitialization.md`:
`Status: Accepted for 13A-impl-2 / P1.1 only (2026-12-27), by owner
authorization recorded in the 13A-impl-2 session brief.` + Status
transition line. ADR-0049 (P0.3) and ADR-0050 (P0.2) remain Proposed.
The accepted ADR's recorded non-frozen allowlist (consumed exactly):

| Path | Authorized change | Result |
|---|---|---|
| `compiler/nexa-mir/src/verify.rs` | Decision-2 only: split the overlap rule; keep every other diagnostic/constant/proof unchanged | done (§1.2) |
| `compiler/nexa-mir/src/lower.rs` | Decision-3 only; MIR IR (`ir.rs`) unchanged | **no change required — see §5** |
| `compiler/nexa-codegen-c/src/emit.rs` | Decision-4 only: reinitializing-write emission (drop still-owned leaves → store → set leaf bits; async-frame parity) | done (§1.3) |
| `compiler/nexa-codegen-c/tests/partial_move_cleanup.rs` | Add reinit regressions; existing tests unchanged | done (same 1 test extended in place) |
| `compiler/nexa-mir/src/verify.rs` (test module) | Add accept/reject unit tests | done (22 → 30) |
| `docs/release/KNOWN_LIMITATIONS.md` | P1.1 entry only | done |
| `docs/specification/MEMORY_MODEL.md` | §1/§1.1 additive note only | done (§1.1 only) |
| `reports/PHASE_13_13A2_P1_1_REPORT.md` | ADR-named report path | see variance below |

Frozen allowlist: **None** — and none was consumed; `nexa-parser`,
`nexa-sema`, `nexa-hir`, and `nexa-mir/src/ir.rs` are byte-identical to
their pre-session state (`git diff --stat` empty for those paths).

Two follow-up edits landed **after** `9ce5763`'s CI exposed failures (see
§11; recorded here because they are outside the ADR's recorded allowlist):
`compiler/nexa-codegen-c/src/emit.rs` — two `clippy::needless_borrow` call
sites in `emit_partial_drop_leaves_prefix` (mechanical, no semantic change),
and `docs/release/UI_CAPABILITY_INVENTORY.md` — mandatory Phase 12G gate
sync (UI-03 row, `KNOWN_LIMITATIONS.md` stays the source of truth). No
frozen-stage path, dependency, gate or fence was touched by either.

**Report-path variance (recorded, not silent):** the accepted ADR's
allowlist names `reports/PHASE_13_13A2_P1_1_REPORT.md`; the 13A-impl-2
session brief (the owner's authorization channel) mandates
`reports/PHASE_13_13A_IMPL_2_REPORT.md` — the same pattern as impl-1
(`1f7edbb`/`8bee158`). This report is that mandated file; the ADR file is
not edited to match; no second report is created. Content scope is exactly
as authorized.

## 4. Fail-before / pass-after — captured, attributable

**Fail-before** (`/tmp/fail_before_1100.log`): the new reinitialization
fixtures were added to `partial_move_cleanup.rs` with the compiler sources
untouched, then built and run on the 1.100.1 toolchain. The build reached
the MIR verifier and **rejected the fixture with `E0913` at stage Mir**,
four reinitialization sites × three diagnostics each, e.g.:

```
error[E0913]: use or drop of `_4.0` overlaps previously moved path `_4.0`
error[E0913]: reassignment of initialized drop-bearing place `_4.0` requires an immediately preceding drop
```

Attribution: the diagnostics name the projected `holder.name = …` reinit
write overlapping the path moved by `let moved = holder.name` — i.e. the
missing reinit semantics, not a link, environment or harness failure. (One
intermediate fixture iteration failed earlier at `E0403` — `cannot assign to
holder, which is not declared mut` — a fixture defect, fixed by declaring
the reinit fixtures' `holder`s `let mut`; not a compiler finding.)

**Pass-after** (`/tmp/pass_after_1100.log` and both full suites, §2):
`partial_move_remainder_cleanup_is_exact_and_sanitizer_clean_at_o0_and_o2`
green at **O0 and O2** under ASan+UBSan with `detect_leaks=1`/LSan
`exitcode=23`. Exact drop trace (both opt levels, observed):

```
… subtree-first/second/tail (pre-existing) …
DROP|reinit-remainder            (still-owned remainder, at the whole-local write)
DROP|reinit-moved                (previous moved value, scope exit)
DROP|reinit-new                  (reinitialized leaves)
DROP|reinit-new-remainder
DROP|reinit-proj-moved           (projected reinit: no drop at the write)
DROP|reinit-proj-new
DROP|reinit-proj-remainder
DROP|reinit-sib-moved            (sibling use unaffected)
DROP|reinit-sib-new
DROP|reinit-sib-remainder
DROP|branch-name / DROP|branch-remainder        (branch false edge: un-reinitialized)
DROP|branch-name / DROP|branch-remainder        (branch true edge)
→ branch-false edge: "reinit-branch-moved","reinit-branch-remainder";
  branch-true edge:  "reinit-branch-moved","reinit-branch-new","reinit-branch-remainder"
… async-moved / async-remainder (pre-existing fixture) …
DROP|async-reinit-moved          (async cancellation-resume parity)
DROP|async-reinit-new
DROP|async-reinit-remainder
```

All leaves drop exactly once; no double drops; no leaks; the sibling use
and the one-edge reinitialization at a branch join execute without drops of
still-owned leaves beyond the asserted trace. The pre-existing fixture
content and its asserted trace are unchanged. The branch-join reject case
is additionally pinned at the MIR level by
`rejects_branch_join_when_only_one_edge_reinitializes` (§6).

**ADR-0048 gate items:** (1) fail-before recorded ✓; (2) pass-after at
O0+O2 ASan+UBSan with LSan — whole-local overwrite, projected moved-leaf
overwrite, sibling use, async cancellation parity, branch-join fixture ✓
(the branch-join *reject* case is a verifier unit test; the sanitizer
fixture covers the accept/no-read edge); (3) negative matrix retained and
green (§6, §7); (4) remainder matrix unchanged and green,
`ownership_path_tests` grew only by additions ✓; (5) both baselines
re-verified at the session head (§2) ✓; (6) no frozen-stage path in the
diff; `KNOWN_LIMITATIONS.md` diff confined to the P1.1 entry ✓.

## 5. Decision-3 (lowering) — why `lower.rs` was not modified

The pre-existing lowering for `Assign` targets already synthesizes the
old-value `Drop(place)` exactly when the target is drop-bearing, the root
is initialized, and the path is a supported static target — i.e. exactly
the true positive set of this ADR's rule (plus fully-still-owned targets,
which is P1.2's case and must keep its Drop). Emitting nothing for
already-moved *leaves* is achieved without lowering knowledge because
(a) the verifier now admits the covered shapes instead of rejecting them
(Decision 2), and (b) the `Drop` emission is now flag-aware at the codegen
stage (Decision 4): moved leaves are skipped via their per-leaf ownership
bits, and the still-owned remainder is destroyed before the store in §4
order. The compound flow is therefore already `evaluate RHS once → drop
still-owned remainder → store → set bits`, which is what Decision 3 asks
for, and "Where lowering currently declines to lower a write overlapping a
consumed path, accept it" holds trivially: the lowering never declined —
the verifier did, and Decision 2 changed exactly that site.

Removing the lowering's synthesized `Drop` instead was considered and
rejected: the P1.2 verifier contract (an immediate drop for drop-bearing
projected reassignments, unchanged by this ADR) would then reject every
projected reassignment, and removing it would have widened this session
into the P1.2 rule. `lower.rs` and `ir.rs` are byte-identical to base.
The still-initialized remainder of the destination path is dropped before
the store by both the P1.2 drop (pre-store) and, redundantly and
flag-guarded, by Decision 4(a) at the `Assign`.

## 6. Gates: removed / narrowed / retained

**Narrowed (authorized): one.**

- The blanket write-overlap rejection in the verifier was narrowed, not
  removed. `rejects_write_overlapping_a_moved_static_field` was **rewritten
  in place** to `accepts_write_reinitializing_a_moved_static_field`
  (identical-path reinit, now accepted; the fixture models the lowered
  shape with its preceding `Drop`). `rejects_drop_and_reassignment_of_a_moved_static_field`
  was likewise rewritten in place to `accepts_drop_and_reassignment_of_a_moved_static_field`.
  **No test was deleted, weakened or quarantined; both were renamed to
  match their inverted expectations and assert the stronger property.**

**Retained and re-executed green at the session head (1.97.0; the 1.100.1
run likewise reported 0 failed across all 164 suites):**

| Fence / negative | Suite / test | Result |
|---|---|---|
| Partial overlap (write strictly inside a consumed composite) | `ownership_path_tests::rejects_write_into_moved_composite_subtree` (new) | green |
| Partial overlap (projected strict prefix of a moved leaf) | `ownership_path_tests::rejects_strict_prefix_projected_write_of_a_moved_leaf` (new) | green |
| Dynamic index write over moved path | `rejects_drop_bearing_dynamic_index_reassignment`, `rejects_dynamic_index_moves_inside_enum_payload_paths`, `rejects_partial_move_through_dynamic_index` | green, unchanged |
| `VariantField` write | `rejects_enum_payload_reassignment`, `rejects_moves_out_of_*`, `rejects_variant_projection_without_discriminant_proof` | green, unchanged |
| User-`Drop` containers | `rejects_write_overlapping_a_moved_path_through_a_user_drop_container` (new), `rejects_partial_move_through_user_drop_container` | green |
| Read-after-move | `rejects_use_of_a_previously_moved_static_field`, `rejects_dropping_parent_after_projected_move` | green, unchanged |
| Borrow overlap | `rejects_moves_out_of_shared/mutably_borrowed_enum_payloads`, `rejects_move_through_dereference` | green, unchanged |
| P1.2 contract (drop-before-write pair) | `owned_reassignment` (sanitizer, O0+O2), `accepts_immediate_drop_then_reassign_through_mutref`, `rejects_projected_reassignment_without_preceding_drop`, `rejects_nonadjacent_drop_before_projected_reassignment`, `rejects_reassignment_into_uninitialized_projected_root`, `rejects_drop_bearing_dynamic_index_reassignment` | green, unchanged |
| Branch-join union | `rejects_branch_join_when_only_one_edge_reinitializes` (new), `accepts_branch_join_when_both_edges_reinitialize` (new) | green |
| State gates `E0920` (enum + interior-mutability + one-shot capture) | `state_enum_gate`, `state_interior_gate`, `state_one_shot_cleanup` | green, unchanged |
| `E0801`, `E0201`, `E0412`, `E0603` | `state_update_noncopy`, ordinary_clone, enum_payload_workaround, UI gates | green, unchanged |
| Remainder matrix | `partial_move_cleanup` (existing cases) | green, unchanged |
| Canonical drop-free Vec-iteration pattern | `accepts_drop_free_vec_for_iteration_index_move`, `drop_free_for_index_move_is_supported` | untouched |

**Removed: none.** The `E0913`/`E0915` constants, the State backstop and
every other fence are untouched; `CORE_DEBT_PLAN.md` §2/§5 unchanged; the
P1.1 `State::set`/`replace` fence stays as lifted in 10.5e; no `E0920`
gate moved.

**Decision-2 interpretation (recorded, not silent):** the ADR's full-overwrite
case 2 ("write place is a strict prefix of a consumed path") is implemented
as **identical-path or whole-local-root overwrite** only — its own example
(`holder = …` after `holder.name` moved, i.e. the whole local is
overwritten, and the root-local clause 3). A *projected* strict prefix
(`holder.a = …` when only `holder.a.x` was moved) is rejected as partial
overlap, matching the ADR's explicit rejected example ("writing `h.a`
when only `h.a.x` was consumed"). The remainder-drop rule was correspondingly
extended from whole-local-only to any static prefix (including identical),
which is required for the P1.2 synthesized `Drop` on an identical moved
path to verify; emission is flag-aware so this is exact. Covered-path
removal for the write is caller-side (`retain`/`clear_local_path_facts`,
unchanged); `Read` never covers (read-after-move stays rejected).

## 7. Freeze-lift ledger / PD status

- **PD-11: fully preserved.** No `nexa-parser`, `nexa-sema`, `nexa-hir`
  file touched; `nexa-mir/src/ir.rs` untouched; no lift needed or consumed.
- **PD-14 / F-12D-04: untouched.** Parser unchanged; PD-14 triggers
  (1–4) remain armed and un-fired; F-12D-04 stays Medium, Deferred; §11 of
  the design doc unchanged.
- **PD-2 / B-1:** unchanged. This session broadens a bounded *static*
  reinitialization contract; no memory-safety wording upgrade is claimed
  for any item; B-1 stays open until all four debts close under their own
  impl sessions plus a separate owner-commissioned closure review.
- **PD-9, PD-4, PD-5, PD-6, PD-3:** unchanged. **A-12G-07:** stays OPEN.
  **deny.toml** untouched (2027-12-25 expiry still forces 13L). No new
  dependency; `Cargo.lock` unchanged.

## 8. OPEN OQs preserved

None resolved, narrowed, reworded or scheduled by this session — including
(non-exhaustively) `OQ-RND-05`, `OQ-ANI-03`, `X-29` (stays OPEN; `E0603`
unchanged), `OQ-EDT-01/02`, `OQ-PLG-*`, `OQ-A11Y-*`, `OQ-REC-*`,
`OQ-REG-*`, `OQ-PKG-01`, every `OQ-UI-*`, `A-12G-07`, `E0846`, `E0847`.
`OQ-3 Android NDK r30 Experiment 9A` remains opt-in/skipping by design.

## 9. Registers and dependencies

- `KNOWN_LIMITATIONS.md`: P1.1 entry only (new dated bullet + in-entry
  correction of the stale "writes overlap remains invalid" sentence).
- `UI_CAPABILITY_INVENTORY.md`: **mandatory gate sync, recorded — not an
  authorized scope item.** The `test_ui_inventory_check.py` /
  `ui_inventory_check.py --check` (Phase 12G) requires every Phase 09/10/10.5
  section's inventory row to declare the exact live bullet count. The new
  P1.1 entry bullet was placed inside the Phase 09 9B.1e-impl-b section, so
  UI-03's count went 10 → 11 and the enumeration was renumbered
  (the new reinit bullet is item 4). The gate now passes locally
  (`UI inventory OK: 13 section(s), 89 bullet(s)`). No other row changed.
- `MEMORY_MODEL.md`: §1.1 additive note only.
- `SECURITY_REVIEW.md`, `UNSAFE_INVENTORY.md`, `COMPATIBILITY_MATRIX.md`,
  `CORE_DEBT_PLAN.md`: unchanged (no new finding; no `unsafe`; no gate
  change). 13A-impl-2 performs no register reordering.
- **Flag-only, not edited (allowlist confines this session to the P1.1
  entry):** the P1.2 bullet in `KNOWN_LIMITATIONS.md` still says
  "moved/uninitialized projected targets are not reinitialized". After this
  change that is accurate only for shapes outside ADR-0048's covered set
  (partial overlap / dynamic / `VariantField` / user-`Drop`). The P1.2
  entry is out of scope for this session; a one-sentence owner-authorized
  refresh should accompany the 13A-impl-3 session or a dedicated docs
  sweep. Do not read the P1.2 bullet as a description of this session's
  contract.
- **Later milestones:** 13A-impl-3 may start only on explicit owner
  commission; nothing here authorizes or begins it, nor 13A-impl-4, nor
  13B/13C. ADR-0049 (P0.3, one-shot closure capture partial moves) and
  ADR-0050 (P0.2, State events) remain Proposed.
- Boundary (unchanged from design): 13A may unblock UI *prerequisites*
  only; every 13C item remains gated as recorded (pending futures need
  13B's reactor; TextField needs `OQ-RND-05`; transitions need
  `OQ-ANI-03`; async handlers need `X-29`/`E0603`/ADR-0022 staging).
  No 13B/13C claim is made or implied. `v0.1.0-rc.1` and declared head
  `9d9814b` untouched.

## 10. Lint/format status of touched crates

- `cargo fmt --check -p nexa-mir -p nexa-codegen-c` (1.97.0): **clean**
  (two formatting nits introduced in-session were reformatted before this
  report was written; fmt re-verified after the clippy fix).
- `cargo clippy --workspace --all-targets -- -D warnings` (1.97.0):
  **clean after fix** — this session's first committed code carried two
  `clippy::needless_borrow` errors in `emit_partial_drop_leaves_prefix`
  (passing `&leaf` where `leaf` suffices, both call sites). Both call
  sites were changed to `leaf`; the full workspace clippy then finished
  with `-D warnings` clean (25.4s). The 1.100.1 CI gate reported the
  identical two lints (see §11) and was not re-run locally — the
  PyPI-provisioned 1.100.1 prefix carries no `clippy-driver`; the fix is
  lint-mechanical and identical on both channels.
- Frozen crates: not in scope; untouched.

## 11. Commits and CI record

| Commit | Content |
|---|---|
| `1f7edbb` | 13A-impl-1: accept ADR-0047 (P0.1) — docs-only |
| `8bee158` | 13A-impl-1: impl + docs + report |
| `b351338` | 13A-impl-1: CI-record docs-only follow-up |
| `f42ded7` | 13A-impl-2: accept ADR-0048 (P1.1) — docs-only |
| `9ce5763` | 13A-impl-2: impl + tests + docs + this report |
| `c64fec7` | 13A-impl-2: CI-failure fix — needless_borrow (`emit.rs`) + UI-03 inventory sync (`UI_CAPABILITY_INVENTORY.md`) |
| (this commit) | 13A-impl-2: CI-record docs-only follow-up (observed green at `c64fec7`) |

**Observed CI (check-runs API, per head):**

- `b351338` (pre-13A-impl-2 head): all `pass` (`OQ-3` skipping by design);
  PR #49 `gh pr checks` exit 0.
- `f42ded7` (ADR acceptance, docs-only): **all 27 check-runs succeed**
  (MSRV floor, OQ-1/`1.100.1`, Docs+Spikes, Interop, Reproducibility,
  Sanitizers, SBOM, Supply chain, Workflow hygiene, Android 9G build/APK,
  Canvas/input jobs, `Docs, Links`; `OQ-3` skipped by design in both
  events). Observed after push via the check-runs API.
- `9ce5763` (impl-2): **3 failures, all attributable to the impl-2 commit**
  (see the fix-commit row above): MSRV floor (1.97.0) and OQ-1 (1.100.1)
  clippy gates both reported exactly `clippy::needless_borrow` × 2 at
  `emit.rs:2601/2602`; `Docs, Links & Phase 1-2 Spikes` reported the
  UI-03 bullet-count drift (10 → 11) from the Phase 12G inventory gate.
  Everything else passed (Android 9G build/APK, Canvas pixel/input jobs,
  Interop, Reproducibility, Sanitizers, SBOM, Supply chain, Workflow
  hygiene). Both clippy annotations were read via the checks API
  (`annotation_level=failure`); the Docs failure was reproduced locally
  with `tools/release/ui_inventory_check.py --check`.
- `c64fec7` (CI-failure fix): **all 32 check-runs succeed** across both
  events (MSRV floor, OQ-1/`1.100.1` clippy gates green — the failing
  lints are gone; `Docs, Links & Phase 1-2 Spikes` green — the UI-03
  row is back in sync; Android 9G jobs green; Sanitizers, Reproducibility,
  Supply chain, SBOM, Workflow hygiene green). `OQ-3` skipped by design in
  both events. `gh pr checks 49` exit 0 (2026-12-27), every listed gate
  `pass` except `OQ-3` `skipping`; PR head at time of observation:
  `c64fec7`. Run IDs: `52171049211` (Nexa CI, pull_request),
  `52171049225` (Android 9G Integration, pull_request),
  `52171049232` (Nexa Release Gates, pull_request); the push-event twin
  runs completed with the same conclusions.

Push: `origin/arena/7debe82d-nexa` (no force-push; no history rewrite; no
tag; RC untouched). `gh pr checks 49` must report `pass` for merge
consideration, but PR #49 stays OPEN; merge is an owner action.

## 12. Handoff to 13A-impl-3 (P0.3 — ADR-0049), and stop

- **Inputs ready:** design doc §5.13A; ADR-0049 (Proposed); this report;
  baselines green at session head (1,261/0/128; 1,331/0/164); P1.1 closed
  for the covered static set (this session complete).
- **Binding on 13A-impl-3 (from the design, not re-litigated here):**
  accept ADR-0049 only in its own session; strictly the recorded allowlist;
  fail-before/pass-after at O0/O2 ASan+UBSan+LSan; the partial-move-capture
  fence stays unless its own gate passes; both baselines re-verified; no
  13A-impl-4 start without its own commission; no freeze used here either;
  PD-14 untouched.
- **This session stops here.** No 13A-impl-3/4 work has been started; no
  13B/13C claim is made.

## 13. Non-claims (preserved)

No dynamic-index/dereference/`VariantField` reinitialization is claimed; no
projected-strict-prefix (multi-leaf) reinitialization of a partially moved
composite is claimed; no whole-program move-path proof is claimed (the MIR
verifier is a lowering-time checker, not a formal soundness proof); no
memory-safety wording upgrade (PD-2) is authorized; nothing is
"memory-safe" unqualified; no language-semantics, performance, platform,
certification, production-readiness or comparative claim is made; no
State-operation gate moved; panic/abort cleanup remains exempt per
`MEMORY_MODEL.md` §4; the sanitizer evidence covers the named fixture paths
only, not the whole language.
