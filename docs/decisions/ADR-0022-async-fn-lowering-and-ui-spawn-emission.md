# ADR-0022: Async Function Lowering and `ui::__spawn` Emission

- **Status:** Accepted (implemented in 9B.5b)
- **Date:** 2026-12-19
- **Related:** UI_LANGUAGE §7.4 (OQ-UI-7, resolved), §9; STATE_MODEL §8, §10,
  §13.1; ADR-0005 (abort panics); ADR-0011 (structured concurrency); ADR-0020
  (erased closures); ADR-0021 (previous 9B.6a decisions)
- **Resolves:** how `ui::spawn(f)` reaches generated C, and the C shape of
  an `async fn` for the Nexa-source async state sample
- **Does not resolve:** OQ-UI-20 (first-class async state syntax, stays OPEN);
  OQ-UI-21 (`ui::run` contract, stays OPEN); async handler route
  (`Handler::new_async` needs the `nxr-async` profile, see Consequences)
- **Evidence:** `reports/PHASE_09_9B5B_REPORT.md`,
  `compiler/nexa-codegen-c/tests/async_e2e.rs`

## Context

9B.5a provided the C ABI for instance task scopes: `nx_ui_spawn(ctx, poll,
drop, env, env_size)`, a poll-driven executor turn, and cancellation on
unmount. Generated code still could not use it. `ui::spawn` was a builtin with
no codegen path, and every `async fn`, `.await`, and spawn was rejected with
E0801. The approved 9B.5b scope is the subset the async state sample needs:
`async fn`, `.await` on an async fn, and `ui::spawn` in `on mount`.

Two decisions were needed. First, `ui::spawn(f)` must learn the component
instance, so the spawn can be attached to the instance's task scope. Second,
the C shape of an async function must support suspension at each `.await`, and
release only the locals that are initialized when a task is cancelled.

## Decision

### 1. Narrow frozen-stage exception in HIR lowering

When `ui::spawn(f)` resolves inside a component body, HIR lowering rewrites it to
`ui::__spawn(__ctx, f)`, with the hidden `__ctx` local as the first argument.
Referencing `__ctx` makes the enclosing hook or handler closure capture it
through the existing `collect_captures`. This is the only HIR change.

- Scope: only `ui::spawn` calls resolved inside a component body. The context
  is set in `lower_component` and cleared when it returns.
- Sema and the parser are unchanged. `ui::spawn` keeps its sema signature
  `fn(Future<()>) -> ()`, and the E0602 and E1016 checks are unchanged.
- Outside components the call is not rewritten. Sema has already rejected it.

### 2. One poll and one drop function per async fn

Each `async fn F` lowers to:

- an environment struct `nx_afr_K` holding `uint32_t state`, every MIR local
  (`_lN`), each copied value parameter (`_vN`), and one `nx_fut_X await_J` per
  await point;
- `static int F__poll(void *env, bool cancelled)`, which returns READY at once
  when cancelled, re-points each `_lN` that refers to a copied parameter to
  `&fr->_vN`, switches on `state`, and returns PENDING at an await that is
  not ready;
- `static void F__drop(void *env)`, which drops the output (when returned),
  drops the awaited child (when suspended), and then drops each owned local
  whose per-local drop flag is set, in reverse order;
- a constructor `nx_fut_N F(args)` that allocates the frame, moves arguments
  in, and returns `{ poll, drop, frame, out, size }`.

Per-local drop flags (`AsyncFrameInfo.drop_flags`, from the existing MIR
flags) let the cancel path drop only initialized locals.

### 3. Spawn

`ui::__spawn(__ctx, f)` lowers to `RuntimeOp::UiSpawn` and emits
`nx_ui_spawn(ctx, f.poll, f.drop, f.frame, f.size); nx_free(f.frame);`. The
runtime copies the frame bytes into its own storage, and the original heap
frame is freed without a drop, so ownership moves to the task. Copy parameters
are re-pointed on each poll, which is why a bitwise copy of the frame is safe.

### 4. Unlowerable parameter shapes

A non-Copy `borrow` or a mutable `borrow` parameter of an async fn is rejected
in codegen with `E0920` (the module's "unlowerable construct" code). Its
caller-owned storage cannot outlive the caller's frame. Such a parameter must be
`take` (owned) or Copy.

## Consequences

- The Nexa-source async state sample compiles past E0801 and runs
  loading→ready, loading→error, retry, owned-argument completion, and
  cancellation on unmount under ASan+LSan.
- E0801 remains for: `Handler::new_async` (async handlers, which need the
  `nxr-async` profile; a runtime/profile limitation documented in
  KNOWN_LIMITATIONS), async blocks, and any construct outside the subset.
  The `nxr-core`-profile async rejection at `native_tests.rs` L664 is kept.
- `Future<T>` cannot be named in source (sema E0101), so an async fn is called
  and awaited but cannot be stored in a typed parameter. This is a sema limit
  and is not changed here.
- No semantic question about `await` on a cancelled future was raised. A
  future has no task handle, and a cancelled parent returns READY before it
  polls a child, so an await of a cancelled child is not reachable in this
  subset.
- HIR is changed for one case only. A later step that needs more HIR change
  must record its own exception.
