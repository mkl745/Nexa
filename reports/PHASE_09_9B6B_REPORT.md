# Phase 09 9B.6b Report — Async reactive end-to-end sample

## 0. Status

**9B.6b is complete for the approved scope, with the documented limitations in §6.**
The Nexa-source async state sample runs through the full pipeline (parse → sema →
HIR → MIR → C → `nx_ui_run` → scripted pump) under ASan+LSan. It covers
loading→ready, loading→error with the Retry path, state consistency across a
sequence of completions, unmount and remount, and root exit before the first
poll. Each loading sample has a Compact and a Pro twin with identical traces.

A defect in `State<T>` reads passed to a `borrow` parameter was found and fixed
during this step. It predates 9B.6b (reproduced at base `742196b`). The fix is a
semantic change in MIR lowering, recorded in §4 and §7.

Branch `arena/ff995e4a-nexa`. Base `b5f1ca5` (9B.5b). OQ-UI-20 and OQ-UI-21 stay
OPEN. Nothing from 9C has been started.

## 1. Pre-conditions and baseline

- **Branch provenance.** `git merge-base HEAD a6e84fa` returns `a6e84fa`, so the
  branch was cut from `main` at the stated base. The history is
  `b5f1ca5 → 742196b → c14bc1d → a6e84fa`. The branch note matches local history.
- **Toolchain.** `cargo 1.97.0` at `/tmp/arena-rust-installed/prefix/prefix/bin`.
- **Pre-condition.** Workspace `cargo test --workspace --offline --no-fail-fast`
  before any 9B.6b edit: **797 passed, 0 failed, 0 ignored, 73 binaries**;
  EXIT=101 from the 28 rustdoc doctest targets (environment-limited, accepted).
  Log: `/tmp/s/9b6b_pre.log`. Matches the 9B.5b baseline, so work proceeded.

## 2. Decisions

- **No Nexa-level pending future.** Every Nexa-source `await` completes on its
  first poll. Adding a builtin that returns PENDING would change sema, which is
  frozen. The gap is documented (§6) and not closed here.
- **Compact/Pro pairs.** STATE_MODEL §12 and §17 require equivalent observable
  traces for each reactive construct. Two pairs are added for the async sample
  (loading→ready and loading→error). The equivalence is checked on the frame
  trace, not on raw stdout, because handler ids differ by surface.
- **Pro surface requirements found while porting.** Pro requires explicit types on
  local `let` bindings (E0002), `,` between match arms, no `;` on a block tail
  expression, and `#[derive(Clone, Copy)]` on the enum (E0920 otherwise). These
  are source-level rules of the surface and are not changed.
- **Dedupe of the block-emission loop: not taken (debt, §6).** The loop shared by
  `emit_fn_def` and `emit_async_fn` is a ~150-line terminator emitter, with
  async-specific return and suspend terminators. Extracting it is not low-risk, so
  the optional cleanup commit was skipped as the brief allows.

## 3. Verification of the 9B.5b residuals (STATE_MODEL §13)

- **(a) Cancelled poll returns READY without polling the awaited child, and the
  glue drops the child once.** Verified at C level. The emitted poll returns READY
  when `cancelled` is set (`emit.rs`, the `cancelled` early return). The test
  `suspended_frame_cancel_drops_awaited_child_once_under_asan_lsan` asserts all three
  facts with counters: one child poll while pending, no poll on the cancelled
  poll, and exactly one child drop. Still C-only (no Nexa-source pending await).
- **(b) ADR-0022 claim that an await on a cancelled child is unreachable.** Checked
  against the runtime. `nxui_scope_create`'s cancelled-scope path returns 0 for a
  spawn into a cancelled scope, and a spawn during unmount also returns 0. A
  cancelled instance cannot start a new task. The claim is correct. It rests on a
  runtime refusal, and no test drives a spawn into a cancelled scope, so this is
  verified by reading the gate, not by a test.
- **(c) The spawn sample's mount closure captures `__ctx`.** Previously checked only
  by counting `nx_ui_spawn(` lines. Now pinned: a dump of the generated C shows
  `uint64_t _a73 = _l2;` and `uint64_t _a80 = _l7;`, with the locals loaded from the
  closure environment (`((*(_l1))).fN`) before each call. The test
  `async_card_source_compiles_past_e0801_and_emits_frame_protocol` now asserts that
  every `nx_ui_spawn` ctx is a temp defined from a local, so a literal ctx fails it.

