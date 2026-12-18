# Nexa Phase 09 9B.2-design-b Report — C-Generated Handler Prototype

**Date:** 2026-12-18
**Branch:** `arena/2bb32e4e-nexa` (active; base `1ff117252ef9feccf2c99f8b0d2e2c40eb05c54a`)
**Nature:** Design + prototype only. All prototypes are throwaway C in
`/tmp/nexa-erased-proto-c/` and are **not** committed. No workspace code,
runtime, codegen, parser, sema, or HIR changes.

## 1. Executive Summary

The C-generated handler path was enumerated from real compiler output and
prototyped for **three** ownership options in hand-written C that mimics what
codegen would emit: **A — owned heap env ("Box-style")**, **B — refcounted
shared env ("Rc-style")**, and **C — handle table + generation + per-entry
refcount** (C added here; it was not prototyped in design-a). All three work
from the C-generated path; none is fundamentally broken. Each prototype was
built, exercised (create/invoke, non-Copy move, clone, replace, drop,
invoke-after-replace/drop, and for B a reentrant replacement during call),
measured (allocations per operation, 1M invocations × 3 runs), and run under
ASan+LSan.

Key findings: (1) today's emission stores `&stack_local` in `nx_ui_thunk.env`
and the runtime copies only the thunk — the current stored env is a borrowed
pointer that would dangle if invoked; (2) the raw `nx_fn_closure_N` signature
is per-closure typed and is **not** a uniform call ABI — a per-closure erase
adapter emitted at creation is required (same technique as 9B.1b's `with`
adapter, but stored and escaping); (3) only Option C makes
invoke-after-replace/drop a **detected panic** (ADR-0005 abort) instead of UB;
(4) Option A cannot implement `Handler::clone` for non-`Clone` captures and
needs a drop-deferral rule for reentrant replacement; (5) measured call
latency differs by <1.5 ns/call between options — the decision is about
ownership safety, not speed.

**Recommendation:** carry **Option C (handle table + generation + per-entry
retain/release)** forward as the primary candidate and **Option B (Rc-style)**
as the compatible fallback; reject Option A. No ADR is written and
OQ-UI-16 remains OPEN (both are design-c).

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

- Step 0 (current C-generated path enumeration): complete, from real
  `nexa build --emit c` output of a compiled handler program.
- Step 1 (C-generated prototypes): 3 options built and measured (≥2 required,
  the 2 design-a options included). Limitations in §12.
- Step 2 (recommendation): complete, evidence-based; no decision/ADR.
- Step 3 (report + commit): complete.

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)` (PyPI
  `arena-rust-toolchain[all]==1.97.0`, provisioned to `/tmp` per Section 0).
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`.
- `cargo build --offline -p nexa`: passed.
- `cargo test --workspace --lib --tests`: **710 passed / 0 failed / 0
  ignored** (sum over all 64 `test result:` lines, not the truncated tail).
- Baseline verified (710/0): **yes**. `reports/PHASE_09_9B2_DESIGN_REPORT.md`
  and `docs/ui/STATE_MODEL.md` present.
- C prototypes: GCC 12.2.0 (Debian 12.2.0-14+deb12u1). ASan/LSan verified
  working (`-fsanitize=address`, `ASAN_OPTIONS=detect_leaks=1`) before use.
  Valgrind is not installed (same as design-a); sanitizer runs cover the
  leak checks instead.
- Note: this checkout is a shallow clone (only `1ff1172` visible); the
  design-a session commit `44c577e` named in the prompt is not present
  locally. `reports/PHASE_09_9B2_DESIGN_REPORT.md` content is used as the
  design-a authority.

## 4. Step 0 — Current C-Generated Path Enumeration

Source of truth: a real compiled program. A package (`nexa.toml`
`[runtime] profile = "server"`) containing the standard V-01 Toggle
component (`Button(label: label, on_click: move |_| open.set(!open.get()))`)
was compiled with the workspace `nexa` driver: `nexa build --emit c`. Snippets
below are exact excerpts of that output (`/tmp/nexa-h-proto/out.c`, 1649
lines, throwaway).

