# Nexa Phase 09 9B.2-design Report — OQ-UI-16 Resolution

## 1. Executive Summary

Partial design spike only. The baseline passed and two scratch Rust closure
representations were built and measured through a C caller. This is **not** the
comparative end-to-end prototype required by the resolution gate: neither
prototype has a generated-C producer, and the experiment does not establish a
production ABI for ownership and event values. OQ-UI-16 stays **OPEN**; no ADR
is accepted or proposed. Do not infer runtime readiness from these numbers.

## 2. Session Status

**INCOMPLETE.** Step 0 and partial Step 1 evidence are recorded. Step 1's
cross-backend/lifecycle evidence is incomplete; Steps 2–3 are not performed.
This report is the smallest committable unit, not a resolution.

## 3. Toolchain

- Provisioned the requested PyPI `arena-rust-toolchain[all]==1.97.0` wheel and
  data parts under `/tmp`; `rustc 1.97.0 (2d8144b78 2026-07-07)` and
  `cargo 1.97.0 (c980f4866 2026-06-30)`.
- `cargo build --offline -p nexa`: passed.
- `cargo test --workspace --lib --tests`: passed, **710 passed / 0 failed / 0
  ignored** across 64 result summaries, aggregated rather than inferred from
  the final `tail -5` (which shows only the last 13-test binary).
- Baseline verified 710/0: yes. All three required files exist. GCC 12.2.0 was
  used for the C caller.

## 4. Step 0 — Current State Analysis

- `runtime/nexa-ui/nxr_ui.h` defines `nx_ui_thunk` as
  `{ uint64_t fn; void *env; size_t env_size; }`. `nx_ui_handler_new` appends
  that struct by value to a global handler array and returns its 1-based handle;
  it neither copies the pointed-to environment nor installs a drop or call
  function. The pointer may therefore cease to be valid after its original
  environment's lifetime. Current construction-only code does not dereference
  it. It is not safe to equate stored bytes with an owned callable.
- The Rust host mirror (`runtime/nexa-ui/src/lib.rs`) has `Handler<E> { id:
  Handle, f: Rc<dyn Fn(E)> }`, derives `Clone`, and invokes `f` in its host-only
  `call`. The source's “never dropped” comment does not change Rust `Rc`
  ownership: the closure is dropped on final strong release. This is not the C
  representation or evidence of C dispatch.
- `compiler/nexa-codegen-c/src/emit.rs::ui_thunk_expr` obtains the closure's
  mangled `call_fn` and emits `.fn = (uint64_t)(uintptr_t)(fname)`, `.env =
  NULL, .env_size = 0u` for no captures, otherwise `.env = (void *)&(expr),
  .env_size = sizeof(struct nx_cl_N)`. `UiHandlerNew` passes that thunk to
  `nx_ui_handler_new`. Per `PHASE_09_9B1B_REPORT.md` §5, mangled names are
  `nx_fn_closure_N`; typed signatures are `static R nx_fn_closure_N(params)`
  without captures, `static R nx_fn_closure_N(nx_cl_N *env, params)` with
  captures. Fields are typed `f0`, `f1`, …; empty structs use `_zst`. For a
  synchronous handler the explicit parameter is the concrete event `E` and
  return is `()`'s C lowering, not a universal erased signature. Function
  pointer integer casts do not make these signatures interchangeable.
- `State::with` in 9B.1b uses a per-site typed adapter synchronously with
  borrowed pointers; it does not retain the environment. Escaping handlers
  need ownership and independent lifetimes, not just that adapter.
- Requirements (STATE_MODEL §§7,14 and UI_LANGUAGE §§7.3,7.4): (1) owned,
  non-Copy, Clone `Handler<E>` values, including properties and state;
  (2) repeatable `call(borrow self, take e)` including nested handler calls;
  (3) multiple independent element/event handlers; (4) previous committed
  handlers survive until replacement commits, including outstanding clones;
  (5) drop at final release/unmount without invocation after removal; (6) owned
  move captures, including `!Send`, on the UI executor. Async closure results
  need scoped task spawning as specified; a simple `void` callback cannot
  silently stand in for that separate case. E can itself own resources.
- Candidate comparison against these requirements:
  - **Box + erased callable:** simple uniquely owned invoke/drop; multiple and
    replacement work, but clone requires cloning the environment or an outer
    shared owner. Arbitrary owned captures need not be Clone. Rust trait-object
    layout is not a C ABI; a portable wrapper, event transfer and drop are
    needed. Heap allocation per boxed environment; bounds can omit Send.
  - **Rc + erased callable:** cheap clones, shared lifetime and local `!Send`
    captures fit UI requirements, and final release handles replacement/unmount;
    a C-compatible retain/release/call interface and reentrant-call ownership
    rules are still required. Cycles can leak; Rust trait-object layout is not
    an interoperable ABI. One heap allocation per Rc cell, not per clone.
  - **Arena + generated thunk:** typed adapter can bridge C call signatures and
    multiple handlers, but independent clone, replacement, unmount and capture
    destruction require precise reclaim/ownership rules; a process-lifetime
    arena is insufficient. Preallocated storage can avoid allocation only under
    explicit capacity/lifetime constraints. UI-local execution permits !Send.
  - **Handle table + vtable:** separate identity, call/drop and clone operations
    can support all lifecycle needs, but requires generation-checked handles,
    retain/release, reentrancy and reclamation policies; lookup adds cost and
    stale handles risk use-after-free. A bounded table may avoid per-handler
    allocation; !Send is compatible if confined to the UI executor.