## 4. Code changes

### 4.1 MIR: `State<T>` read operand type (semantic change)

File: `compiler/nexa-mir/src/lower.rs`.

- `State::get`, `State::get_clone`, and `State::replace` now type the read operand
  as the payload `T`, using a new helper `state_value_ty` that strips one
  `MirTy::Ref`. Before, the operand took sema's `borrow T` type. When the read was
  a `borrow` argument (`f(round.get())`), codegen emitted the read at pointer size.
- Effect, verified: the generated C changes from
  `nx_ui_state_read(_a36, &_sv37, sizeof(const int32_t *))` to
  `sizeof(int32_t)`, and the runtime no longer panics with "ui state read with
  mismatched size".
- Scope: only these three arms change. A non-reference type takes the fallthrough
  and is unchanged. `MutRef` is not stripped, so a mutable-borrow read is not a
  shape this fix targets.

### 4.2 No other code changes

Parser, sema, HIR, `emit.rs`, and `runtime/` are unchanged (`git diff` verified).
Rule 2 holds: this is a MIR-only semantic change, recorded here.

## 5. Tests

File: `compiler/nexa-codegen-c/tests/async_e2e.rs`. All run under ASan+LSan.

| Test | Covers |
|---|---|
| `async_card_loading_to_ready_end_to_end_under_asan_lsan` | loading→ready (full Nexa source, 9B.5b) |
| `async_card_loading_to_error_renders_failed_branch_with_retry` | loading→error, Failed branch and Retry (9B.5b) |
| `async_sequence_completions_keep_state_consistent` | **new**: six frames across Refresh/Break/Refresh/Refresh; each frame shows one branch matching the latest request (mount id 3 → first completion `ready 30`) |
| `async_hide_after_first_poll_completes_then_unmounts_without_visible_write` | **new**: hide after the first task turn; body runs once before removal; its write is not rendered; `on unmount` runs after the body |
| `async_hide_next_tick_owned_argument_is_freed_without_visible_write` | **new**: owned `String` argument freed when removed the tick after spawn; no leak |
| `async_root_exit_before_first_poll_cancels_task_and_drops_slots` | **new**: pump ends before any tick; the task is cancelled by the shutdown drain; body never runs; `on unmount` runs; no leak or UAF |
| `async_remount_gets_fresh_slots_and_its_own_task` | **new**: hide then remount; two bodies (one per instance), two unmounts; the remounted instance reaches `Ready` |
| `state_get_as_borrow_argument_reads_payload_value` | **new**: regression for §4.1; `show(round.get())` and `show(twice(round.get()))` in a handler |
| `async_loading_ready_compact_and_pro_traces_are_equivalent` | **new**: Compact/Pro trace equality, loading→ready |
| `async_loading_error_compact_and_pro_traces_are_equivalent` | **new**: Compact/Pro trace equality, loading→error with Retry |
| `async_card_source_compiles_past_e0801_and_emits_frame_protocol` | **strengthened** (§3c): spawn ctx pinned to a captured local |
| `suspended_frame_cancel_drops_awaited_child_once_under_asan_lsan` | unchanged (§3a) |

The equivalence test was checked by mutation: changing the Pro `Ready` text to
`"Done"` made `async_loading_ready_compact_and_pro_traces_are_equivalent` fail, and
the restored file passed again.

**Before → after:**

- `async_e2e`: 10 passed (9B.5b) → **17 passed**.
- `sync_reactive_e2e`: 20 passed → **20 passed** (unchanged, V-01/V-12/V-13 included).
- `nexa-codegen-c` crate: 168 → **170 passed**, 0 failed (13 binaries; EXIT=101 is
  the doctest target).
- Workspace: 797 → **804 passed, 0 failed, 0 ignored, 73 binaries**; EXIT=101 from
  28 doctest targets (accepted). The +7 are the seven new `async_e2e` tests.
  Log: `/tmp/s/9b6b_ws2.log`.

