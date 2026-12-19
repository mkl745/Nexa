# Phase 09 9B.5b Report — Async fn lowering and `ui::__spawn` emission

## 0. Status

**Complete for the approved subset.** `ui::spawn` in a component body now emits
`nx_ui_spawn`. `async fn` with `.await` is lowered to a poll/drop pair. The
Nexa-source async state sample compiles past E0801 and runs loading→ready,
loading→error (with error rendering and a retry), and cancellation on unmount,
all under ASan+LSan. Async handlers (`Handler::new_async`) and async blocks are
still E0801, as the approved scope requires (`nxr-async` runtime/profile
limitation). OQ-UI-20 and OQ-UI-21 stay OPEN. 9B.6b is not started.

Branch `arena/ff995e4a-nexa`. Base `742196b` (9B.6a-pin). The 9B.5b work is one
commit on top of the base. The commit is pushed to the same branch.

## 1. Pre-conditions and baseline

- Base HEAD `742196b` matched `origin/arena/ff995e4a-nexa` before any edit. The
  working tree held only the 9B.5b files.
- Baseline (pre-condition, from the earlier session): `cargo test --workspace
  --offline --no-fail-fast` → **787 passed, 0 failed, 0 ignored, 72 test
  binaries**. The exit code is 101 because of the 28 doctest targets that
  cannot run without `rustdoc` (the known environment gap, KNOWN_LIMITATIONS
  "Doctest gap"). That gap is unchanged.
- Toolchain: `cargo 1.97.0` at `/tmp/arena-rust-installed/prefix/prefix/bin`.

## 2. Decisions

These follow the approved decisions in the task. No semantic question was raised,
so no BLOCKED stop was needed.

1. **HIR exception (narrow, frozen-stage).** Inside a component body, a resolved
   `ui::spawn(f)` lowers to `ui::__spawn(__ctx, f)`. `__ctx` is referenced, so
   the existing `collect_captures` captures it into the enclosing hook closure.
   Only this call is rewritten. The HIR change is `ui_component_ctx` (set in
   `lower_component`, cleared after it) and a branch in `lower_call`. Sema and
   the parser are unchanged. The exception is recorded in ADR-0022 §1.
2. **Async fn lowering shape.** One poll and one drop per async fn. The
   environment struct holds `state`, the MIR locals, copied value parameters,
   and one await slot per await point. Per-local drop flags let the cancel path
   drop only initialized locals. The concrete shape is in RUNTIME_API "Async fn
   lowering and `ui::__spawn` emission" and ADR-0022 §2.
3. **Spawn.** `ui::__spawn` → `nx_ui_spawn(ctx, f.poll, f.drop, f.frame,
   f.size); nx_free(f.frame);`. The runtime copies the frame bytes, so the
   original heap frame is freed without a drop.
4. **Unlowerable parameters.** A non-Copy or mutable `borrow` parameter of an
   async fn is rejected in codegen with `E0920`, the module's documented
   "unlowerable construct" code. Its caller-owned storage cannot outlive the
   frame.
5. **Async handlers and OQ-UI-7.** `Handler::new_async` needs `nxr-async`. That is
   a runtime/profile limitation, not a 9B.5b blocker, and it is documented in
   KNOWN_LIMITATIONS. The instance-scope lifetime that OQ-UI-7 specifies is
   implemented through `ui::spawn` in hooks: a task is spawned on the instance
   scope, cancelled on unmount, and drained before its slots drop.
6. **`await` on a cancelled future.** Not a live question for this subset. A
   future has no task handle, and a cancelled parent returns READY before it
   polls a child (`if (cancelled) return NX_UI_TASK_READY;`). So an await of a
   cancelled child is not reachable. Recorded in ADR-0022 Consequences.

## 3. Code changes

| File | Change |
|---|---|
| `compiler/nexa-hir/src/lower.rs` | HIR exception only: `ui_component_ctx`; `ui::spawn` → `ui::__spawn(__ctx, f)` in component bodies. |
| `compiler/nexa-mir/src/ir.rs` | Additive: `AsyncFrameInfo.future_ty`, `drop_flags`; `RuntimeOp::UiSpawn`; `Future` is drop-bearing in `needs_drop`. |
| `compiler/nexa-mir/src/lower.rs` | Fills the new frame fields; `ui::__spawn` arm in `lower_builtin_fn`. |
| `compiler/nexa-mir/src/opt.rs` | DCE keeps every local alive in an async fn (the C cancel path reads them). |
| `compiler/nexa-codegen-c/src/emit.rs` | Async gate (`async_supported = provides_ui()`); Future C type `{ poll, drop, frame, out, size }`; `emit_async_fn` (poll, drop, constructor); `UiSpawn` emission; async parameter copy into `_vN` with `_lN` re-pointed per poll; non-Copy/mutable borrow parameter rejection (E0920); `State<T>` handle receivers of the `UiState*` runtime ops read through the borrow (a pre-existing bug for sync helpers, found while probing). |
| `compiler/nexa-codegen-c/tests/async_e2e.rs` | New: 10 tests (§5). |
| `docs/decisions/ADR-0022-…md`, `docs/decisions/README.md` | New ADR and index row. |
| `docs/release/KNOWN_LIMITATIONS.md` | 9B.5 limits corrected; new 9B.5b section. |
| `docs/runtime/RUNTIME_API.md` | 9B.5 spawn text corrected; new "Async fn lowering" subsection. |
| `reports/PHASE_09_9B5B_REPORT.md` | This report. |

The temporary probe `zz_probe.rs` was removed before the commit.

## 4. E0801 sites

`check_supported` in `emit.rs` has four E0801 sites:

| Site | Before | After |
|---|---|---|
| (a) module `ui` not provided by the profile | E0801 | unchanged |
| (b) `f.is_async` | always E0801 | E0801 only when the profile does not provide `ui` (Core) |
| (c) `TerminatorKind::Suspend` | always E0801 | E0801 only when the profile does not provide `ui` (Core) |
| (d) `RuntimeOp::UnsupportedProfile` (for example `Handler::new_async`) | E0801 | unchanged |

Test expectations in `native_tests.rs`:

- L664 (async under `nxr-core`): kept, still passes. This is the required Core
  rejection.
- L704 and L899 (UI in the Core profile): these are sites (a) and (d), not async.
  They remain correct and still pass, so no expectation needed replacing.

The message text "Phase 05 (`nxr-core` only)" is hardcoded in the E0801 text and
is not changed here.

## 5. Tests

**Before:** 787 passed, 0 failed, 0 ignored, 72 binaries (baseline, §1).
**After:** 797 passed, 0 failed, 0 ignored, 73 binaries (`/tmp/s/9b5b_final.log`).
The +10 is the new `async_e2e` binary. The exit code is 101 from the same
rustdoc doctest gap as the baseline.

All active `sync_reactive_e2e` tests (20, including V-01, V-12, V-13) and all
other existing test binaries are unchanged and pass.

New `compiler/nexa-codegen-c/tests/async_e2e.rs` (all 10 pass; e2e tests run the
generated C under `-fsanitize=address,leak` with `-Werror`, and the sanitizer
was confirmed to work in this sandbox):

| Test | Proves |
|---|---|
| `async_card_source_compiles_past_e0801_and_emits_frame_protocol` | Async sample passes E0801; emits `__poll(void *env, bool cancelled)`, `__drop`, `nx_afr_`, `sus_0:`; exactly two `nx_ui_spawn(` call sites (mount and retry); copied parameter is copied and re-pointed (`fr->_v1 = *_l1`, `fr->_l1 = &fr->_v1`). |
| `async_card_loading_to_ready_end_to_end_under_asan_lsan` | Loading → Ready; a no-op frame leaves the tree unchanged. |
| `async_card_loading_to_error_renders_failed_branch_with_retry` | Loading → Failed; the error renders, and the Retry button is shown only in the Failed branch. |
| `async_retry_handler_spawns_task_that_completes_and_rerenders` | A synchronous click handler spawns a task that completes and re-renders (Failed → Ready). |
| `async_owned_argument_is_dropped_on_normal_completion` | An owned (`take`) `String` argument moved into the frame; normal completion; no leak under LSan. |
| `async_unmount_cancels_unstarted_task_and_drops_owned_argument` | Unmount before the first poll: the task is cancelled, its owned `String` is freed by the frame drop, no "Ready" is written. |
| `suspended_frame_cancel_drops_awaited_child_once_under_asan_lsan` | C-level: a frame at state 1 with a pending child returns PENDING; a cancelled poll returns READY without polling the child; the child is dropped exactly once. |
| `async_fn_with_non_copy_borrow_parameter_is_rejected` | Non-Copy borrow parameter of an async fn → codegen error. |
| `async_handler_stays_e0801_documented_limitation` | `Handler::new_async` remains E0801 (`nxr-async`). |
| `sync_state_handle_parameter_compiles_under_werror_and_runs` | Pre-existing `State<T>` helper bug: receiver read through the borrow; compiles under `-Werror` and runs. |

Mapping to the required minimum (Rule 6):

- Compile past E0801 with loading→ready and loading→error: tests 1–3.
- Cancellation on unmount, no leak or use-after-free, slots cleaned: tests 6 and 7
  (the e2e test covers an unstarted task; the C-level test covers a suspended one).
- Async handler invoked, completes, writes state, re-renders: test 4 (spawned
  from a synchronous handler). A real `Handler::new_async` is out of scope.
- `ui::__spawn` emission verified in generated C: test 1 (`nx_ui_spawn(` count).
- Regression: 797 with no failures.

## 6. Remaining gaps

- **Async handlers (`Handler::new_async`) and async blocks** are E0801. They need
  the `nxr-async` profile. Their OQ-UI-7 lifetime is therefore only implemented
  through `ui::spawn` in hooks.
- **End-to-end suspended cancel** is not available. No Nexa-source await can
  pend, so the suspended-cancel path is verified at the C level with a
  hand-built pending child (test 7). An end-to-end version needs a Nexa-level
  pending future.
- **`Future<T>` cannot be named in source** (sema E0101), so an async fn cannot
  be stored in a typed parameter or field.
- **Non-Copy or mutable `borrow` parameters of an async fn** are E0920. The
  sema-level fix belongs with a future phase.
- **Node-holding `take` pin walk** (documented limitation from 9B.6a-pin) is
  not changed.
- **Code duplication.** `emit_async_fn` repeats the block-emission loop of
  `emit_fn_def`. There is no behaviour difference. Consolidating them is cleanup.
- **Rust mirror** (`runtime/nexa-ui/src/lib.rs`) still has no spawn API.
- **Doctest gap** (rustdoc missing) remains, and the workspace exit is still 101.

## 7. Handoff

- 9B.6b is not started.
- The next step must not change the frozen stages. The HIR exception is limited
  to `ui::spawn` in component bodies (ADR-0022 §1).
- `Handler::new_async` needs `nxr-async` (or an equivalent profile decision)
  before async handlers can be lowered. OQ-UI-7's handler route depends on it.
- OQ-UI-20 (first-class async state) and OQ-UI-21 (`ui::run` contract) stay OPEN.