- **X-29:** UI executor handlers are `!Send`; using local representations does
  not require solving Core's Send classification for local calls. It does not
  justify passing them to workers: worker transfer and complete E0603 checks
  remain blocked on Core classification (STATE_MODEL §18).

## 5. Step 1 — Prototype Results

Scratch files only: `/tmp/nexa-erased-prototype/main.rs` and `caller.c`, not
committed. Build with `cc -O2 -c caller.c -o caller.o` and `rustc -O main.rs
-C link-arg=caller.o -o probe`, then run `probe`. C calls a Rust `extern "C"`
callback with an opaque pointer to a live Rust wrapper; the wrapper then
invokes its Rust closure. The concrete closure captures an owned `String` and
`Rc<Cell<...>>` (`!Send`), counts capture destructors and accumulates event
values. In each run it creates a handler and clone, creates a replacement,
performs 1,000,000 calls from C, replaces the original, calls the surviving
clone and replacement from Rust, then drops both. Assertions check destructor
counts and the computed sum (`499999500007`). This models removal/final release,
not actual component unmount or generated render.

A custom Rust global allocator counts successful allocations/deallocations from
before creating captures until after both handlers drop; the two shared `Rc`
counter cells were allocated before the measurement window. Counts include
`String` buffers, not just handler representation. Three independent process
runs; timings include the C loop, indirect C-to-Rust call, closure dispatch,
`black_box` and `Cell` work, and are not isolated dispatch costs. No warmup,
CPU pinning, variance analysis or production workload; timing is exploratory.

| Prototype | Allocation/free over the window | Capture drops | C 1M calls (ns/call, 3 runs) | C calls Rust | no-alloc |
|---|---:|---:|---|---|---|
| `Box<dyn CloneFn>` | 6 / 6: 3 boxes + 3 string buffers | 3 | 2.586, 2.800, 2.735 | passed | no |
| `Rc<dyn Fn(u64)>` | 4 / 4: 2 Rc cells + 2 string buffers | 2 | 3.289, 3.152, 3.588 | passed | no |

The Box clone is a *deep clone* using a custom `CloneFn` trait: it allocates a
new box and clones the `String`; replacing the original drops one capture
while the clone survives. This is **not** a general implementation of
`Handler::clone`: it imposes `Clone` on the closure/captures and changes
identity/shared-state behavior. `Rc` clone only increments a local refcount;
replacement cannot drop the first capture while its clone remains, and final
release drops it. Both admit the particular `!Send` capture; neither was tested
across threads (nor should a local handler be). Counts are observed allocator
calls, not a leak sanitizer: Valgrind was checked and is not installed, and no
ASan/leak check was performed. The equal counts and destructor assertions do
not prove global absence of leaks or undefined behavior.

FFI qualification: C invokes a Rust-produced handler only while a pointer to
its wrapper is live. The callback and `u64` event have exactly matching C/Rust
signatures in this experiment. The pointer is borrowed, not retained; dangling
pointers, double-release, reentrant replacement, panics across FFI, typed owned
events, and C-created closures were not tested. Neither Rust trait object is
passed directly as a C ABI value. The Box's use-after-move risk arises if a C
caller retains the borrowed pointer; Rc also requires an explicit bridge and
correct retain/release. An arena and a handle table were not prototyped.
These results **do not** satisfy the required generated-C path and are not
sufficient to select a complete representation.

## 6. Step 2 — ADR-0020

Not written. A decision needs a generated-C producer, concrete type-correct
call/drop/clone bridge, owned-event transfer, and evidence across both backends.
The local Rc result is suggestive, not a chosen ABI. Revisit allocator-free
profiles, cross-thread classification and performance when evidence exists.

## 7. Step 3 — OQ-UI-16 Resolution

Not performed: STATE_MODEL §§14 and 19 remain unchanged and OQ-UI-16 remains
OPEN. No normative representation was added and no other OQ was resolved.

## 8. Spec Corrections Made

None. This report records evidence without changing specifications.

## 9. Commits Created

The commit containing this report has subject `docs(ui): OQ-UI-16 partial prototype results (2 options)` and changes only this report. See `git log` for its hash (a commit cannot embed its own hash).

## 10. What Was NOT Done

No actual generated-C producer or complete C-side lifecycle prototype; no
sanitizer/leak run; no soundness proof, full alternative evaluation, ADR, or
OQ resolution. Scratch artifacts are not committed. No runtime, C ABI,
codegen, parser, sema, HIR, Core debt, 9B.1g, or 9B.3 implementation changes;
no workspace handler-invocation tests were added.

## 11. Handoff to 9B.2-impl

**BLOCKED on completing this design gate**, not on the baseline. There is no
chosen representation or approved new ABI to implement. In the design spike,
exercise C-generated owned environments (not merely C calling Rust), host
parity, non-Copy non-Clone captures, independent clones, replacement,
reentrancy and unmount/final release, `!Send`, typed owned event transfer and
sanitizer-assisted lifetime checks. Compare alternatives and document failure
modes before deciding. Then write the ADR and resolve only OQ-UI-16. Complexity
of implementation cannot responsibly be estimated before that decision.

## 12. Next Session Handoff (9B.2-impl)

First finish **9B.2-design**, then begin implementation only if its gate passes.
Re-provision the toolchain, verify file contents and rerun the baseline; `/tmp`
scratch data may not persist. Do not mistake this report for an accepted ADR.

## 13. Final Honest Assessment

710/0 verified and two narrow Rust-host ownership/FFI experiments produced
measured results. The mandated C-generated path and a full ownership/ABI design
remain unproven, so claiming OQ-UI-16 resolved would overstate the evidence.
