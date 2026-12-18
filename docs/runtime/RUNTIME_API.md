# Runtime API

Status: **implemented** (`runtime/nexa-runtime-core`, crate `nexa-runtime-core`,
37 tests: 21 lib + 15 lifecycle + 1 doc-example mirror). Everything below is
exported from the crate root and exercised by the tests named at the end of this
document. Anything *not* listed here does not exist yet — see [Limits](#limits).

There are two runtimes in the tree, and they are not the same thing:

| Layer | What it is | Who uses it |
| --- | --- | --- |
| **C runtime** (`runtime/nxr-core`) | A header-only `static` `nx_*` helper set plus a small lifecycle unit (`nxr_runtime.c`) that compiler-emitted C links against. | Programs produced by `nexa build` / `nexa run`. |
| **Rust runtime core** (`nexa-runtime-core`) | Process-level lifecycle, module graph, resource ledger, metrics, diagnostics and error model for hosted services. | `nexa-async`, `nexa-net`, `nexa-http`, `nexa-db`, `nexa-platform`, `nexa-server`. |

The C layer is the ABI the compiler targets. The Rust layer is the platform a
service is built on. Phase 08 implements both; it does **not** merge them (no
Rust → C callback bridge and no C → Rust embedding API exist).

## Scope of Async Runtime

Nexa's async runtime provides **task-level concurrency**, not I/O-level async.
`nexa-runtime-core` owns lifecycle; `nexa-async` owns tasks. Neither performs
I/O.

Provided:

- Tasks, spawn, cancel, join, channels, timers
- Blocking task isolation (blocking I/O runs in dedicated threads)
- Structured shutdown

Not provided (and not claimed):

- Async I/O (epoll, kqueue, readiness, non-blocking sockets)
- Reason: epoll/kqueue require libc/unsafe, restricted to three audited
  crates by policy (see ADR-0018 §1 and ADR-0019)
- Consequence: all I/O is blocking, executed thread-per-connection
- Documented envelope: keep-alive to 32 clients; connection-per-request
  to ~8 clients (see ADR-0018 §2)
- Async I/O is a future milestone requiring a policy change

Equivalently: a `nexa-http` handler may be declared `async` and is driven by
`AsyncRuntime::block_on`, but the socket read underneath it is a blocking
`read(2)` on a worker thread — the `async` keyword schedules the *handler*, it
does not make the socket non-blocking. See
[`ASYNC_MODEL.md`](ASYNC_MODEL.md#scope-of-async-runtime).

## C runtime contract (compiler target)

Generated C code calls `nx_*` helpers declared in `runtime/nxr-core/nxr_core.h`:
checked arithmetic (`nx_add_*`, `nx_div_*`), string helpers, allocation helpers,
printing and `nx_drop_*` destructor calls. `compiler/nexa-codegen-c` emits those
calls; the contract is verified by the compiler crate's own tests plus a
standalone C test.

`nxr_runtime.h` adds explicit hosted lifecycle hooks:

```sh
cc -std=c11 -Wall -Wextra -Werror runtime/nxr-core/nxr_runtime.c \
  runtime/nxr-core/test_runtime.c -o /tmp/nxr-runtime-test
/tmp/nxr-runtime-test
```

`nx_runtime_init` has no static constructor, installs no signal handlers, and is
a process singleton — it is not a restartable or multi-tenant context. Resource
adapters pair `nx_runtime_resource_acquire`/`_release`; shutdown rejects live
resources instead of leaking them silently. `max_allocation` and diagnostics
counters are *recorded metadata*: the C allocator does **not** enforce a byte cap
today, and this document does not claim it does.

Verified on 2026-12-17: the command above compiles clean with
`-Wall -Wextra -Werror` and the test binary exits 0.

### UI state ABI (`runtime/nexa-ui/nxr_ui.h`)

The `nxr-ui` C runtime stores each `ui::State<T>` slot as opaque, size-checked
byte storage. The compiler emits these operations against it
(docs/ui/STATE_MODEL.md §2–§3):

| Operation | C ABI | Notes |
| --- | --- | --- |
| slot creation | `nx_ui_state_slot(ctx, ordinal, size)` + `nx_ui_state_is_fresh` | one fresh-guarded initializer run per `(instance, ordinal)` |
| `get` | `nx_ui_state_read(state, &out, size)` | value copy; `T: Copy` required by the model |
| `set` | `nx_ui_state_write(state, &value, size)` | move-in; `()` result |
| `replace` | read-then-write: `nx_ui_state_read(state, &old, size)` then `nx_ui_state_write(state, &new, size)` | returns the previous value (`old`), stores `new` |
| `with` | `nx_ui_state_with(state, sizeof(T), adapter, env, &out)` | synchronous typed closure adapter; returns the closure's `R` |
| `update` | `nx_ui_state_update(state, sizeof(T), adapter, env)` | exclusive in-place access; unit result |

```c
typedef void (*nx_ui_update_adapter)(void *env, void *slot);
int64_t nx_ui_state_update(uint64_t state, size_t size,
                           nx_ui_update_adapter adapter, void *env);
```

The mutable adapter casts `slot` to `T *` and runs inline once. Neither
pointer may escape. `env` follows the same convention as `with`. Zero means
success; invalid handle, size or callback returns nonzero and generated code
panics. Reentrancy violations panic directly, not via status.

Under STATE_MODEL §3.2, while `update` is active, same-slot `get`, `get_clone`
(when available), `with`, `set`, `replace` and `update` MUST panic. Other slots
remain accessible. Panic aborts without rollback. Rust `State<T: Copy>::update`
holds a mutable `RefCell` borrow throughout the `FnMut(&mut T)` call.

`nx_ui_with_adapter` is `void (*)(void *env, void *slot, void *out)`. The
adapter receives the borrowed payload at `slot` and writes the owned result at
`out`; capturing closures receive their generated environment at `env`, while
non-capturing closures pass `NULL`. The adapter is invoked inline and is never
stored or dispatched through `nx_ui_thunk`.

`State::replace` adds no new ABI entry point: codegen emits the read into a
distinct C temporary and then the write, so the previous value survives the
store and the expression result is an independent value copy
(docs/ui/STATE_MODEL.md §3.1–3.2). Both helpers reject a size mismatch with a
runtime panic.

**Scope: `T: Copy` only.** `get`, `set`, `replace`, `update`, and `with` are implemented for
`Copy` payloads, where the byte representation and synchronous borrows
are sound. Frozen sema registers these methods without a `T: Copy` bound
(STATE_MODEL §3.1 leaves the full-version bound unconstrained), so codegen
enforces the scope: a non-`Copy` payload is rejected with `E0920` rather than
emitted as a bytewise operation that would alias ownership. Non-`Copy`
payloads need typed ownership, drop and clone glue in the ABI and are **not**
implemented. `get_clone` remains out of scope; neither `with` nor `update` does not use general `nx_ui_thunk` dispatch.

During `with`, nested reads and nested `with` calls on the same slot are
allowed. A `set`, `replace`, or `update` reaching the same slot while its adapter is
active panics as forbidden reentrancy; writes to other slots remain permitted.
The Rust mirror is `State<T: Copy>::with`, which holds a shared `RefCell`
borrow for the synchronous closure and has the same same-slot write behavior.

## Rust runtime core

### Lifecycle

```rust
pub struct Runtime { /* private */ }

impl Runtime {
    pub fn new(config: RuntimeConfig) -> Result<Runtime, RuntimeError>;
    pub fn register_module(&self, module: Arc<dyn Module>) -> Result<(), RuntimeError>;
    pub fn start(&self) -> Result<(), RuntimeError>;
    pub fn shutdown(&self, force: bool) -> Result<ShutdownReport, RuntimeError>;

    pub fn state(&self) -> RuntimeState;
    pub fn profile(&self) -> RuntimeProfile;
    pub fn name(&self) -> &str;
    pub fn config(&self) -> &RuntimeConfig;
    pub fn is_ready(&self) -> bool;
    pub fn last_error(&self) -> Option<String>;

    pub fn resources(&self) -> &Arc<ResourceRegistry>;
    pub fn metrics(&self) -> &Metrics;
    pub fn modules(&self) -> &ModuleRegistry;
    pub fn track(&self, class: ResourceClass, bytes: u64) -> Result<ResourceGuard, RuntimeError>;
    pub fn diagnostics(&self) -> Diagnostics;
}

pub fn start_runtime(config: RuntimeConfig) -> Result<Runtime, RuntimeError>;
```

`RuntimeState` moves `Created → Starting → Running → Stopping → Stopped`, with
`Failed` reachable from `Starting`/`Running` when a start or stop hook fails.
Transitions are guarded: double `start`, `start` after `shutdown`, and
`shutdown` before `start` are rejected with `ErrorKind::Lifecycle` rather than
being ignored.

`shutdown(force)`:
1. stops modules in reverse start order,
2. reports residual resources,
3. fails with `ErrorKind::ResourceLimit` when resources are still live **unless**
   `force` is set (then `ShutdownReport::forced` is true),
4. returns the elapsed time.

### Configuration

```rust
pub struct RuntimeConfig {
    pub name: String,
    pub profile: RuntimeProfile,      // Core | Service | Tool (see below)
    pub resources: ResourceLimits,
    pub shutdown_grace: Duration,     // default 500 ms
    pub diagnostics: bool,            // default false
    pub panic_policy: PanicPolicy,    // Isolate (default) | Propagate
}
```

Builders: `with_name`, `with_profile`, `with_resources`, `with_shutdown_grace`,
`with_panic_policy`; `validate()` rejects a zero grace window, worker counts of
zero and inconsistent limits. `RuntimeProfile` is the *core* profile
(`core`/`service`/`tool`), which is a different axis from the deployment
profiles in [`PROFILES.md`](PROFILES.md).

`PanicPolicy::Isolate` catches a panic inside a module/task boundary and
converts it into `RuntimeError`; `Propagate` lets it unwind out of the process.
The runtime never claims panic *safety*: unwinding through FFI is undefined, so
`nexa-tls`/`nexa-db` never call back into Rust code from a signal or abort path.

### Modules

```rust
pub trait Module: Send + Sync {
    fn name(&self) -> &'static str;
    fn dependencies(&self) -> &'static [&'static str] { &[] }
    fn start(&self, ctx: &ModuleContext<'_>) -> Result<(), RuntimeError>;
    fn stop(&self, _ctx: &ModuleContext<'_>) -> Result<(), RuntimeError> { Ok(()) }
}

pub struct ModuleContext<'a> {
    pub runtime_name: &'a str,
    pub diagnostics: bool,
    pub shutdown_grace: Duration,
}

impl ModuleRegistry {
    pub fn register(&self, module: Arc<dyn Module>) -> Result<(), RuntimeError>;
    pub fn start_order(&self) -> Result<Vec<&'static str>, RuntimeError>;
    pub fn start_all(&self, ctx: &ModuleContext<'_>) -> Result<(), RuntimeError>;
    pub fn stop_all(&self, ctx: &ModuleContext<'_>) -> Result<(), RuntimeError>;
    pub fn entries(&self) -> Vec<ModuleEntry>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}
```

* Duplicate names and unknown dependencies are rejected at `register`/`start`.
* Cycles are detected and reported as `ErrorKind::ModuleInit` with the cycle
  path, not as a stack overflow.
* A failed `start` stops the modules that did start (in reverse order) and
  returns the original error; `FnModule::new(name, hook)` plus
  `.with_deps(..)`/`.with_stop(..)` covers the common case without a new type.

### Resource ledger

```rust
pub enum ResourceClass { Buffers, Connections, Tasks, Files, Strings, Handles, Memory }

pub struct ResourceRegistry { /* ... */ }
impl ResourceRegistry {
    pub fn new(limits: ResourceLimits) -> Self;
    pub fn into_shared(self) -> Arc<ResourceRegistry>;
    pub fn acquire(&self, class: ResourceClass, bytes: u64) -> Result<ResourceGuard, RuntimeError>;
    pub fn live(&self) -> usize;
    pub fn bytes(&self) -> u64;
    pub fn is_clean(&self) -> bool;
    pub fn snapshot(&self) -> ResourceSnapshot;
    pub fn uptime(&self) -> Duration;
}
```

`ResourceGuard` releases on `Drop`. `ResourceGuard::detached(class)` models a
resource the ledger cannot own (e.g. a handle created by a native library
before tracking existed) and is counted but never freed by the guard. This is
the honest shape: **there is no RAII wrapper for foreign handles** and the
ledger does not police the global allocator.

`ResourceSnapshot` exposes `live`, `bytes`, `peak_live`, `peak_bytes`,
`total_acquired`, `total_rejected` and per-class `ClassUsage`. Limits are
enforced at `acquire`: exceeding `max_live`/`max_bytes` returns
`ErrorKind::ResourceLimit` and increments `total_rejected`.

### Metrics and diagnostics

`Metrics` is a name-keyed counter/gauge store driven by atomics:
`incr(name, delta)`, `counter(name)`, `set_gauge(name, value)`, `gauge(name)`,
`counters_snapshot()`, `gauges_snapshot()`. Snapshots are sorted, so two dumps
can be diffed. `Diagnostics::render()` produces a deterministic multi-line block
(state, profile, uptime, modules, resources per class, metrics) used by
`nexa-platform` startup logs.

### Errors

```rust
pub enum ErrorKind {
    Config, ResourceLimit, Lifecycle, ModuleInit, ModuleShutdown, Timeout,
    Cancelled, Io, Network, Database, Internal,
}

pub struct RuntimeError { /* kind + message + context chain + source */ }
```

`RuntimeError::new/kind/message/context/flattened/is_configuration_failure`,
`with_context`, `with_source`, `From<std::io::Error>`, and the `ResultExt` trait
(`.context("...")`, `.kind_set(..)`). All lower crates map into this type, so a
single `ErrorKind` vocabulary spans config, network, database and lifecycle
failures.

## Executable examples

These are the tests, not snippets: they run in CI-less form with
`cargo test --offline -p nexa-runtime-core --lib --tests` (36 tests).

| Behaviour | Test file |
| --- | --- |
| lifecycle transitions, double start, shutdown before start | `tests/lifecycle.rs` |
| module ordering, cycle detection, partial-failure rollback | `tests/lifecycle.rs`, `src/module.rs` |
| ledger limits, peaks, detached guards, clean shutdown | `tests/lifecycle.rs`, `src/resource.rs` |
| metrics/diagnostics rendering | `src/diag.rs` |
| error context chains | `src/error.rs` |

## Limits

* **No allocation cap enforcement.** The ledger counts declared bytes for
  tracked resources. `Vec`/`String` allocations are not intercepted; there is no
  custom global allocator.
* **No RAII for foreign handles.** Native handles (OPENSSL objects, `sqlite3*`)
  are owned by the crates that create them (`nexa-tls`, `nexa-db`), not by the
  ledger.
* **No async I/O anywhere in the runtime.** See
  [Scope of Async Runtime](#scope-of-async-runtime) and ADR-0019.
* **No structured concurrency in the core.** Task trees live in `nexa-async`
  (`TaskScope`); the core only owns modules and resources.
* **No signal handling in the core.** `nexa-platform` installs
  SIGTERM/SIGINT/SIGUSR1; the core never touches signals.
* **Not `no_std`.** `std` threads, `Mutex`, `Instant` are used directly.
* **No hot reload or restart.** A `Runtime` is started once and stopped once.
