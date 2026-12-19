# Phase 09 9B.6a Report — Synchronous reactive end-to-end

**Status: 9B.6 partial; 9B.6b deferred to 9B.5b.**

9B.6a covers the synchronous half of 9B.6: V-01, V-12, and V-13 as root components
through `nx_ui_run`, same-frame write coalescing, and regression. It does not cover
async consistency (9B.6b), which needs 9B.5b. 9B.5b is not started and remains
UNMET. Composed child components do not yet work (see §5), so the composed render-count
and clean-subtree items are not met.

## 1. Pre-conditions and baseline

- Branch `arena/ff995e4a-nexa`, base HEAD 2aeeb2a (9B.5a, pushed).
- Pre-condition: non-doc aggregate at the start of 9B.6a was **766 passed / 0 failed**
  across 70 test binaries (`/tmp/s/base6a.log`). This matches the required 766/0/70.
  The exit status was 101 because of 28 doctest failures (rustdoc is absent). These
  are the same 28 as before 9B.6a.
- Toolchain: `arena-rust-toolchain[all]==1.97.0` from PyPI wheels, extracted to
  `/tmp`. No rustup. No `rustdoc`, so doctests cannot run.
- Final non-doc aggregate after 9B.6a: **774 passed / 0 failed / 1 ignored** across
  71 test binaries (`/tmp/s/final6a.log`). The same 28 doctest failures, with no
  other failures. The delta is +8 passing (the new `sync_reactive_e2e` tests), +1
  ignored (the child-registration gap, §5), and +1 binary.

## 2. Design (what was built)

- **UiHandlerClone (fix).** `V-13` calls `on_page.clone()` on a `Handler<I32>`
  under `RuntimeProfile::Server`, which previously failed with E0801 from MIR.
  `RuntimeOp::UiHandlerClone` (additive MIR variant) and a lowering arm for builtin
  `("", "clone")` on `Handler` receivers. Emission is `nx_ui_handler_retain(*(h))`,
  which adds a reference and returns the same handle (ADR-0020; `nx_ui_handler_retain`
  in `nxr_ui.h`). Only `Handler` receivers take this path. Other receivers keep the
  existing unsupported-profile path. Frozen parser, sema, and HIR are unchanged.
- **Test harness** `compiler/nexa-codegen-c/tests/sync_reactive_e2e.rs`. Each sample is
  emitted from its verbatim fixture, compiled with ASan+LSan (plain fallback), and driven
  by a scripted pump through `nx_ui_run`. The pump prints `FRAME k` and a tree dump before
  each input. `frames()` now groups output per step. `prelude()` returns output before
  `FRAME 0`, so the mount and initial-render lines are kept (this fixes the 9B.6a
  harness defect that dropped them).

## 3. Steps and commits (HARD GATE: code + tests + report per commit)

- Step 9B.6a: code (UiHandlerClone), tests (`sync_reactive_e2e.rs`), docs
  (`KNOWN_LIMITATIONS.md`, `RUNTIME_API.md`), and this report, in **one commit**.
- The probe files (`probe_9b6a.rs` and the `zz_probe_*` test) were temporary and are
  removed. Nothing from them is committed.

## 4. Test matrix (9B.6a)

Active: 8 pass. Ignored: 1 (see §5). All run with `--test-threads=1`.

| Requirement | Test | Result |
|---|---|---|
| V-01 Toggle open/close/open, discarded event renders nothing | `v01_toggle_verbatim_end_to_end_through_ui_run` | pass |
| V-12 Card handler fires; expanded/collapsed tree; discarded event | `v12_card_verbatim_end_to_end_through_ui_run` | pass |
| V-13 Pager `next`/`next`/`prev`, `on_page` payload, `next` disabled on last page, discarded event | `v13_pager_verbatim_next_prev_end_to_end_through_ui_run` | pass |
| V-13 conditional branch and Fragment ordinal: count change 3→5 keeps page 2 | `v13_pager_page_count_change_keeps_row_branch_state` | pass |
| V-13 verbatim with count 0 is diagnosed as runaway | `v13_pager_verbatim_zero_count_runs_away_and_is_diagnosed` | pass (diagnosed) |
| V-13 guarded variant (test-only deviation) settles | `v13_pager_guarded_variant_settles_on_no_pages` | pass |
| Several same-frame writes → one render; consistent state | `v13_pager_two_writes_in_one_frame_render_once` | pass |
| Composed Host→Pager under a parent count change | `composed_pager_under_host_survives_parent_count_change` | pass (single shape) |
| Composed child state write re-renders the child | `composed_child_state_write_rerenders_child` | **ignored** (§5) |
| Counter e2e regression (9B.4) | `ui_run_e2e::counter_runs_reactively_end_to_end_under_asan_lsan` | pass |
| V-01 regression (9B.4 / schedule) | `schedule_execution` (2), `native_tests` (36) | pass |

Render counts (§11.6) are counted by a print in the root render closure, once per
`nx_ui_run` tick. Each count is one invocation for one stable component. The
interpretation is documented in `RUNTIME_API.md`.

