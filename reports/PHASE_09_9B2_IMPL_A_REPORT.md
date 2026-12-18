# Nexa Phase 09 9B.2-impl-a Report — Handler Runtime ABI (Option C)

## 1. Executive Summary

Implemented the runtime half of Option C (ADR-0020, STATE_MODEL §14.1):
`runtime/nexa-ui` now exposes a generation-checked erased-handler handle table
with per-entry retain/release, and the Rust host surface mirrors it.

- **C ABI** (`nxr_ui.h` / `nxr_ui.c`): `nx_ui_handler_new_erased`,
  `nx_ui_handler_retain`, `nx_ui_handler_call`, `nx_ui_handler_replace`,
  `nx_ui_handler_drop`, plus `nx_ui_href_pack`/`_unpack` and an additive
  `nx_ui_handler_call_with_drop` for §14.1's stale-event-destruction rule.
- **The runtime owns the environment**: `new` heap-copies `env_size` bytes
  from generated code's `&stack_local`, which fixes the design-b §4.1
  dangling-env bug at the runtime level — no codegen change is needed for it.
- **Stale handles are detected**: `call`/`retain`/`drop`/`replace` on a handle
  whose entry was reclaimed (generation advanced) panic + abort with
  `handler <op> after replace/drop (stale handle)`; the adapter is never
  invoked and the event payload's drop glue runs first where supplied.
- **Reentrant replace during a call is safe**: a temporary retain is taken
  across the adapter invocation and released afterwards (measured safe in
  design-b §5.2/§5.3); the old environment is freed exactly once when the
  call returns.
- **The legacy `nx_ui_handler_new(nx_ui_thunk)` is untouched and parallel**:
  old codegen and all pre-existing workspace/codegen tests keep working.
- Tests: a new C driver (compiled `-Wall -Wextra -Werror`, run under
  ASan + LSan) proves create/call/replace/drop, environment ownership,
  refcount lifecycle, generation reuse over 1000 cycles, reentrant replace and
  every stale-handle abort path; 10 new Rust host tests cover the same
  contract on the mirror.

Workspace: **710/0 → 722/0** (all 710 pre-existing tests still pass, including
V-01). No codegen, parser, sema, HIR, workspace-test or OQ change was made.

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

The limitations are documented ABI deviations/choices, not missing scope:

1. The ADR names the create entry point `nx_ui_handler_new`, but C has no
   overloading and this session must keep the legacy
   `nx_ui_handler_new(nx_ui_thunk)` symbol for unmodified codegen. The new
   create function is therefore `nx_ui_handler_new_erased` (§4.7, §8). The
   other four names match ADR-0020 exactly.