### 4.1 What codegen emits for `Handler::new(closure)` today

```c
    _l30 = ((nx_cl_1){ .f0 = _l10 });        /* aggregate: captures into env */
    _l31 = _l30;
    nx_cl_1 _a10 = _l31;                      /* env is a STACK LOCAL */
    _l32 = nx_ui_handler_new((nx_ui_thunk){ .fn = (uint64_t)(uintptr_t)(nx_fn_closure_1), .env = (void *)&(_a10), .env_size = sizeof(struct nx_cl_1) });
```

The `nx_ui_thunk` initializer is
`(nx_ui_thunk){ .fn = (uint64_t)(uintptr_t)(nx_fn_closure_N), .env = (void *)&(expr), .env_size = sizeof(struct nx_cl_N) }`
for a capturing closure, and `.env = NULL, .env_size = 0u` for a closure with
no captures (`emit.rs::ui_thunk_expr`).

**Critical finding:** `.env` points at `&_a10`, a **stack local of the render
function**. `nx_ui_handler_new` copies only the 24-byte thunk struct
(`fn`, `env`, `env_size`) into its process-lifetime array
(`nx_ui_handler_rec { nx_ui_thunk thunk; }`); it does **not** copy the env
contents and installs no drop or call glue. The stored `env` pointer therefore
dangles as soon as the render function returns. This is survivable today
exactly because nothing ever invokes or drops the stored thunk (nxr_ui.h's
OQ-UI-16 comment) — but it is **not** a usable ownership ABI.

### 4.2 Mangled closure fn signature

From `nexa-mir/src/lower.rs::lower_closure_expr` (mangled name
`nx_fn_closure_N`) and the emitted C:

- With captures: `static nx_unit nx_fn_closure_1(nx_cl_1 * _l1, nx_t_ClickEvent_5 _l2);`
  — first parameter is `nx_cl_N *` (the env struct), then the event **by
  value**; the return is `()`'s C lowering (`nx_unit`; `bool` etc. for
  non-unit returns).
- No captures: `static bool nx_fn_closure_0(void);`.
- These are **per-closure typed signatures, not a uniform entry point**.
  Casting them to `uint64_t` (as the thunk does) does not make them
  interchangeable; dispatch must not call the raw `fn` field under a guessed
  signature.

### 4.3 Env struct layout

Emitted by `emit.rs::define_closure` as `struct nx_cl_N`, fields `f0`, `f1`,
… typed by `c_ty`; empty envs contain `uint8_t _zst`. In the Toggle capture
(`open` state handle, no other captures):

```c
struct nx_cl_1 {
    uint64_t f0;
};
```

`sizeof(nx_cl_1) == 8`, `_Alignof == 8` on this target (natural C layout;
size/alignment are whatever the captured field types produce). The
design-b prototypes use a richer env
`struct nx_cl_1 { nx_str f0; uint64_t f1; nx_sh *f2; }` — `sizeof == 32`,
`_Alignof == 8`, offsets 0/16/24 — to exercise a non-`Copy` owned capture.

### 4.4 Current `nx_ui_thunk` shape (nxr_ui.h)

```c
typedef struct {
    uint64_t fn;      /* generated closure entry cast to uint64_t */
    void *env;        /* &nx_cl_N local (or NULL) — NOT owned/copied */
    size_t env_size;  /* sizeof(struct nx_cl_N) */
} nx_ui_thunk;        /* sizeof == 24, _Alignof == 8 */
```

`nx_ui_handler_new` appends `{ thunk }` to a global array and returns its
1-based handle. Hooks store the same thunk per `(ctx, kind)`. Neither is
invoked or dropped.

### 4.5 What `Handler::call` would need to emit (hypothetical)