## 5. Contract and semantics notes

- **Child components are not registered with the scheduler (defect, recorded).**
  Generated code registers only the root (`nx_ui_component_register` in `nx_ui_run`).
  When a child's state is written, the child is dirtied, but `nx_ui_schedule_execute`
  skips dirty entries with no live component record and does not clear their dirty
  flags. The frame loop then reports `runaway update loop; pending component ctx 4`.
  Composed re-render and clean-subtree zero-render guarantees (STATE_MODEL §§5.2,
  11.6) therefore cannot be claimed for composed trees. Fixing this is codegen work
  outside 9B.6a.
- **Borrowed child props point into the parent's render frame (unverified hazard).**
  A child's `borrow` prop, such as V-13 `page_count`, is emitted as a pointer into the
  parent render frame, and the child's update hook reads it later. The one composed
  shape tested settles, so this was not reproduced there. An earlier composed shape
  (different handler body and an extra state) also showed a runaway, but it was not
  kept, so its cause is not confirmed. No sanitizer run detects use-after-return
  here (gcc 12 has no `-fsanitize-address-use-after-return=always`, and no clang is
  present). The hazard is latent and unverified. It must be fixed or checked before
  composed borrowed props are relied on.
- **V-13 `on_page` payload is the 0-based index.** The verbatim source calls
  `on_page.call(page.get())` after updating `page`, and the label shows `page + 1`.
  The first `next` gives payload `1` and label `2`. The spec sample has no explicit
  payload values, so this follows the source. It is recorded so it is not mistaken for
  a codegen defect.
- **Guarded Pager is a documented deviation.** The test-only variant adds
  `page > 0 &&` to the update guard. The verbatim sample is tested as written. With
  count 0, the verbatim guard reschedules itself (`page >= page_count` is always true,
  and `set` always dirties, §3.2/§11.5), so the §5.3 runaway guard reports it. This
  is the intended diagnostic, and the test asserts it.
- **Harness `nx_ui_component_register` in one test.** `v13_pager_two_writes…` registers
  and renders the root manually to get a single tick with two handler calls before one
  schedule execution. The root render is the same generated code.
- **Handler clone is narrow.** Only `Handler` receivers under builtin `clone` lower to
  `UiHandlerClone`. Other receivers and the E0801 gates are unchanged.

## 6. What was NOT done

- **9B.6b** (async end-to-end consistency) is deferred to 9B.5b. 9B.5b is UNMET and
  not started. No `ui::__spawn` and no async codegen were added.
- **Clean-subtree zero renders and child-owned re-renders** are not tested for composed
  trees (blocked by §5).
- **Full composed render-count matrix** (Host + Tally + Pager, §11.6) is deferred until
  child registration is fixed.
- **Sanitizer for use-after-return** on the borrowed child prop (§5) is not available in
  this toolchain.
- **OQ-UI-20, OQ-UI-21** remain OPEN. No frozen-frontend change, no OQ resolution, no
  Core debt work, no 9B.1g.
- **Doctests** cannot run without rustdoc. The 28 doctest failures are unchanged.
- **Rust mirror** still has no spawn API (out of 9B.6a scope).

## 7. Handoff

**To 9B.5b (async state and async handlers), then 9B.6b (async end-to-end):**

1. 9B.6a leaves the V-01, V-12, and V-13 synchronous end-to-end tests in place. The
   9B.6b async tests should build on `nx_ui_run` the same way.
2. Fix child registration in codegen before any composed render-count or
   clean-subtree claim. The ignored test `composed_child_state_write_rerenders_child` is
   the gate. Remove the `#[ignore]` when it passes.
3. Resolve the borrowed-child-prop lifetime. Either copy child props per instance or add
   a lifetime check, then add a sanitizer test that can detect use-after-return
   (clang with `-fsanitize-address-use-after-return=always`, or an equivalent
   heap-allocated probe).
4. The V-13 payload convention (0-based index) is the source's behavior. Keep it unless
   the spec changes.
5. Do not reintroduce the probe harness or the `frames()` skip of pre-`FRAME 0` output.
6. Toolchain: `/tmp` is not persisted. Re-provision from the PyPI wheels as before.
7. Baseline for the next step: non-doc **774 / 0 / 1 ignored, 71 binaries**
   (`/tmp/s/final6a.log`, not persisted). Doctests still fail for lack of rustdoc.

## 8. Honest assessment

9B.6a delivers what it can verify: the three spec samples as root components, the
Handler clone fix that unblocks V-13 emission, and coalescing and regression tests, all
passing under ASan+LSan. It does not deliver composition. The ignored child test is a
real defect in codegen, not a test problem, and the composed borrowed-prop lifetime is
an unverified hazard. Several 9B.6a items remain partial: §11.6 counts for composed
trees, clean-subtree zero renders, and the async half. Calling 9B.6 "complete" would be
inaccurate. The status is **9B.6 partial; 9B.6b deferred to 9B.5b**.