2. §14.1 requires the runtime to drop a runtime-owned event payload on a stale
   rejection, but ADR-0020's `nx_ui_handler_call(handle, event_ptr,
   event_size)` carries no event drop glue. Implemented as the exact ADR
   signature plus an additive `nx_ui_handler_call_with_drop(..., event_drop)`
   (§4.7). Neither is emitted by codegen yet (9B.2-impl-b decides which to
   use).
3. `Handler::clone` refcount semantics are proven here; `Handler<E>` itself in
   generated C is still a thunk-shaped `uint64_t` value (the type change is
   9B.2-impl-b), so no generated code yet calls the new ABI.
4. Pre-existing, unrelated tooling deviations observed in this sandbox and not
   caused by this session: `cargo fmt --all -- --check` already reports diffs
   at `compiler/nexa-codegen-c/src/emit.rs`,
   `compiler/nexa-codegen-c/tests/clone_fn_generation.rs`,
   `runtime/nexa-ui/tests/c_abi_smoke.rs` and
   `runtime/nexa-ui/src/lib.rs:884` at the base commit, and `cargo clippy`
   reports 4 pre-existing errors in touched-but-unmodified code
   (`Key::from_i64` digit grouping, `Key::from_str` naming,
   `UiRuntime::states` type complexity). The new code is
   `rustfmt`-clean and adds no clippy diagnostic (the one it did raise,
   `type_complexity` on the slot adapter, was fixed with the `ErasedCall`
   alias).

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: **PASSED**
- `cargo test --workspace --lib --tests`: **PASSED — 722 passed / 0 failed**
  across 65 result summaries (after this session's 12 new tests)
- Baseline verified (710/0): **yes** — measured before any edit
  (710 passed / 0 failed / 64 summaries)
- C compiler: `cc (Debian 12.2.0-14+deb12u1) 12.2.0`, sanitizer runtime
  available (`-fsanitize=address -fsanitize=leak` verified before use)

## 4. Step 0 — ADR-0020 Extraction

### 4.1 Handle encoding (exact shape from ADR-0020)

ADR-0020 / STATE_MODEL §14.1: `Handler<E>` is a packed `(idx, gen)` pair in one
`uint64_t`, shape `typedef struct { uint32_t idx; uint32_t gen; } nx_ui_href;`
(8 bytes), pack/unpack centralized in the runtime so generated code handles an
opaque integer. Implementation:

```
handle = ((uint64_t)generation << 32) | (uint64_t)idx
```

* `idx` is 1-based into the table, `0` is the null handle (consistent with the
  existing nxr-ui arena convention); "gen in the upper bits" is the natural
  reading of "index + generation packed into uint64_t" and was verified with
  round-trip tests on both surfaces.
* A fresh slot starts at `generation == 1`, so a packed live handle is never
  `0`. Generation advances by one at every **final release** (ADR:
  "generation advances on final release/reclamation, not merely because one
  committed reference was replaced").
* Non-wrap rule (§14.1): a slot at `gen == UINT32_MAX` is retired instead of
  reused, so an old handle can never become valid again.

### 4.2 New function names + signatures (exact from ADR-0020)

```c
typedef void (*nx_ui_erased_call)(void *env, void *event_ptr, size_t event_size);
typedef void (*nx_ui_erased_drop)(void *env);
typedef struct { uint32_t idx; uint32_t gen; } nx_ui_href;

uint64_t nx_ui_handler_new(nx_ui_erased_call call, nx_ui_erased_drop drop_fn,
                           const void *env, size_t env_size);