A `Handler<E>` call site knows **only `E`**, not the closure identity (the
closure is erased at `Handler::new`). Therefore the call ABI must be uniform
in `(erased env, event E)`, and the per-closure type glue must be emitted at
**creation**, where the closure is known — exactly the 9B.1b `with`-adapter
technique, except the adapter **escapes** into storage (that is the new part
OQ-UI-16 covers):

```c
/* NEW, per closure, emitted in the helper section (like _ui_with_adapter_N): */
static void _ui_call_adapter_N(void *env, void *ev) {
    nx_fn_closure_N((nx_cl_N *)env, *(E *)ev);   /* no-capture: fn(*(E*)ev) */
}
```

Call site: `nx_ui_handler_call(<handler>, &e)` → runtime resolves the stored
adapter and calls `adapter(env, &e)`. The raw `fn` cast in today's thunk
cannot serve this role.

### 4.6 What drop would emit (9B.4 future)

Today: nothing — "no deallocation" is explicit in nxr_ui.c; handlers and
hooks are never dropped. Drop needs per-closure field-wise drop glue (like
the registered `nx_drop_<MirTyId>` state glue):

```c
static void _ui_env_drop_N(void *env) {
    nx_cl_N *e = env;
    /* one field-drop per owned capture, e.g. nx_str_drop(&e->f0); */
}
```

plus runtime-side release of the owned env storage at replace/unmount/final
release. Per-option exact semantics: §5.

## 5. Step 1 — C-Generated Prototype Results

Location: `/tmp/nexa-erased-proto-c/` (throwaway, not committed):
`proto_common.h`, `opt_box.c`, `opt_rc.c`, `opt_handle.c`. Build/run:
`gcc -O2 -std=c11 <file> -o <out> && ./<out>` for behavior + latency;
`gcc -fsanitize=address -g` builds for ASan/LSan; `./<out> uaf` (A, B) or
`./<out> stale` (C) exercises invoke-after-replace/drop. Each prototype
mimics codegen output: generated env struct `nx_cl_N`, mangled closure fn
`nx_fn_closure_N`, per-closure erase/drop(/clone) glue, runtime handler
API, and the four operations (create, call, drop, replace). Captures model
design-a's: owned non-Copy `nx_str` (String), shared refcounted `nx_sh`
(`Rc<Cell<..>>`, `!Send` on the Rust side), and a `u64` state handle;
events are `uint64_t` accumulated through the full call path.

