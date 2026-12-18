# Nexa Phase 09 9B.1a Report — State::replace (Copy-only)

## 1. Executive Summary

`State::replace` is implemented for Copy payloads, end to end and in one
session:

- Step 0 confirmed frozen sema already registers `State::replace` with the
  contract signature `(borrow self, take value: T) -> T` and **no** `T: Copy`
  bound (`compiler/nexa-sema/src/builtins.rs:1882–1890`, `bounds: Vec::new()`
  via the `method!` macro). No sema, parser or HIR change was needed.
- A new MIR runtime op `RuntimeOp::UiStateReplace` (args `[state, value]`,
  destination = the previous `T`) is emitted by a lowering arm next to
  `State::get`/`State::set`.
- C codegen emits an inline read-then-write over the existing size-checked
  `nx_ui_state_read` / `nx_ui_state_write` ABI. No new C symbol was added
  (approach (a)) because that matches the direct-call style of
  `UiStateGet`/`UiStateSet`; the previous value is copied into a distinct C
  temporary before the store, so the expression result is an independent value
  copy.
- Because frozen sema has no `Copy` bound, the Copy-only scope is enforced at
  emission: a non-`Copy` payload is rejected with `E0920` instead of being
  lowered to a bytewise swap that would alias ownership. No new diagnostic
  code was introduced.
- Three new tests (emission shape, Copy-type end-to-end, non-Copy rejection)
  plus an extension of the existing C ABI driver. 595 → **598 passed / 0
  failed**; the V-01 end-to-end dump is byte-identical.

`State::update` and `State::with` were not touched (they need capability B2 /
9B.1b), non-`Copy` payloads were not implemented (9B.1c), and no OQ was
resolved. OQ-UI-18 stays OPEN (Option C).

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

Documented limitations:

1. `T: Copy` only. Sema accepts `replace` for any `T`; codegen rejects
   non-`Copy` payloads (`E0920`). Full-version `replace`/`set` for non-`Copy`
   `T` need typed ownership plus drop/clone glue (9B.1c).
2. No invalidation/dirty marking is emitted. `STATE_MODEL.md` §3.2 requires
   `replace` to mark the owning instance dirty, but there is no dirty-tracking
   ABI yet (that is 9B.3); `set` has the same gap today, so `replace` is
   consistent with the currently shipped `set` behavior and no worse.
3. Pre-existing (not introduced here): `get`/`set` still have no `Copy` guard
   in codegen, so a `State<String>` + `get()` still emits a bytewise read.
   `replace` is guarded, so this session adds no new unsound path.

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- Provisioned from PyPI wheels (`arena-rust-toolchain[all]==1.97.0`, data
  parts 1–3) into `/tmp/arena-rust-installed` with `CARGO_HOME=/tmp/cargo-home`;
  the package installer was not used (missing data part 4).
- `cargo build --offline -p nexa`: **passed**
- `cargo test --workspace --lib --tests --offline`: **598 passed / 0 failed**
  (baseline before this session: 595 / 0)
- Prior state verified (595/0, diagnostic, `STATE_MODEL.md`, `nxr_ui.c`):
  **yes** — all four checks ran before any code change.

Note: `cargo test -p nexa-ui` also runs doc-tests, which need `rustdoc`; the
minimal wheel toolchain has no `rustdoc`, so only the prescribed
`--workspace --lib --tests` invocation is meaningful here. It is green.

## 4. Step 0 — Sema Recognition Check

- Does sema recognize `State::replace` as a valid method? **yes**
  - `compiler/nexa-sema/src/builtins.rs:1881–1890`, in the
    `// UI State<T> API (docs/ui/UI_LANGUAGE.md §6.2)` block that also registers
    `get`, `get_clone`, `with`, `set`, `update`.
- Signature check (`method!(named("State"), "replace", …)`):
  - Receiver: `ParamMode::Borrow` on `ui::State<T>` → **borrow self** ✔
  - Argument: `[(ParamMode::Take, t_ty)]` → **`take value: T` (owned)** ✔
  - Return: `t_ty` → **`T`** ✔
  - Generic parameters: `[t]` (only `T`), matching STATE_MODEL §3.1.
- Bounds check:
  - Does sema require `T: Copy` for replace? **no** — the `method!` macro
    (`builtins.rs:1417–1433`) always sets `bounds: Vec::new()`, and no bound is
    attached to `T` for any `State<T>` method.
  - Does sema allow replace for any `T`? **yes** — `replace` type-checks for any
    owned `T`. The Copy-only scope is therefore an implementation constraint,
    documented and (for `replace`) enforced at codegen.
- Additional observation: `get` and `get_clone` have identical treatment (no
  bounds), i.e. frozen sema does not distinguish `T: Copy` from `T: Clone`.
  Recorded as a limitation, not patched (sema is frozen).