void nx_ui_handler_retain(uint64_t handle);
void nx_ui_handler_call(uint64_t handle, void *event_ptr, size_t event_size);
void nx_ui_handler_replace(uint64_t old_handle, uint64_t new_handle);
void nx_ui_handler_drop(uint64_t handle);
```

Note the adapter is the **three-parameter** `(env, event_ptr, event_size)` form;
this session's task card sketches a two-parameter `void(*)(void*,void*)` in
places, but ADR-0020 and §14.1 both specify three parameters, and Step 0
requires following the ADR. The three-parameter adapter is what is implemented
and what the C driver's adapters use (Step 3 G).

### 4.3 Refcount semantics (retain/release/free)

* `new` → live entry, `refs == 1` (the returned owner's reference).
* `retain` → `refs += 1`, same handle, zero allocations (`Handler::clone`).
* `call` → temporary `refs += 1` before the adapter, `refs -= 1` after.
* `replace(old, new)` → **transfers** the caller's already-owned reference for
  `new` into the committed slot and releases exactly the old committed
  reference; outstanding retained clones of `old` stay valid.
* `drop` → releases one reference.
* Final release (`refs` reaches 0): run the environment drop glue exactly once,
  `nx_free` the environment, `live = false`, `call = NULL`, `gen++`, and only
  then return the slot to the reuse free list (LIFO).
* Reference counts are **non-atomic** (UI-executor confinement, ADR-0020).

### 4.4 Stale-access behavior

`live && slot.gen == handle.gen` is required by every entry point. NULL
(handle 0), out-of-range, dead, and outdated-generation handles are all stale:
the operation panics (`nx_panic_cstr` → `abort()`, ADR-0005) with
`handler <op> after replace/drop (stale handle)`. `call` additionally invokes
the supplied event drop glue **before** panicking (§14.1: "the runtime owns the
event payload; on a stale-handle rejection it must drop that payload using its
type-specific drop path before panicking"). The adapter is never invoked for a
stale handle.

### 4.5 Reentrant replace during call — behavior

Allowed and safe (design-b §5.2 measured it for B, §5.3/§5.4 specify the same
temporary-retain rule for C): the call holds a temporary reference, so a
reentrant `replace`/`drop` releases only the committed reference; the
environment survives until the call returns and is dropped exactly once after
the adapter exits. No global lock is held across the adapter call. Both the C
driver and the Rust mirror test this directly (design-c's requested regression
and §6's "direct Option-C reentrant replacement test").

### 4.6 Env ownership

The runtime owns a heap copy: `malloc(env_size)` + `memcpy` from generated
code's `&stack_local`, freed only at final release after the drop glue runs.
Owned captures therefore move into the entry (`String`/`nx_str` pointer plus
length are copied as bytes; the source is moved-from and must not free them —
the generated-code convention mirrors `nx_ui_state_write_drop`). Capture-less
environments pass `NULL` + `0` and may use a `NULL` drop glue.

### 4.7 Points ADR-0020 is silent on / conflicts with this session — resolution

| Point | Resolution | Rationale |
|---|---|---|
| Create entry-point name | `nx_ui_handler_new_erased` (all other four names exact) | C has no overloading; this session must keep `nx_ui_handler_new(nx_ui_thunk)` for unmodified codegen and existing tests. 9B.2-impl-b can adopt the bare name once the thunk form is retired. |
| Event drop glue on stale rejection | Additive `nx_ui_handler_call_with_drop(handle, event_ptr, event_size, event_drop)`; `nx_ui_handler_call` keeps the exact ADR signature | §14.1 requires type-specific event destruction, but ADR-0020's `call` carries no drop glue for the event; an additive entry point satisfies the requirement without changing the accepted signature. `event_drop == NULL` is allowed. |
| `replace(h, h)` | No-op (no release, no adopt) | Releasing would drop the reference the committed slot itself still holds. Codegen creates a fresh handler per render, so this only guards a hand-written/stale call. |
| Stale `retain`/`drop`/`replace` (ADR only spells out stale `call`) | Same panic + abort treatment | A retain/drop/replace on a reclaimed entry is the same contract violation; silently ignoring a double release would hide an ownership bug. |
| `event_size` validation | Forwarded to the adapter, not validated | ADR: "`event_size` is carried as ABI metadata"; the runtime stores no event type to compare against, and the adapter is what converts to the concrete `E`. |
| Retire-vs-reuse policy for exhausted generation | Slot retired at `gen == UINT32_MAX`, never reused | §14.1: "a `uint32_t` generation must not wrap: retire a slot or widen the generation before reuse". |
| Refcount inspection for tests | No new C entry point added; C tests observe drop-glue counters, Rust tests use `HandlerTable::refs` | Keeps the C ABI exactly ADR + the one additive call variant. |
| Rust mirror method naming | `HandlerTable::release` mirrors `nx_ui_handler_drop` | A method named `drop` would collide conceptually with `std::ops::Drop` and trip lints; "retain/release" is ADR-0020's own vocabulary. Rust `retain` returns the handle (C's returns `void`). |

## 5. Step 1 — C ABI Implementation

### Files changed

`runtime/nexa-ui/nxr_ui.h`

| Line | Content |
|---|---|
| 21 | Handle-convention note (generation-carrying handler handles are opaque) |
| 66–75 | `nx_ui_thunk` doc corrected: legacy, OQ-UI-16 resolved by ADR-0020 |
| 140–151 | Legacy `nx_ui_handler_new(nx_ui_thunk)` declaration kept, documented |
| 153–191 | Option C contract comment: handle arithmetic, ownership, retain/release, stale rules, reentrancy, executor confinement |
| 193–205 | `nx_ui_erased_call`, `nx_ui_erased_drop`, `nx_ui_href` |
| 207–208 | `nx_ui_href_pack`, `nx_ui_href_unpack` |
| 213–231 | `nx_ui_handler_new_erased`, `_retain`, `_call`, `_call_with_drop`, `_replace`, `_drop` |

`runtime/nexa-ui/nxr_ui.c`

| Line | Content |
|---|---|
| 55–70 | `nx_ui_hslot` entry (`call`, `drop`, `env`, `env_size`, `gen`, `refs`, `live`) |
| 86–103 | `nxui_hslots` table + free list (`free_idx`, `nfree`, `free_cap`) |
| 397–405 | `nx_ui_href_pack` / `nx_ui_href_unpack` |
| 408–416 | `nxui_handler_stale` (panic message builder, `NX_NORETURN`) |
| 419–437 | `nxui_hslot_try` / `nxui_hslot` (generation-checked resolution) |
| 439–449 | `nxui_hslot_push_free` |
| 452–487 | `nxui_hslot_release` (final release: drop glue, free, retire/gen++, free-list) |
| 490–529 | `nx_ui_handler_new_erased` (env heap copy, handle pack, refs = 1) |
| 531–535 | `nx_ui_handler_retain` |
| 537–570 | `nxui_handler_call_impl` (stale event drop, temporary retain, release by index) + `nx_ui_handler_call` + `nx_ui_handler_call_with_drop` |
| 572–587 | `nx_ui_handler_replace` (validate both sides, `replace(h,h)` no-op, release old) |
| 589–593 | `nx_ui_handler_drop` |
| 362–367 | Legacy `nx_ui_handler_new(nx_ui_thunk)` — **unchanged** |

### `new` implementation

Validates `call != NULL` and `env_size > 0 → env != NULL`; pops a free-list slot
(LIFO) or appends one with `gen = 1`; `nx_alloc(env_size)` + `memcpy` of the
environment (the runtime-owned copy); records adapter/drop glue/size; sets
`refs = 1`, `live = true`; returns `nx_ui_href_pack({idx + 1, gen})`.

### `call` implementation

Resolves `live && gen`; on failure runs `event_drop` (when supplied) and then
panics; otherwise copies `call`/`env` to locals, takes the temporary retain,
invokes `call(env, event_ptr, event_size)`, then reacquires the slot **by
index** (the adapter may have grown or replaced entries) and releases the
temporary reference. No lock is held across the adapter.

### `replace` implementation

`old == new` → no-op. Otherwise resolves `new` first, then `old` (both must be
live), then releases exactly the old committed reference. Adopting `new` needs
no refcount change — the caller's already-owned reference becomes the committed
one (transfer, per §14.1).

### `drop` implementation

Resolves, then releases one reference. At `refs == 0`: capture `drop`/`env`,
clear the entry (`live = false`, nulled pointers, `refs = 0`), advance the
generation (or retire at `UINT32_MAX`), run the drop glue exactly once, free the
environment, then push the slot onto the reuse free list. The entry is marked
dead *before* the user drop glue runs, so reentrant runtime access from the
glue cannot observe a half-released entry, and the slot is not on the free list
yet, so it cannot be reused underneath the glue.

### `retain`

Increments the live entry's `refs` and returns the same handle (0 allocations).

### Old `nx_ui_handler_new(nx_ui_thunk)` unchanged

**yes** — same body, same signature, same 1-based-index return value. Verified
by the unchanged `c_abi_smoke` test (`on_click: <handler#1>`) and by the new C
driver asserting the legacy handle is a bare index (`gen == 0`).