Correctness scenarios common to all three: **S1** create + invoke receives
correct env and event; **S2** non-Copy capture move/drop accounting (each
capture destroyed exactly once, allocator balanced); **S3** replace (old
dropped per option's rules, new invoked) including an outstanding clone
surviving replacement (STATE_MODEL §3.1/§7.1); **S4** drop/unmount frees env;
**S5** invoke-after-replace/drop (documented per option). Option B adds a
**reentrant replacement during call** scenario; Option C's S5 is the stale
handle panic. Allocation counts come from a wrapping allocator and cover the
handler-operation window (capture construction is codegen-level and counted
only where an operation allocates).

### 5.1 Option A — Owned heap env ("Box-style")

Hand-written C sketch (the ABI in `opt_box.c`):

```c
typedef void (*nx_ui_erased_call)(void *env, void *ev);
typedef void (*nx_ui_erased_drop)(void *env);
typedef void (*nx_ui_erased_clone)(void *dst, const void *src);
typedef struct {
    nx_ui_erased_call call;   /* per-closure adapter, NOT the raw fn */
    nx_ui_erased_drop drop;   /* NULL if env has no owned fields */
    nx_ui_erased_clone clone; /* NULL if captures are not Clone */
    void *env;                /* heap-owned nx_cl_N copy (NULL = no captures) */
    size_t env_size;
} nx_ui_handler_box;          /* sizeof 40, align 8: 0/8/16/24/32 */
```

- **Create** (`Handler::new` emission): build env local, then
  `nx_ui_handler_box_new(_ui_call_adapter_N, &env_local, sizeof(nx_cl_N), _ui_env_drop_N, _ui_env_clone_N)`
  → 1 `malloc`, `memcpy` env (local is moved-from; its drop must be
  suppressed, same convention as `nx_ui_state_write_drop`).
- **Call** (`Handler::call` emission): `nx_ui_handler_box_call(h, &e)` →
  `h.call(h.env, &e)`.
- **Clone** (`Handler::clone` emission): deep clone — 1 `malloc` + field-wise
  clone glue (imposes `Clone` on captures).
- **Replace**: `nx_ui_handler_box_drop(&old); old = new;` — old env dropped
  and freed immediately.
- **Drop (unmount)**: drop glue on env, then free env.

Results:

- Create + invoke: works; env string/cell and event values verified. ASan
  clean. (Scenario allocs 3/3 balanced incl. capture allocations.)
- Non-Copy capture move: works — capture destroyed exactly once on drop;
  allocator balanced in every scenario (S1 3/3, S2 5/5, S3 7/7).
- Replace: works — old capture dropped exactly once, new handler invoked;
  the pre-replace deep clone keeps its own env copy and runs the old capture.
- Drop: works — env block and captures freed (`g_env_blocks` returns to 0).
- Invoke-after-replace/drop (stale copy of the value, as a stored dispatch
  entry): **UB** — ASan reports
  `heap-use-after-free ... READ of size 8 ... in nx_fn_closure_1`. Without
  ASan, silent corruption.
- Memory: **allocs per create 1** (env block); **per clone 2** (env block +
  cloned string buffer); **frees per drop 2** (capture buffer + env block);
  replace = 2 frees + 1 alloc (+ new captures). No-alloc only for
  capture-less handlers (`env == NULL`).
- Latency (1M uniform invocations, O2, ns/call, 3 runs):
  **4.009 / 3.947 / 5.894** (first session run 5.039 / 4.068 / 3.977).
- ASan/LSan (`detect_leaks=1`): **clean** on all normal scenarios.
- Failure modes: (a) `Handler::clone` requires `Clone` captures — non-`Clone`
  captures make the handler un-clonable, a language restriction the spec does
  not impose; (b) reentrant replacement from inside a handler call frees the
  env under the running call unless the runtime adds a drop-deferral rule
  (not modeled); (c) use-after-replace/drop is UB.

### 5.2 Option B — Refcounted shared env ("Rc-style")

Hand-written C sketch (the ABI in `opt_rc.c`):

```c
struct nx_ui_rc_hdr {
    size_t refs;
    nx_ui_erased_call call;
    nx_ui_erased_drop drop;
    size_t env_size;
    /* nx_cl_N env bytes follow inline at a fixed aligned offset (32) */
};
typedef struct { nx_ui_rc_hdr *blk; } nx_ui_handler_rc;  /* sizeof 8 */
```

- **Create**: 1 allocation (header + inline env, `memcpy` of the moved env).
- **Call**: `refs++` temporary retain → `blk->call(env, ev)` → release the
  temporary. The temporary retain is mandatory: a handler may cause a commit
  that replaces/drops itself during its own call.
- **Clone**: `refs++` (0 allocations). Both values share the env; identity
  and shared-state captures behave like `Rc`.
- **Replace**: release old (refcount drop; env freed only at final release
  when outstanding clones exist), install new.
- **Drop (unmount)**: release; final release runs drop glue and frees.

Results:

- Create + invoke: works; same env/event checks as A. ASan clean.
- Non-Copy capture move: works — exactly-once destructor counts (S1 3/3,
  S2 5/5, S3 5/5 balanced).
- Replace: works — old env survives while a clone is held and is dropped at
  final release; new handler invoked; surviving clone still runs the old
  capture after replacement (requirement: previous handlers survive until
  replacement commits, including outstanding clones).
- **Reentrant replacement during call: works** — the handler replaced its own
  stored slot mid-call (drop + install); the temporary retain kept the env
  alive until the call returned; destructors fired exactly once afterwards.
  This is the scenario design-a could not test; it is the B/C dispatch rule.
- Drop: works — block freed at final release (`g_blocks` returns to 0).
- Invoke-after-final-release (stale raw copy of `blk`): **UB** — ASan reports
  `heap-use-after-free ... in nx_ui_handler_rc_call` (the `refs++` reads the
  freed header). If *all* copies are refcounted handles this cannot happen;
  raw stale copies (e.g. an old dispatch-index entry) are the hazard.
- Memory: **allocs per create 1** (hdr+env); **per clone 0**; **frees per
  drop: 0 (first release) / 3 (final: string + cell + block)**; replace = 0
  frees + 1 alloc when a clone holds the old (else 3 frees + 1 alloc).
- Latency (1M, O2, ns/call, 3 runs): **4.883 / 4.847 / 4.895**.
- ASan/LSan: **clean** on all normal scenarios.
- Failure modes: (a) capture cycles (a handler capturing a clone of itself
  via state) leak — the refcount never reaches 0 (documented, not measured;
  A and C share the hazard via entry refs); (b) raw stale copies are UB —
  safety depends on every stored reference going through retain/release;
  (c) `!Send` cannot be typed in C; confinement to the UI executor is a
  runtime rule (STATE_MODEL §7.1).

### 5.3 Option C — Handle table + generation + per-entry refcount (added)

Not prototyped in design-a; added because the current runtime already
returns 1-based table handles from `nx_ui_handler_new`, making this the
smallest delta from today's shape. Hand-written C sketch (the ABI in
`opt_handle.c`):