- Compile-level confirmation: `nexa check` on a component using
  `replace` on `I32`, `Bool` and `F32` returns `check passed`, and the same
  component builds to an object in the `server` runtime profile.
- If NO (sema does not recognize): n/a — not blocked.
- Commit hash: n/a (verification only).

## 5. Step 1 — MIR RuntimeOp

- New variant: `RuntimeOp::UiStateReplace` (unit variant),
  `compiler/nexa-mir/src/ir.rs:865–870`:
  - args: `[state, value]` — state handle operand, then the new owned `T`
  - destination: the previous `T`
  - documented as Copy-only for 9B.1a with non-Copy deferred to 9B.1c.
- Lowering arm location: `compiler/nexa-mir/src/lower.rs:4302–4309`, inside
  `lower_builtin_method`, directly after the `("State", "set")` arm:
  `("State", "replace")` pushes the receiver and `lower_ui_args(args)` and calls
  `emit_rt_call(RuntimeOp::UiStateReplace, ops, ret_ty, span)` where `ret_ty` is
  the old `T` (the HIR expression type).
- Type invariants:
  - Frozen sema unifies the argument type, the receiver's `T`, and the call's
    result type, so all three are the same `MirTyId` after monomorphization.
  - `lower_ui_operand` materializes each argument into a temporary, so the value
    operand is always a plain place — no aliasing of the state handle.
  - Emission additionally asserts the Copy property of the destination type
    (Step 2), which is exactly the property that makes read-then-write sound.
- Verification pass updated: **no** — `compiler/nexa-mir/src/verify.rs` has no
  per-`RuntimeOp` arms at all (it verifies functions/blocks/places/terminators
  generically); `UiStateGet`/`UiStateSet` have no arms there either, so
  `UiStateReplace` needs none to stay consistent. Nothing silently loses checks.
- Commit hash: `666d69a` — `feat(mir): add UiStateReplace RuntimeOp and lowering
  arm`. This commit also carries a temporary `E0920` stub arm in codegen so the
  exhaustive `RuntimeOp` match keeps building; Step 2 replaces it.

## 6. Step 2 — Codegen

- Approach chosen: **(a) inline read-then-write**. Rationale: `UiStateGet` and
  `UiStateSet` emit direct calls to the ABI rather than composite runtime
  helpers, so a composite entry point would have been the only such op in the
  runtime. No C ABI change, no header surface growth.
- Emitted C shape (one statement block per `replace`):

  ```c
  { T _srN = (T){0};
    nx_ui_state_read(st, &_srN, sizeof(T));
    nx_ui_state_write(st, &(v), sizeof(T));
    dst = _srN; }
  ```

  The read happens before the write, so `_srN` holds an independent copy of the
  previous value and `dst` is a value copy (safe for `Copy`). For non-`Copy`
  this ordering would still be unsound (two owners of one payload) — which is
  why the guard below exists and why the case is deferred to 9B.1c.
- Codegen emission location: `compiler/nexa-codegen-c/src/emit.rs:1710–1746`,
  `RuntimeOp::UiStateReplace` arm in the runtime-op match.