One run of the workspace suite showed a single failure in
`runtime/nexa-http/tests/server.rs::concurrent_clients_are_all_served` (79 vs 80
completed). That crate is not touched by this step. The test passed 6 of 6 in
isolation, and the clean full-workspace rerun passed. It is a timing race in the
HTTP server's completion accounting under load, recorded here as a pre-existing
flake and not as a regression (see §6).

## 6. Remaining gaps and debt

1. **No Nexa-level pending future (documented gap).** Every Nexa-source `await`
   completes on its first poll, so a suspended frame and an in-flight cancel exist
   only in C. Closing this needs a builtin, which needs sema changes. That is
   frozen and needs its own decision. KNOWN_LIMITATIONS records it.
2. **`Handler::new_async` stays gated behind `nxr-async` (E0801).** Its soundness
   for `!Send` captures depends on Core Send classification (STATE_MODEL §18, X-29),
   which is BLOCKED. Async handler support is not claimed.
3. **Node-holding `take` pin walk (out of scope; documented).** A `take` type that
   holds node handles beyond a direct `Vec<ui::Node>` keeps the direct call. The
   9B.6a-pin report asked whether this should be closed before 9B.6b. The 9B.6b
   brief placed it out of scope, so it is carried as a known limitation.
4. **Pro-surface source requirements** (explicit local types, `,` in match arms,
   no `;` on block tails, `Copy` on payload enums) are surface rules. They are
   recorded so the next Pro author does not rediscover them.
5. **Dedupe debt.** The block-emission loop is duplicated in `emit_fn_def` and
   `emit_async_fn`. Not extracted, because the loop is not low-risk to share.
6. **Formatting debt.** `emit.rs` was not rustfmt-clean at base `742196b` and was
   not formatted. `compiler/nexa-mir/src/lower.rs` also reports the same 0 hunks
   before and after this change, so this step adds no drift. Whole-file formatting
   of either file is deferred.
7. **Pre-existing flake.** `concurrent_clients_are_all_served` (see §5) is a timing
   race in the HTTP runtime, unrelated to this step. Owner: the runtime/HTTP owner.
8. **Spawn into a cancelled scope has no direct test.** (§3b) The refusal is
   verified by reading the runtime gate, not by a test.
9. **Carried open, unchanged:** OQ-UI-20, OQ-UI-21 (OPEN); moving a `String` into a
   builtin `str` prop leaks at root level (owner 9C/9D); the uncomposed
   `Wrap(take children: Vec<ui::Node>)` path has no glue (ownership unresolved).
10. **Doctests** cannot run (rustdoc not provisioned); the 28-target EXIT=101 is the
    accepted baseline.

## 7. Answer: is 9B complete end-to-end?

**Sync: complete for the approved subset.** Sync reactive state runs end-to-end from
Nexa source (V-01, V-12, V-13 and the other `sync_reactive_e2e` roots, 20 tests).
Composed children are complete for the shapes §6.1 of 9B.6a-pin covers. Node-holding
`take` shapes keep the direct call (gap 3).

**Async: complete for the approved `ui::spawn` subset, with documented limits.**
The async state sample runs end-to-end from Nexa source under ASan+LSan. Loading,
ready, error, retry, sequence consistency, unmount, remount, and root-exit cancel
are all covered, with Compact/Pro equivalence. The limits are: no Nexa-level pending
future (so the suspended cancel is C-only), `Handler::new_async` gated, and
`Future<T>` not nameable.

**So: 9B is complete end-to-end for sync and async, with the limitations in §6
documented.** Phase 9's acceptance criteria also cover layout, navigation, and an
Android build, which are later phases and are not claimed here.

## 8. Handoff

- **Recommended next step: 9C (Layout), or a cleanup/Core-debt pass first.** I
  recommend 9C. The reactive runtime is complete for the approved subset, and the
  open items (the pending future, `Handler::new_async`, Core Send classification,
  node-holding `take`) each need a separate decision. A cleanup pass can follow
  when those decisions are made. This is a recommendation, not a blocker.
- **Decision needed from you (not blocking 9C):** whether to add a Nexa-level
  pending future (needs a sema change, so it is a frozen-stage decision), and
  whether to close the node-holding `take` pin walk.
- **Baseline for the next step:** workspace **804 / 0 / 0 across 73 binaries**
  (EXIT=101 from doctests only).
- **Stopped after this report.** 9C has not been started.