```c
typedef struct { uint32_t idx; uint32_t gen; } nx_ui_href; /* one u64 */
typedef struct {
    nx_ui_erased_call call;
    nx_ui_erased_drop drop;
    void *env;                /* heap-owned nx_cl_N (malloc per handler) */
    size_t env_size;
    uint32_t gen;
    size_t refs;
    bool live;
} nx_ui_hslot;                /* sizeof 56, align 8: 0/8/16/24/32/40/48 */
```

- **Create**: table slot (reuses dead slots; growth is amortized, capacity
  doubling — allocated as process-lifetime arena infra, counted separately)
  + 1 `malloc` for the env. `Handler<E>` value = packed `(idx, gen)` u64.
- **Call**: lookup → `live && gen == s->gen` check → temporary retain →
  adapter call → release. A stale handle (entry fully released, gen bumped)
  is **detected**: `panic: handler call after replace/drop (stale handle)`
  then `abort()` (ADR-0005).
- **Clone**: `refs++` (0 allocations); clones survive replacement because the
  entry is not released until final release.
- **Replace**: release old entry (env dropped/freed at refs 0, `live=false`,
  `gen++`), install new.
- **Drop (unmount)**: release; same final-release rule.

Results:

- Create + invoke: works; same checks. ASan clean.
- Non-Copy capture move: works — exactly-once destructors (S1 3/3,
  S2 5/5 balanced).
- Replace: works — surviving clone holds the entry; old capture dropped at
  final release; new handler invoked.
- Drop: works.
- Invoke-after-replace/drop (stale handle): **detected panic + abort**,
  exit code 134, **no memory error** under ASan (the run prints the panic
  message and dies cleanly). This is the only option where the §7.1
  "must not be called after removal" contract is *enforced* rather than
  merely violated as UB. (The runtime-owned event payload should be dropped
  before the panic per §7.1; the prototype documents this rule — u64 events
  carry no drop glue.)
- Memory: **allocs per create 1** (env) + amortized table growth (1 growth
  allocation for the whole run); **per clone 0**; **frees per drop: 0
  (first) / 3 (final)**; replace = 0 frees + 1 alloc (entry reuse).
- Latency (1M incl. lookup + gen check, O2, ns/call, 3 runs):
  **5.238 / 5.133 / 5.157**.
- ASan/LSan: **clean** on all normal scenarios.
- Failure modes: (a) table growth needs a capacity policy (doubling used
  here; a bounded profile would preallocate); (b) a stale handle is only
  *detected* if the call goes through the checked entry point — raw entry
  pointers must never leak to generated code; (c) capture cycles leak the
  entry (same as B); (d) `gen` must not wrap in practice (u32).