### Commit hash

`41a5b95` — `feat(runtime): handler handle-table C ABI (Option C)`

## 6. Step 2 — Rust Surface Mirror

### Files changed

`runtime/nexa-ui/src/lib.rs`

| Line | Content |
|---|---|
| 360–382 | `HandlerRef { idx, generation }` + `pack`/`unpack` (mirror of `nx_ui_href`) |
| 384–410 | `ErasedCall` alias, `HandlerSlot`, `HandlerTableInner` |
| 412–453 | `HandlerTable` (doc: host mirror, not C evidence) + `Debug` |
| 456–577 | `new_erased`, `retain`, `call`, `replace`, `release`, `release_at` |
| 578–616 | `try_resolve`, `resolve`, `release_slot` |
| 545–575 | inspection: `refs`, `is_live`, `slot_count`, `live_count` |

### Mirror functions added

| C ABI | Rust mirror |
|---|---|
| `nx_ui_handler_new_erased` | `HandlerTable::new_erased(closure)` |
| `nx_ui_handler_retain` | `HandlerTable::retain(handle) -> handle` |
| `nx_ui_handler_call` | `HandlerTable::call(handle, event: &[u8])` |
| `nx_ui_handler_replace` | `HandlerTable::replace(old, new)` |
| `nx_ui_handler_drop` | `HandlerTable::release(handle)` |
| `nx_ui_href_pack`/`_unpack` | `HandlerRef::pack`/`unpack` |

The mirror reproduces the temporary-retain dispatch rule (it must — the table
is behind `RefCell` so an adapter can reentrantly replace itself), the
generation check with the same panic messages, final-release closure drop,
generation-advancing LIFO slot reuse, and the `replace(h, h)` no-op.

