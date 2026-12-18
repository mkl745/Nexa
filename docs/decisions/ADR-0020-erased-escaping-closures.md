# ADR-0020: Erased Escaping Closures for Handler<E>

- **Status:** Accepted
- **Date:** 2026-12-18
- **Related:** STATE_MODEL §7 (dispatch contract), §14 (OQ-UI-16), §18 (X-29),
  ADR-0004 (ownership model), ADR-0005 (panic=abort), ADR-0011 (concurrency)
- **Resolves:** OQ-UI-16 (STATE_MODEL §14/§19)
- **Evidence:** `reports/PHASE_09_9B2_DESIGN_REPORT.md` (design-a, Rust-host
  prototypes, INCOMPLETE), `reports/PHASE_09_9B2_DESIGN_B_REPORT.md` (design-b,
  C-generated prototypes + ownership ABI, PASSED_WITH_DOCUMENTED_LIMITATIONS)

## Context

`Handler<E>` is an erased, escaping closure: a closure created during render,
stored in the committed tree as a component property, and invoked later by the
runtime's dispatch index `(committed element instance identity, event
kind/property) -> Handler<E>` (STATE_MODEL §7.1). The closure identity is
erased at `Handler::new`; the call site knows only `E`. Six requirements must
hold simultaneously (STATE_MODEL §14, UI_LANGUAGE §§7.3–7.4):

1. **Create** — `Handler::new(closure)` produces an owned, `Clone`,
   non-`Copy` `Handler<E>` value, including as a property and in state.
2. **Invoke** — `Handler::call(borrow self, take e)` is repeatable, including
   nested handler calls, with a uniform erased `(env, event_ptr, event_size)`
   ABI that the per-closure adapter converts to the concrete event `E`.
3. **Replace** — a handler created by render n stays active until render n+1
   commits; at commit the new handler replaces it, and previous committed
   handlers (including outstanding clones) survive until replacement commits.
4. **Drop** — final release / unmount drops the handler exactly once, without
   invocation after removal (STATE_MODEL §7.1: "its handler must not be called
   after removal from the committed tree").
5. **Non-Copy captures** — owned, non-`Copy` captures (e.g. `String`) must
   work, be moved into the handler, and be destroyed exactly once.
6. **`!Send` captures** — captures that are `!Send` (e.g. `Rc<Cell<..>>`,
   state handles) must work on the UI executor. Core Send classification
   (X-29) is a separate, still-blocked concern; it does not gate local
   invocation.

The current C path does not satisfy these requirements. Codegen emits
(`emit.rs::ui_thunk_expr`, design-b §4.1):

```c
_l32 = nx_ui_handler_new((nx_ui_thunk){ .fn = (uint64_t)(uintptr_t)(nx_fn_closure_1), .env = (void *)&(_a10), .env_size = sizeof(struct nx_cl_1) });
```

where `_a10` is a **stack local of the render function**. `nx_ui_handler_new`
copies only the 24-byte `nx_ui_thunk { fn, env, env_size }` into its
process-lifetime array; it does not copy the env contents and installs no drop
or call glue. The stored `env` pointer therefore **dangles as soon as the
render function returns** (design-b §4.1). This is survivable today only
because nothing ever invokes or drops the stored thunk. Additionally, the raw
`nx_fn_closure_N` signature is per-closure typed
(`static R nx_fn_closure_N(nx_cl_N *env, E)` with captures,
`static R nx_fn_closure_N(void)` without) — it is not a uniform call ABI, and
casting it to `uint64_t` does not make closures interchangeable (design-b
§4.2). A per-closure erase adapter emitted at creation is required (design-b
§4.5), using the same technique as 9B.1b's `with` adapter, except the adapter
**escapes** into storage.

## Decision

**Option C — handle table + generation counter + per-entry retain/release.**
`Handler<E>` is a packed `(index, generation)` handle (one `u64`); a
UI-executor-local table owns the erased closure per entry; every operation
retains/releases the entry; stale handles are detected and panic+abort
(ADR-0005) instead of causing undefined behavior.

### ABI shape (C table layout measured in design-b §5.3, `opt_handle.c`)

The entry/slot layout below is the measured C prototype shape. The following
runtime-facing declarations record the accepted 9B.2-impl contract.
`event_size` is carried as ABI metadata; design-b timed a `u64` event and did
not separately measure any event-size validation overhead.

```c
typedef void (*nx_ui_erased_call)(void *env, void *event_ptr,
                                  size_t event_size);