### 5.4 Comparison table (dimensions matched to design-a)

| Dimension | A — Box-style (owned env) | B — Rc-style (shared env) | C — Handle table + gen |
|---|---|---|---|
| Allocations / create | 1 (env block) | 1 (hdr+env inline) | 1 (env; table growth amortized) |
| Allocations / clone | 2 (deep clone) | 0 (retain) | 0 (retain) |
| Frees / drop | 2 | 0 first / 3 final | 0 first / 3 final |
| Replace (old→new) | 2 frees + 1 alloc (old gone immediately) | 0 frees + 1 alloc (old kept if cloned) | 0 frees + 1 alloc |
| Capture drops (destructor counts) | exactly once each | exactly once each | exactly once each |
| 1M calls (ns/call, 3 runs, O2) | 4.009 / 3.947 / 5.894 | 4.883 / 4.847 / 4.895 | 5.238 / 5.133 / 5.157 |
| Invoke after replace/drop | **UB** (ASan heap-use-after-free) | **UB** for raw stale copies (ASan heap-use-after-free) | **detected**: panic + abort (exit 134) |
| Reentrant replace during call | needs drop-deferral rule (not safe as modeled) | **safe** (temporary retain, measured) | **safe** (temporary retain, same rule) |
| `Handler::clone` with non-`Clone` captures | **impossible** (deep clone needs `Clone`) | works (retain) | works (retain) |
| ASan+LSan (normal runs) | clean | clean | clean |
| No-alloc possible | only for capture-less | only for capture-less | only for capture-less (table preallocated) |
| Send/Sync | C types cannot enforce; UI-executor confinement is a runtime rule | same; refcount is not atomic (correct for `!Send`) | same; entry table is UI-executor-local |
| Property storage fit | struct value (16–40 B) in props | pointer value (8 B) | u64 handle (fits today's `nx_ui_prop.v.handle`) |

Timing is exploratory (full call path incl. adapter indirection and
black-box accumulation; no warmup/pinning/variance analysis); the ~1 ns
spread is not a decision-grade performance difference.

### 5.5 Ownership ABI summary (the design-b deliverable)

| Rule | A — Box | B — Rc | C — Handle |
|---|---|---|---|
| Env owner | handler value (unique) | shared block (refcount) | table entry (refcount) |
| Env created | malloc + memcpy at `Handler::new` (env local moved-from) | malloc(hdr+env) + memcpy at `Handler::new` | malloc + memcpy at `Handler::new` |
| Env freed | on value drop/replace (immediate) | at final release (refs 0) | at final release (refs 0) |
| Drop on replace | immediate | release old; final release drops | release old entry; gen++ at free |
| Drop on unmount | drop glue + free | release; final drops | release; final drops |
| Clone semantics | deep copy (new identity) | shared identity, retain | shared entry, retain |
| Call after replace/drop | UB | UB (raw copy) / safe (refcounted only) | panic+abort (detected) |
| Reentrant replace | unsafe without deferral | safe (retain across call) | safe (retain across call) |
| Event ownership | runtime creates/owns E; adapter moves E into closure | same | same; on stale rejection runtime must drop E before panic |

Struct layouts measured on this target (x86-64, GCC 12):
`nx_ui_handler_box` 40 B/align 8 (call 0, drop 8, clone 16, env 24,
env_size 32); `nx_ui_rc_hdr` 32 B/align 8 (refs 0, call 8, drop 16,
env_size 24; env inline at 32), `nx_ui_handler_rc` 8 B; `nx_ui_href` 8 B
(2×u32), `nx_ui_hslot` 56 B/align 8 (call 0, drop 8, env 16, env_size 24,
gen 32, refs 40, live 48). Env structs use natural C layout of their field
types (`nx_cl_1` 32 B/align 8 here; 8 B for the real Toggle capture).

## 6. Step 2 — Recommendation

- **Option(s) to carry forward:** **Option C (handle table + generation +
  per-entry retain/release)** as primary, **Option B (Rc-style shared
  env)** as the compatible fallback. Both share the retain/release +
  temporary-retain dispatch core; C adds generation-checked indirection.
- **Rationale (measured evidence):**
  - Only C makes invoke-after-replace/drop a **detected contract violation**
    (panic+abort, exit 134, ASan-clean) instead of UB — the STATE_MODEL §7.1
    "must not be called after removal" contract is enforceable, not just
    aspirational. A and B produce heap-use-after-free under ASan.
  - C and B implement `Handler::clone` for **non-`Clone` captures** (retain,
    0 allocations); A cannot without imposing a `Clone` bound the language
    does not have.
  - C and B survive reentrant replacement during call under the measured
    temporary-retain rule; A needs an additional drop-deferral mechanism.
  - Latency differences are immaterial (A ~4.0, B ~4.9, C ~5.2 ns/call at
    O2; all include the full call path). The extra ~0.3–1.2 ns for C is the
    lookup + generation check that buys detection.
  - C is the smallest delta from today's runtime (`nx_ui_handler_new`
    already returns a 1-based table handle; `nx_ui_prop.v.handle` already
    stores u64). B's 8-byte pointer value would need a new property
    representation; A's 40-byte struct value more so.
  - C's table growth matches the existing arena style (process-lifetime
    arrays today), and dead-slot reuse bounds growth.