### Old mirror functions unchanged

**yes** — `Handler<E>` (`Rc<dyn Fn(E)>`, `new`, `id`, `call`) and
`UiRuntime::handler_new` are byte-identical; the pre-existing
`handler_stores_and_invokes_closure` and `v01_like_sequence_builds_inspectable_tree`
tests pass unchanged, and a new test asserts the two surfaces stay parallel.

### Commit hash

`7f8f639` — `feat(runtime): handler handle-table Rust surface mirror`

## 7. Step 3 — Tests

### C ABI smoke test (create/call/drop, dangling-env fix) — **result: PASSED**

`runtime/nexa-ui/tests/test_nxr_ui_handlers.c` + single-TU wrapper
`handlers_embedded.c`, compiled by `tests/handler_abi_smoke.rs` with
`-std=c11 -Wall -Wextra -Werror` **and** `-fsanitize=address
-fsanitize=leak`, run with `ASAN_OPTIONS=detect_leaks=1` (falls back to a
non-sanitized build only if the toolchain has no sanitizer runtime; the sandbox
build is sanitized). `main` asserts: handle is non-zero and round-trips
through pack/unpack; `call` invokes the adapter with the exact env values and
event bytes/size; repeated calls work; `drop` runs the drop glue exactly once.

### Handle lifecycle (retain/drop refcount) — **PASSED**

C: create → retain (same handle) → call → drop (no drop glue; one reference
outstanding) → call clone still works → drop → drop glue exactly once.
Rust: `handler_table_lifecycle_refcounts` asserts `refs` 1 → 2 → (call
balanced) 2 → 1 → 0 and `live_count`/`slot_count` transitions;
`handler_table_drops_the_environment_exactly_once` uses a `Drop`-tracking
non-`Copy` capture and asserts exactly one drop at final release.

### Replace semantics (stale detection) — **PASSED**

C: `replace(a, b)` releases only the old committed reference (a surviving
`retain` clone keeps A's env alive and still runs A's capture), B is callable,
the clone's final drop runs A's drop glue once; plus `--stale-call-after-replace`
and `--stale-replace-old`/`--stale-replace-new` abort modes.
Rust: `handler_table_replace_transfers_and_keeps_clones_alive`,
`handler_table_stale_retain_release_and_replace_panic`.

### Reentrant replace during call — **PASSED**

C: `--reentrant-return` (exit 0, `REENTRANT_OK`, ASan/LSan-clean) and the happy
path's §E (adapter replaces its own committed handler mid-call; env drop glue
fires exactly once after the call returns; the replacement is live and
callable; the old handle is subsequently stale).
Rust: `handler_table_reentrant_replace_is_safe` (drop counter 1 after the call
returns, 2 after the replacement is released).

### Generation counter (collision avoidance) — **PASSED**

C: 1000 create/call/drop cycles reuse the same slot with `gen` incrementing by
exactly one, every handle distinct, each new handle callable, the oldest handle
never valid again. Rust: `handler_table_reuses_slots_with_a_fresh_generation`
(1000 cycles, `slot_count == 1`).

### Adapter/env contract — **PASSED**

Adapter signature is the ADR three-parameter
`void (*)(void *env, void *event_ptr, size_t event_size)` (assigned to
`nx_ui_erased_call` at compile time in the driver). Env: exact bytes delivered
(C and Rust), stack-local source scribbled over then called (dangling-env fix),
heap-block source freed after `new` (non-`Copy` env), capture-less `NULL`/`0`
allowed. Event: exact bytes and size delivered; the stale variant drops the
runtime-owned event via `event_drop` **before** the panic and never invokes the
adapter (`--stale-call-with-drop`).

### Regression (old API unchanged, all 710 pass) — **yes**

`cargo test --workspace --lib --tests`: 722 passed / 0 failed / 65 summaries
(710 pre-existing + 10 new Rust lib tests + 2 new Rust integration tests).
The unchanged `c_abi_smoke` test still emits `on_click: <handler#1>` from the
legacy thunk path, and `nexa-codegen-c`'s snapshot/compile tests (which embed
`nxr_ui.h`/`nxr_ui.c` via `include_str!`) all pass.

### V-01 unchanged — **yes**

`ui::v01_like_sequence_builds_inspectable_tree` passes unchanged; no
codegen/HIR/parser/sema file was touched.