typedef void (*nx_ui_erased_drop)(void *env);
typedef struct { uint32_t idx; uint32_t gen; } nx_ui_href; /* one u64 */
typedef struct {
    nx_ui_erased_call call;   /* per-closure adapter, NOT the raw fn */
    nx_ui_erased_drop drop;   /* NULL if env has no owned fields */
    void *env;                /* heap-owned nx_cl_N (malloc per handler) */
    size_t env_size;
    uint32_t gen;
    size_t refs;              /* per-entry retain/release count */
    bool live;
} nx_ui_hslot;                /* sizeof 56, align 8: 0/8/16/24/32/40/48 */

uint64_t nx_ui_handler_new(nx_ui_erased_call call,
                           nx_ui_erased_drop drop_fn,
                           const void *env, size_t env_size);
void nx_ui_handler_retain(uint64_t handle);
void nx_ui_handler_call(uint64_t handle, void *event_ptr,
                        size_t event_size);
void nx_ui_handler_replace(uint64_t old_handle, uint64_t new_handle);
void nx_ui_handler_drop(uint64_t handle);
```

- **Handle is integer + generation.** The `Handler<E>` value is the packed
  `(idx, gen)` pair — one `u64`, fitting today's `nx_ui_prop.v.handle`
  property representation (design-b §5.4). Raw entry pointers must never leak
  to generated code; all access goes through the checked entry point.
- **Table entry owns the env.** `env` is heap-allocated at `Handler::new`
  (`malloc` + `memcpy` of the moved env; the codegen local is marked
  moved-from and its drop suppressed, mirroring `nx_ui_state_write_drop`).
  Table slots are reused when dead; growth is amortized capacity doubling,
  counted as process-lifetime arena infra.
- **Retain/release per operation.** `Handler::clone` is `refs++` (0
  allocations); clones survive replacement because the entry is not released
  until the final release. `nx_ui_handler_drop` decrements; at `refs == 0`
  the drop glue runs on the env, the env is freed, `live = false`, and
  `gen++`.
- **Call checks generation.** `nx_ui_handler_call` resolves the handle,
  verifies `live && gen == s->gen`, takes a **temporary retain** across the
  adapter call, then releases. A stale handle (entry fully released, gen
  bumped) is detected: `panic: handler call after replace/drop (stale
  handle)` then `abort()` (ADR-0005). The runtime-owned event payload must be
  dropped before the panic (STATE_MODEL §7.1; design-b §5.3, §6 caveat 4).
- **Replace increments generation.** `nx_ui_handler_replace` releases the old
  entry (env dropped/freed at `refs == 0`, `live = false`, `gen++`) and
  installs the new handle. Reentrant replacement during a call is safe under
  the temporary-retain rule. Design-b §5.2 directly exercises this for B;
  §5.3 specifies the same rule for C and §§5.4/§6 classify it safe. 9B.2-impl
  should include a direct C regression test.
- **Per-closure glue emitted at creation.** Codegen must emit
  `_ui_call_adapter_N(void *env, void *event_ptr, size_t event_size)` (erases
  the per-closure typed signature to the uniform runtime ABI and dispatches
  the concrete event `E`) and `_ui_env_drop_N(void *env)` (field-wise drop of
  owned captures). The raw `nx_fn_closure_N` u64 cast in `ui_thunk_expr` is
  not a call ABI and must be replaced.
- **UI-executor confinement.** The table, refcounts (non-atomic), and dispatch
  are confined to the UI executor. Non-atomic refcounts are correct under
  that rule and must not be "fixed" to atomic without a concurrency decision
  (design-b §6 caveat 5). `!Send`/`!Sync` cannot be expressed in C; the
  runtime rule enforces confinement.

### Why this option

- Only Option C makes invoke-after-replace/drop a **detected contract
  violation** (panic+abort, exit 134, ASan-clean) instead of UB — the
  STATE_MODEL §7.1 "must not be called after removal" contract becomes
  enforceable, not just aspirational (design-b §5.3, §6).
- It implements `Handler::clone` for **non-`Clone` captures** (retain, 0
  allocations), which the language requires and Option A cannot provide.
- It survives **reentrant replacement during call** under the measured
  temporary-retain rule.
- It is the **smallest delta from today's runtime**: `nx_ui_handler_new`
  already returns a 1-based table handle and `nx_ui_prop.v.handle` already
  stores a `u64` (design-b §6). Option B's 8-byte pointer value would need a
  new property representation; Option A's 40-byte struct value more so.
- Latency is immaterial: ~5.2 ns/call vs ~4.0 (A) / ~4.9 (B) at O2 over the
  full call path (design-b §5.4). The extra ~0.3–1.2 ns buys the lookup +
  generation check that provides detection.

## Alternatives Considered

- **Option A — `Box<dyn Fn>` (owned heap env, unique owner).** Rejected.
  Measured in design-a (`Box<dyn CloneFn>`, Rust-host) and design-b (Option A,
  C-generated). Deep-clone `Handler::clone` **forces `Clone` captures** —
  non-`Clone` captures make the handler un-clonable, a language restriction
  the spec does not impose (design-b §5.1). Immediate drop on replace is
  unsafe under reentrant commits without an additional drop-deferral rule.
  Invoke-after-replace/drop is **UB** (ASan `heap-use-after-free` in
  `nx_fn_closure_1`). Its only win — immediate reclamation — is not required
  by any §7/§14 requirement.
- **Option B — `Rc<dyn Fn>` (refcounted shared env). Compatible fallback.**
  Measured in design-a (`Rc<dyn Fn(u64)>`, Rust-host) and design-b (Option B,
  C-generated). Works for non-`Clone` captures (clone = `refs++`, 0
  allocations), is safe on reentrant replace (temporary retain, measured in
  design-b §5.2), and is ASan/LSan-clean on normal runs. Rejected as primary
  because invoke-after-final-release via a **raw stale copy** is UB (ASan
  `heap-use-after-free` in `nx_ui_handler_rc_call`) — safety depends on every
  stored reference going through retain/release, whereas Option C's generation
  check detects stale handles even through the checked entry point. Kept as
  the compatible fallback: B and C share the retain/release + temporary-retain
  dispatch core; C adds generation-checked indirection.
- **Arena + generated thunk** (STATE_MODEL §14 third candidate). Not
  prototyped in either design session. It converges to C's entry table once
  independent clone/replacement/unmount lifetimes are required; a
  process-lifetime arena alone cannot reclaim per-handler envs (design-b §6).
  No separate prototype was needed after C demonstrated reclaimable entries.
- **Status quo (stored `{fn, env, env_size}` thunk).** Rejected. The stored
  `env` is a borrowed stack pointer that dangles after render returns
  (design-b §4.1), and the raw `fn` cast is not a uniform call ABI
  (design-b §4.2). It is not an ownership ABI.

## Consequences

For 9B.2-impl (normative detail in STATE_MODEL §14.1):

- **Runtime (`runtime/nexa-ui`).** The handler type in C changes to the
  handle + generation shape (`nx_ui_href` / `nx_ui_hslot`). The runtime must
  provide `nx_ui_handler_new` (heap-allocate env, retain on create, return
  handle), `nx_ui_handler_call(handle, event_ptr, event_size)` (check
  generation; panic+abort on stale; temporary retain across dispatch),
  `nx_ui_handler_replace(old, new)` (release old, `gen++` at final release,
  install new), and `nx_ui_handler_drop(handle)` (release; final release runs
  drop glue, frees env, `live = false`, `gen++`). Table growth needs a
  capacity policy (doubling prototyped; a bounded profile would preallocate).
  On stale rejection the runtime must drop the event payload before
  panicking.
- **Codegen (`compiler/nexa-codegen-c`).** The dangling-env bug in the
  current `Handler::new` emission must be fixed: the env must be
  heap-allocated (or retained) at creation, not stored as `&stack_local`
  (design-b §4.1, §6 caveat 2). A per-closure erase adapter
  (`_ui_call_adapter_N`) and drop glue (`_ui_env_drop_N`) are required for
  `Handler::call` (design-b §4.5, §6 caveat 1). The raw `nx_fn_closure_N` u64
  cast in `ui_thunk_expr` must be replaced by the adapter pointer.
- **Host mirror (`runtime/nexa-ui/src/lib.rs`).** The Rust host `Handler<E>`
  (`Rc<dyn Fn(E)>`) remains a host-only test mirror; it is not the C
  representation and must not be cited as C ABI evidence (design-a §4).
- **Known limitations carried forward:** capture cycles (a handler capturing
  a clone of itself, e.g. via state) leak the entry under both B and C —
  document as a known limitation (same class as `Rc` cycles) or add
  cycle-breaking at unmount later (design-b §6 caveat 6). Generation `u32`
  must not wrap; reuse dead slots or widen (design-b §6 caveat 7). Async
  handlers (`Future<()>`) remain a separate spawn path (§7.1) and are out of
  scope of this ABI (design-b §6 caveat 8).
- **X-29 unchanged.** `!Send` captures work under UI-executor confinement;
  worker transfer and complete E0603 checks remain blocked on Core Send
  classification (STATE_MODEL §18). This ADR does not resolve X-29.

## Measurement Evidence

All measurements are from the two design sessions; no new prototyping was
done in this session. The design-a session was INCOMPLETE (Rust-host only);
design-b completed the C-generated path and is the primary evidence.

**Design-a (Rust-host, `reports/PHASE_09_9B2_DESIGN_REPORT.md` §5):**

- `Box<dyn CloneFn>`: 6 allocs / 6 frees over the measurement window
  (3 boxes + 3 string buffers), 3 capture drops, 1M C calls at
  2.586 / 2.800 / 2.735 ns/call (3 runs). The Box clone is a *deep clone*
  requiring `Clone` captures — "not a general implementation of
  `Handler::clone`" (design-a §5).
- `Rc<dyn Fn(u64)>`: 4 allocs / 4 frees (2 Rc cells + 2 string buffers),
  2 capture drops, 1M C calls at 3.289 / 3.152 / 3.588 ns/call. Clone is a
  local refcount increment; replacement cannot drop the first capture while
  its clone remains (design-a §5).
- Both admit the `!Send` capture (`Rc<Cell<..>>`); neither was tested across
  threads (nor should a local handler be). No sanitizer/leak check was
  performed (Valgrind not installed); the results "do not satisfy the
  required generated-C path" (design-a §5) — hence INCOMPLETE.

**Design-b (C-generated, `reports/PHASE_09_9B2_DESIGN_B_REPORT.md` §5):**

- Current path enumerated from real `nexa build --emit c` output (§4.1–§4.4):
  stored `env` is `&(stack local)`; `nx_ui_thunk` is 24 bytes
  (`fn`/`env`/`env_size`); `nx_fn_closure_N` signatures are per-closure
  typed, not a uniform ABI (§4.2); env structs use natural C layout (§4.3).
- Option A (Box-style, §5.1): 1 alloc/create (env block), 2 allocs/clone
  (deep clone), 2 frees/drop; 1M calls at 4.009 / 3.947 / 5.894 ns/call;
  ASan/LSan clean on normal scenarios; invoke-after-replace/drop is
  heap-use-after-free under ASan; `Handler::clone` impossible for
  non-`Clone` captures.
- Option B (Rc-style, §5.2): 1 alloc/create (hdr+env inline), 0 allocs/clone;
  0 frees/first release, 3 frees/final; 1M calls at 4.883 / 4.847 / 4.895
  ns/call; ASan/LSan clean; **reentrant replacement during call works**
  (temporary retain, measured); invoke-after-final-release via raw stale
  copy is heap-use-after-free under ASan.
- Option C (handle table + gen, §5.3): 1 alloc/create (env; table growth
  amortized, 1 growth allocation for the whole run), 0 allocs/clone; 0
  frees/first release, 3 frees/final; 1M calls at 5.238 / 5.133 / 5.157
  ns/call; ASan/LSan clean; **invoke-after-replace/drop is a detected panic
  + abort (exit 134), no memory error under ASan**; non-Copy capture
  move/drop accounting exactly-once in every scenario (S1 3/3, S2 5/5).
- Comparison table (§5.4) and ownership ABI summary (§5.5) cover all three
  options across the 9B.0 §7/§8 dimensions (memory lifecycle, FFI safety,
  call overhead, Send/Sync, no-alloc). Recommendation (§6): Option C
  primary, Option B fallback, Option A rejected — the evidence this ADR
  records.

## Revisit Criteria

- **Send/Sync classification becomes complete** and requires `Send` bounds on
  handlers (or worker transfer of handlers) — a separate Core session; this
  ADR's UI-executor confinement would need revision, not silent widening.
- **No-alloc becomes a requirement** (e.g. an allocator-free profile needs
  escaping handlers) — none of the three measured options provides no-alloc
  for capturing handlers; a bounded/preallocated table would need a new
  design.
- **A cheaper representation with the same safety is demonstrated** — e.g. a
  generation-checked scheme with lower per-call cost than the table lookup,
  or a measured profile showing the ~1 ns/call difference is material for a
  real workload (design-b timing is exploratory: no pinning/warmup/variance
  analysis).
- **Capture-cycle leaks become a correctness requirement** rather than a
  documented limitation — would need cycle-breaking at unmount or a
  different ownership scheme.
- **Backend ABI changes** (per 9B.0 §7 revisit clause) — e.g. a future
  backend where the handle table cannot be the dispatch path.
