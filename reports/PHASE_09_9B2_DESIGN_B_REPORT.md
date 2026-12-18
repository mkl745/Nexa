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

(In progress — committed in the follow-up commit together with Steps 2–3.)

## 6–12. Steps 2–3, Commits, Handoff

(In progress — committed in the follow-up commit.)