- **Alternatives rejected (why):**
  - **A — Box-style:** deep-clone `Handler::clone` forces `Clone` captures
    (rejects valid programs), immediate drop on replace is unsafe under
    reentrant commits without a deferral rule, and use-after-replace is UB.
    Its only win — immediate reclamation — is not required by any §7/§14
    requirement.
  - **Arena + generated thunk** (the STATE_MODEL §14 third candidate, not
    prototyped in either design session): it converges to C's entry table
    once independent clone/replacement/unmount lifetimes are required; a
    process-lifetime arena alone cannot reclaim per-handler envs. No
    separate prototype was needed after C demonstrated reclaimable entries.
- **Caveats for 9B.2-impl:**
  1. Codegen must emit per-closure **erase adapter** (`_ui_call_adapter_N`),
     **drop glue** (`_ui_env_drop_N`), and (only if a deep-clone path is ever
     kept) clone glue. The raw `nx_fn_closure_N` u64 cast in
     `ui_thunk_expr` is not a call ABI.
  2. Creation must **move** the env into owned storage and mark the codegen
     local moved-from (suppress its drop) — the current `.env = (void *)&(expr)`
     stack-pointer emission must change. Mirror `nx_ui_state_write_drop`'s
     convention.
  3. **Temporary retain across dispatch** is mandatory (B's S3/C's rule);
     without it, a handler that triggers its own replacement is UB.
  4. Event ownership: the runtime owns the event payload (§7.1); on stale
     rejection it must drop the event before panicking. The prototype
     documents this; 9B.2-impl must implement it.
  5. `!Send`/`!Sync` cannot be expressed in C; the runtime must confine
     handler storage and dispatch to the UI executor. Non-atomic refcounts
     are correct under that rule and must not be "fixed" to atomic without
     a concurrency decision.
  6. Capture cycles (handler capturing a clone of itself, e.g. via state)
     leak under both B and C; document as a known limitation (same class as
     `Rc` cycles) or add cycle-breaking at unmount later.
  7. Generation `u32` must not wrap; reuse dead slots (as prototyped) or
     widen.
  8. Async handlers (`Future<()>`) remain a separate spawn path (§7.1) and
     are out of scope of this ABI.

## 7. Spec Corrections Made

None. This session produced evidence only; `docs/ui/STATE_MODEL.md`,
`docs/ui/UI_LANGUAGE.md`, and all ADRs are untouched. OQ-UI-16 stays OPEN.

## 8. Commits Created