### Total new tests

- 10 Rust host tests in `runtime/nexa-ui/src/lib.rs`
- 2 Rust integration tests in `runtime/nexa-ui/tests/handler_abi_smoke.rs`
  driving 13 C subprocess modes of `test_nxr_ui_handlers.c`

### Total workspace (before → after)

710 → **722** passed, 0 failed (64 → 65 summaries).

### Commit hash

`12570db` — `test(runtime): handler handle-table tests (C ABI + Rust)`

## 8. Spec Corrections Made

No normative document was edited. ADR-0020 and STATE_MODEL §14.1 are
implemented as written; the deviations are implementation-level choices
recorded in §4.7 of this report (create-function spelling, the additive
`call_with_drop` entry point, `replace(h,h)`, stale treatment of
retain/drop/replace, `event_size` non-validation, generation retirement) for
9B.2-impl-b and a future ADR/STATE_MODEL footnote if the design owners want
them codified.

Documentation-only header touch-ups (no normative change): `nx_ui_thunk`'s doc
comment no longer claims OQ-UI-16 is open, and the file-level handle-convention
comment notes that handler handles carry a generation.

## 9. Commits Created

| Hash | Message | Files changed |
|---|---|---|
| `41a5b95` | `feat(runtime): handler handle-table C ABI (Option C)` | `runtime/nexa-ui/nxr_ui.h`, `runtime/nexa-ui/nxr_ui.c` |
| `7f8f639` | `feat(runtime): handler handle-table Rust surface mirror` | `runtime/nexa-ui/src/lib.rs` |
| `12570db` | `test(runtime): handler handle-table tests (C ABI + Rust)` | `runtime/nexa-ui/tests/handler_abi_smoke.rs`, `runtime/nexa-ui/tests/handlers_embedded.c`, `runtime/nexa-ui/tests/test_nxr_ui_handlers.c` |
| this report's commit (see `git log`; a report cannot embed its own hash) | `docs(reports): 9B.2-impl-a handler runtime ABI` | `reports/PHASE_09_9B2_IMPL_A_REPORT.md` |

## 10. What Was NOT Done

Nothing in scope is outstanding. Explicitly not done (out of scope for this
session):

- No codegen change: `Handler::new` still emits
  `nx_ui_handler_new((nx_ui_thunk){...})` with `&stack_local`; per-closure
  adapters and drop glue are not emitted; `Handler<E>` in generated C is still
  the thunk-shaped value, not a `uint64_t` handle (9B.2-impl-b).
- No `Handler::call` / `Handler::replace` / `Handler::drop` emission.
- No workspace test modified; the legacy thunk API not removed.
- No OQ touched (OQ-UI-16 stays RESOLVED; OQ-UI-19–23 stay OPEN; OQ-UI-18
  stays RESOLVED); X-29 untouched.