- Copy-only constraint noted and **enforced**: `self.types().is_copy(dest_ty)`
  must hold, else `E0920` ("State::replace is only supported for Copy payloads
  (non-Copy payloads are deferred to 9B.1c)"). Uses the existing `E_CODEGEN`
  code — no new diagnostic code.
- C ABI: unchanged. `runtime/nexa-ui/nxr_ui.h` gained a comment only; the
  runtime `.c` was not modified.
- Commit hashes:
  - `598f26d` — `feat(codegen-c): emit State::replace for Copy types`
  - `8af68fa` — `feat(codegen-c): reject non-Copy State::replace payloads`
    (guard + negative test + doc note)

## 7. Step 3 — Tests

New tests (all in `compiler/nexa-codegen-c/tests/native_tests.rs`):

| Test | Covers | Result |
| --- | --- | --- |
| `state_replace_emits_read_then_write_for_copy_types` | emission shape: ≥4 state reads, `_sr` temporary, ≥4 adjacent read-then-write pairs (I32, I32 chained, Bool, F32) | ok |
| `state_replace_copy_types_end_to_end_dumps_tree` | parse→sema→HIR→MIR→C→object→harness→cc→run; `set(10)` then chained `replace(20)`/`replace(30)` returns 10 then 20 with `get()==30`; `Bool` and `F32` replace; exact tree dump | ok |
| `state_replace_non_copy_payload_rejected_at_codegen` | `State<String>::replace` is rejected with `E0920` and no artifact is produced | ok |

Coverage against the session's test list:

- A. Basic replace behavior (Copy types): I32, Bool, F32 — 3 cases in the e2e
  test (passed).
- B. Chained operations: `set(10); replace(20); replace(30)` → returns 10,
  then 20; final `get()` is 30 (passed).
- C. Interaction with get/set: the same test seeds via `set` and reads via
  `get`; the pre-existing V-01 `set`/`get` path is unchanged and its dump is
  byte-identical (passed).
- D. Return value correctness: the e2e component only embeds its marker
  `Text` nodes when the returned values match; the C ABI driver additionally
  mutates the returned `old` variable and re-reads the slot to prove it does not
  alias slot storage (passed).
- E. C ABI test: approach (a) added no ABI function, so the existing
  `runtime/nexa-ui/tests/test_nxr_ui.c` driver was extended to verify the exact
  emitted composition (read-into-temporary, then write) for `i32` including the
  chained case, value independence of the returned copy, and one `float` slot
  to show width independence. `cargo test -p nexa-ui --test c_abi_smoke`
  passes. (Test count unchanged — the driver is asserted by the existing
  `c_abi_builtins_build_and_dump_tree` test.)
- F. End-to-end: `state_replace_copy_types_end_to_end_dumps_tree` (a minimal
  component whose view is conditioned on `replace` results). V-01 was left
  untouched: its `Toggle` writes `open.set(!open.get())`, whose value depends on
  a read of the same slot; rewriting it with `replace` would drop that read and
  change the canonical V-01 dump, which the phase requires to stay identical.
- G. Regression: all 595 pre-existing tests pass; V-01 end-to-end passes
  unchanged. Verified twice — after the emission commit and after the guard
  commit.

Totals:

- Total new tests: **3**
- Total workspace (`--lib --tests`): **595 → 598 passed / 0 failed**

## 8. Step 4 — Documentation

- `docs/runtime/RUNTIME_API.md` updated: **yes** — new
  "UI state ABI (`runtime/nexa-ui/nxr_ui.h`)" subsection under the C runtime
  contract: the four state operations and the ABI each uses, `replace` as
  read-then-write with no new entry point, the size-mismatch panic, and the
  Copy-only scope with the `E0920` guard.
- `runtime/nexa-ui/nxr_ui.h` updated: **yes** — comment only, next to the
  read/write declarations, stating that `replace` is a generated read-then-write
  and where the contract lives. ABI unchanged.
- `docs/ui/STATE_MODEL.md` §3.3 updated: **yes** — an implementation-status
  paragraph (status only; no semantics changed).
- Copy-only scope documented: **yes** (all three places, plus this report).
- Commit hash: `1a437c0` (`docs(runtime): document State::replace (Copy-only)`)
  and the `RUNTIME_API.md` amendment inside `8af68fa`.

## 9. Spec Corrections Made

- `docs/ui/STATE_MODEL.md` §3.3, implementation-status paragraph: the previous
  text ("`with/update/get_clone/replace` are not implemented in generated C")
  is now stale for Copy `T`. Replaced with the precise current status: Copy-only
  `replace` is implemented via read-then-write; non-`Copy` `replace`/`set`,
  `get_clone`, `with` and `update` remain unimplemented. This is a status
  correction, not a semantics change — §3.1/§3.2 were not edited and no OQ was
  resolved.
- No other spec text was changed. §3.1's "requires neither `Clone` nor `Copy`
  nor `Eq`" for the *full* version was left intact; the Copy-only scope is
  stated as an implementation status/limitation, not as a changed contract.

## 10. Commits Created

| Hash | Message | Files changed |
| --- | --- | --- |
| `666d69a` | feat(mir): add UiStateReplace RuntimeOp and lowering arm | `compiler/nexa-mir/src/ir.rs`, `compiler/nexa-mir/src/lower.rs`, `compiler/nexa-codegen-c/src/emit.rs` (stub arm) |
| `598f26d` | feat(codegen-c): emit State::replace for Copy types | `compiler/nexa-codegen-c/src/emit.rs` |
| `e7f78cb` | test(9b1a): cover Copy-type State::replace | `compiler/nexa-codegen-c/tests/native_tests.rs`, `runtime/nexa-ui/tests/test_nxr_ui.c` |
| `1a437c0` | docs(runtime): document State::replace (Copy-only) | `docs/runtime/RUNTIME_API.md`, `docs/ui/STATE_MODEL.md`, `runtime/nexa-ui/nxr_ui.h` |
| `8af68fa` | feat(codegen-c): reject non-Copy State::replace payloads | `compiler/nexa-codegen-c/src/emit.rs`, `compiler/nexa-codegen-c/tests/native_tests.rs`, `docs/runtime/RUNTIME_API.md` |

Each commit builds; the workspace suite is green at `e7f78cb` (597) and at
`8af68fa` (598). The report commit follows.

## 11. What Was NOT Done

Nothing in scope was skipped. Deliberately not done (out of scope by the
session contract):

- `State::update` / `State::with` — need the typed synchronous closure adapter
  capability (capability B2 / 9B.1b).
- `get_clone`, non-`Copy` `replace`/`set` — need typed ownership and drop/clone
  glue (9B.1c). Non-`Copy` `replace` is actively rejected at codegen.
- Dirty-marking / invalidation on `replace` — no dirty-ABI exists (9B.3); `set`
  has the same gap, so behavior is consistent, and the limitation is documented
  rather than papered over.
- Handler invocation, dependency tracking, re-render — 9B.2/9B.3.
- No parser/sema/HIR change, no new diagnostic code, no OQ resolved,
  OQ-UI-18 remains OPEN (Option C).
- V-01 was intentionally not rewritten to use `replace` (see §7 F).

## 12. Remaining Open Items for 9B.1b

What 9B.1b (`update`/`with`, typed closure adapter) inherits from this session:

- A working precedent for the MIR pattern: one `RuntimeOp` variant with args in
  declaration order and the expression result in the destination temporary. The
  adapter work can reuse `emit_rt_call` and the existing lowering arm shape.
- Confirmation that frozen sema already registers `with` and `update` with the
  STATE_MODEL §3.1 signatures: `with` takes a `borrow` closure
  `|borrow T| -> R` and returns `R`; `update` takes a `borrow` closure
  `|mut T| -> ()` and returns `()`. No sema change is needed for registration.
- The codegen precedent for refusing an unsupported capability at emission
  (`E0920`) instead of emitting something unsound — the same guard pattern
  applies until the typed adapter exists.
- Test scaffolding to copy: `state_replace_source()` + harness pattern in
  `native_tests.rs` produces an observable tree from state operations without
  needing handler invocation.

Status: **UNBLOCKED** for 9B.1b, subject to the adapter design the diagnostic
already sketched (per-operation typed C callback + environment pointer, value
address passed for the synchronous, non-escaping duration of the call; no
general `nx_ui_thunk` invocation, so OQ-UI-16 stays open). The concrete design
work — adapter signature, reentrancy guard, `R`/borrow escape rule E0411
checking — is 9B.1b's own scope and was not started here.

## 13. Next Session Handoff (9B.1b)

- Recommended first task: define the typed synchronous adapter ABI
  (e.g. `nx_ui_state_update_copy(ctx, ordinal, adapter, env, size)` with a
  `void (*adapter)(void *slot_value, void *env)` shape), emit one adapter per
  concrete closure/`T` in `define_closure`-adjacent code, then lower
  `State::update` to it. Start with `T: Copy` so the adapter needs no drop/clone
  glue and matches the 9B.1a scope; extend to non-`Copy` only with 9B.1c.
- New evidence for OQ-UI-16: none beyond the diagnostic. This session emits no
  general closure invocation at all — `replace` is a value swap, so it neither
  depends on nor advances OQ-UI-16. The adapter plan for `update`/`with`
  remains synchronous and non-escaping, which is why OQ-UI-16 need not be
  resolved first.
- Reminders: re-provision Rust from PyPI wheels (rustc/cargo 1.97.0; no
  `rustdoc`, so `--lib --tests` only); verify the baseline by content
  (595 at `main`, 598 after this session) rather than trusting a prior report;
  `v01_toggle_end_to_end_dumps_tree` is the canonical regression — its dump must
  not change; keep `E0920` guards for anything non-`Copy`.

## 14. Final Honest Assessment

What works: `State::replace` returns the previous value and stores the new one
for `Copy` payloads, verified end to end through generated C compiled with
`-Wall -Wextra -Werror` and executed (`I32` chained, `Bool`, `F32`), plus at the
C ABI level (chained composition, copy independence, `float` width). `get` and
`set` are untouched and V-01's canonical dump is byte-identical. 598/0 tests
pass.

What does not: non-`Copy` payloads (rejected, not implemented), dirty marking
(no ABI; `replace` is as honest as `set`, i.e. neither invalidates anything
yet), and the pre-existing `get`/`set` absence of a `Copy` guard — a
`State<String>` + `get()` still emits a bytewise read. That last one is the
sharpest remaining soundness edge in the state surface: it predates this
session, but 9B.1c should close it with the same `is_copy` guard used for
`replace` (and with real drop/clone glue for the supported non-`Copy` paths).

What must happen next: 9B.1b's typed closure adapter for `update`/`with`
(Copy-only first), keeping OQ-UI-16 open and handler invocation (9B.2) and
dirty tracking (9B.3) out of it. Only after drop/clone and dirty marking exist
should `STATE_MODEL.md` §3.2 be claimed as fully implemented.