| Message | Files | Content |
|---|---|---|
| `docs(ui): OQ-UI-16 C-generated path enumeration (Step 0)` | `reports/PHASE_09_9B2_DESIGN_B_REPORT.md` | §4 baseline of this report |
| `docs(ui): OQ-UI-16 C-generated prototype results` | `reports/PHASE_09_9B2_DESIGN_B_REPORT.md` | complete report (Steps 1–3) |

Prototype code in `/tmp/nexa-erased-proto-c/` is deliberately **not**
committed (throwaway per the session contract). Hashes are in `git log`; a
report cannot embed its own hash.

## 9. What Was NOT Done

- No ADR-0020 (design-c) and no OQ-UI-16 resolution (design-c).
- No workspace code changes: runtime, codegen, parser, sema, HIR untouched;
  the 710/0 baseline is unchanged.
- The event-drop-on-stale path is documented but not implemented in full
  (u64 events carry no drop glue in the prototype).
- Capture-cycle leak is documented, not measured (a dedicated leak test would
  need a cycle-creating program).
- Timing is exploratory: no CPU pinning, warmup, or variance analysis;
  ASan builds are not timed for comparison.
- Cross-thread transfer was not tested and should not be: handlers are
  UI-executor-local (`!Send`) by design (X-29 unchanged).
- Async-handler (`Future`) spawning is out of scope.
- Valgrind is not installed; ASan+LSan (`detect_leaks=1`) provided the
  leak/UB evidence instead.

## 10. Handoff to 9B.2-design-c

- **What design-c needs:** design-a findings (Rust-host `Box<dyn CloneFn>`
  vs `Rc<dyn Fn>`, commit `44c577e` per the session prompt; report file
  `reports/PHASE_09_9B2_DESIGN_REPORT.md` is the content authority) plus
  this session's C-generated evidence (§4 current path, §5 three measured
  prototypes + ownership ABI, §6 recommendation). Together they satisfy the
  9B.0 §7/§8 prototype plan ("C-generated and Rust-host paths", ≥2 options,
  non-Copy owned capture, clone/replacement/invocation/unmount/drop, `!Send`,
  memory/latency/FFI/Send-Sync dimensions).
- **Is design-c UNBLOCKED? yes.** The evidence base for the ADR decision is
  complete: both backend directions are measured and the ownership ABI for
  each surviving option is documented.
- **Recommended first task for design-c:** write ADR-0020 selecting the
  handler representation (recommended: Option C primary, B fallback, per §6),
  resolve OQ-UI-16 accordingly (STATE_MODEL §14/§19 updates), and record the
  §6 caveats as the 9B.2-impl contract. Design-c decides; it should not need
  further prototyping unless it rejects both surviving options.

## 11. Next Session Handoff (9B.2-design-c)

- Re-provision the toolchain per Section 0 (`/tmp` scratch does not persist);
  verify prior status by **file content** (this clone is shallow — `44c577e`
  is not a local object).
- Re-run the baseline before any edits; expect 710/0.
- Prototypes will be gone from `/tmp`; §4/§5 of this report contain the
  material results. If design-c wants to re-verify, the report's snippets
  and method are sufficient to rebuild them.
- Stay on the current branch; do not touch frozen parser/sema/HIR.
- Do not implement the chosen representation (9B.2-impl) in design-c's
  session beyond the ADR + OQ resolution + spec updates.

## 12. Final Honest Assessment

All required deliverables are complete: the current C-generated path is
enumerated from real compiler output (including the previously unrecorded
finding that today's stored `env` points at a render-function stack local),
three ownership options — the two design-a options plus the handle table —
were built, verified, and measured on the C-generated path under ASan/LSan,
and each has a complete ownership ABI and a recommendation. The evidence
supports a decision in design-c without further prototyping. Limitations are
real but bounded: timing is exploratory, cycle leaks and event-drop-on-stale
are documented rather than measured, and C cannot type-enforce `!Send`. No
claim is made that any option is implemented — OQ-UI-16 remains OPEN until
design-c's ADR.