- 9B.1g, 9B.3, Core debt, parser/sema/HIR: untouched.
- Not implemented (documented limitation, not in this session's scope):
  capture-cycle reclamation (unmount cycle-breaking) and any event *type*
  validation beyond forwarding `event_size`. `gen` exhaustion retires a slot
  instead of widening the counter.

## 11. Remaining Open Items for 9B.2-impl-b

What impl-b (codegen) needs from this session:

- **Exact C ABI to emit** (all in `runtime/nexa-ui/nxr_ui.h`):
  ```c
  /* create: adapter + optional env drop glue + env bytes (moved in) */
  uint64_t nx_ui_handler_new_erased(nx_ui_erased_call call,
                                    nx_ui_erased_drop drop_fn,
                                    const void *env, size_t env_size);
  uint64_t nx_ui_handler_retain(uint64_t handle);                     /* clone */
  void nx_ui_handler_call(uint64_t handle, void *event_ptr, size_t event_size);
  void nx_ui_handler_call_with_drop(uint64_t handle, void *event_ptr,
                                    size_t event_size,
                                    nx_ui_erased_drop event_drop);     /* §14.1 stale event drop */
  void nx_ui_handler_replace(uint64_t old_handle, uint64_t new_handle);
  void nx_ui_handler_drop(uint64_t handle);
  ```
- **Confirmed handle encoding**: `uint64_t`, `(gen << 32) | idx`, `idx`
  1-based, `0` = null; opaque to generated code; `Handler<E>` can simply store
  the `uint64_t` (fits today's `nx_ui_prop.v.handle`).
- **Adapter signature**: `void (*)(void *env, void *event_ptr,
  size_t event_size)` — three parameters (ADR-0020/§14.1), not the two-parameter
  sketch. Codegen emits one per closure, dispatching the concrete `E` from
  `event_ptr`/`event_size`.
- **Dangling-env fix is at the runtime**: codegen keeps passing
  `&env_local` + `sizeof(struct nx_cl_N)`; the runtime copies it. Codegen must
  mark the local moved-from and suppress its field-wise drop (same convention as
  `nx_ui_state_write_drop`), and pass `_ui_env_drop_N` (or `NULL` for
  capture-less envs) as `drop_fn`.
- **Non-`Copy` captures verified working** through the new ABI (C driver's
  `owned_env` and the Rust `String`/`Drop`-tracked captures), with exactly-once
  destruction.
- **Semantics impl-b must respect**: `replace` transfers the new reference and
  releases the old one (`replace(h,h)` is a no-op); every cloned/stored
  `Handler<E>` needs exactly one reference; call/replace/drop/retain on a stale
  handle aborts (so an old dispatch entry must be released when the committed
  tree drops it, not left dangling); refcounts and the table are UI-executor
  confined (non-atomic — do not "fix" to atomics).
- **Naming note**: the ADR's create name `nx_ui_handler_new` is currently taken
  by the legacy thunk form. impl-b should either emit
  `nx_ui_handler_new_erased` or retire the thunk form and rename the symbol;
  this session kept both to avoid a codegen change.

**Is 9B.2-impl-b UNBLOCKED?** — **yes.** The runtime ABI exists, is tested
under ASan/LSan, and the dangling-env and stale-handle behaviours are proven.
Remaining work is codegen-side (adapter/drop-glue emission, the `Handler<E>`
representation change and its ownership emission).

## 12. Next Session Handoff (9B.2-impl-b)

- **Recommended first task**: teach `emit.rs::ui_thunk_expr` / the
  `Handler::new` path to emit the per-closure erase adapter
  `_ui_call_adapter_N(void *env, void *event_ptr, size_t event_size)` and the
  field-wise `_ui_env_drop_N(void *env)`, then switch the emission from
  `nx_ui_handler_new((nx_ui_thunk){...})` to
  `nx_ui_handler_new_erased(_ui_call_adapter_N, _ui_env_drop_N, &env,
  sizeof env)` with the env local marked moved-from. Compile-check with an
  existing V-01-style workspace test before touching `Handler::call`.
- **Reminders**: re-provision the toolchain (Section 0) and verify state by file
  content, not by memory — in particular confirm `nxr_ui.h` still declares
  `nx_ui_handler_new_erased` and that `nx_ui_handler_new(nx_ui_thunk)` is still
  present before removing it (removing it is an impl-b decision that requires
  updating every call site). Run the workspace suite for the 722/0 baseline and
  keep the C ABI driver under ASan+LSan.
- Do not make refcounts atomic, do not resolve X-29, and keep handlers
  UI-executor confined.

## 13. Final Honest Assessment

The runtime half of Option C is real, committed and tested: the environment is
runtime-owned (dangling-env bug fixed without codegen changes), handles are
generation-checked, stale access is a detected panic + abort with the event
payload dropped first, refcounts behave as §14.1 specifies, and reentrant
replacement during a call is safe and measured in both surfaces. The C ABI is
sanitizer-clean under the generated code's warning profile, and all 710
pre-existing tests still pass (722/0 total).

Two honest caveats. First, one ADR name could not be used verbatim
(`nx_ui_handler_new` → `nx_ui_handler_new_erased`) because the legacy symbol
must survive this session — a migration artifact impl-b should retire, not a
redesign. Second, the ABI as specified cannot express type-specific event
destruction on stale rejection, so the §14.1 requirement is met through the
additive `nx_ui_handler_call_with_drop` rather than the accepted signature; the
design owners may want that codified. Nothing here changes what generated code
does today: the handler path is still the legacy thunk until impl-b lands, so
the dangling-env bug remains observable in *generated* programs (it is fixed
only for callers of the new ABI). That is the intended split for this session,
but it must not be reported anywhere as "handlers now work in generated C".
