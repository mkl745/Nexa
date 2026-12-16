# Modular Runtime Architecture

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Covers:** Workstream 7 (Runtime Architecture). Backend services deep dive lives in [BACKEND_ARCHITECTURE.md](BACKEND_ARCHITECTURE.md).  
> **Related ADRs:** [ADR-0004](../decisions/ADR-0004-memory-and-ownership-model.md), [ADR-0006](../decisions/ADR-0006-runtime-profile-architecture.md), [ADR-0011](../decisions/ADR-0011-concurrency-model.md).

---

## 1. Native AOT Runtime vs. Interpreter/VM Comparison

| Dimension | Native AOT Runtime (`nxr-*`) — **CHOSEN** | Embedded VM / Interpreter (Node/V8, JVM, Dart JIT) |
|---|---|---|
| **Cold startup** | **~1–5 ms** (CLI), **<50 ms** (server) — provisional; host C baseline `1.3–1.5 ms` | Typically 30–300+ ms (V8/JVM heap init; Node 22 probe `29.9 ms`) |
| **Idle memory RSS** | **~1–20 MiB** (no VM heap reserve, no GC metadata) | Typically 35–200+ MiB baseline |
| **Binary / Mobile footprint** | Small stripped `.so` (target 1–4 MiB core) | Adds 15–50+ MiB engine (V8/Dart/ART overlap) |
| **C ABI / Android library embedding** | Direct native `.so`; zero VM conflict with ART | Competing GCs/threads/signal handlers inside same process |
| **Predictable tail latency / UI frames** | Deterministic RAII drops; zero stop-the-world GC pauses | Requires tuned generational/concurrent GC (e.g., Green Tea GC, ZGC) |
| **Hot reload / dynamic scripting** | Slower than JIT (mitigated by headless `nexa preview` & fast incremental builds) | Strongest strength (Dart JIT, JS REPL) |

**Decision ([ADR-0006](../decisions/ADR-0006-runtime-profile-architecture.md)):** Nexa uses a **modular native AOT runtime** with zero embedded JavaScript interpreter. Optional dynamic extensibility is provided by **Wasmtime / WASI 0.3** (`nxr-plugin`), NOT by embedding V8 or copying Node.js's single-threaded libuv+JS architecture blindly.

---

## 2. Layered Runtime Profiles

Dependency arrows point strictly **downward**. A project selecting `profile = "core"` links **zero** networking, HTTP, JNI, or Wasm bytes.

```text
   ┌────────────┐  ┌────────────┐  ┌────────────┐  ┌────────────┐
   │ nxr-server │  │ nxr-mobile │  │  nxr-dev   │  │ nxr-plugin │
   │ HTTP/JSON  │  │ JNI/NDK    │  │ Test/Mock  │  │ WASI 0.3   │
   │ SQLite/Obs │  │ Looper/16K │  │ Fixtures   │  │ Host Gate  │
   └─────┬──────┘  └─────┬──────┘  └─────┬──────┘  └─────┬──────┘
         │               │               │               │
         └──────────┬────┴───────────────┴───────┬───────┘
                    ▼                            ▼
             ┌─────────────┐             ┌───────────────┐
             │  nxr-async  │             │   nxr-sys     │
             │  Executor   │             │ FS / Net /    │
             │  Tasks/Timer│             │ Process / Env │
             └──────┬──────┘             └───────┬───────┘
                    └──────────────┬─────────────┘
                                   ▼
                         ┌──────────────────┐
                         │     nxr-core     │
                         │ Primitives, UTF8 │
                         │ Alloc, Drop, Vec │
                         │ Option/Result    │
                         │ Panic/Abort      │
                         └──────────────────┘
```

---

## 3. Subsystem Responsibilities

### 3.1 Core Execution Support (`nxr-core`, `no_std`-capable)
- Zero OS syscalls required for pure computation!
- Core types: `Option<T>`, `Result<T, E>`, `str` / `String`, `Vec<T>`, `Slice<T>`, `Box<T>`, `Shared<T>` (atomic RC), `Weak<T>`, basic integer/float formatting & parsing, UTF-8 validation.
- Deterministic `panic(msg)` hook: defaults to stderr message + `abort()` in hosted targets, trap instruction in Wasm/bare-metal.
- **No hidden static constructors running arbitrary I/O before `main`.**

### 3.2 Memory & Resource Services
- Pluggable **`Allocator` trait** (defaulting to system `malloc`/`free` in MVP 1; optional `mimalloc`/arena allocator later for server profiles).
- **Page-size agnostic:** Queries runtime `sysconf(_SC_PAGESIZE)` / `getpagesize()` — never assumes 4096 bytes (required for Android 15+ 16 KB pages [1](https://developer.android.com/guide/practices/page-sizes)).
- **`Arena` bump allocator** for request-scoped HTTP scratch, AST trees, and UI layout frames.
- **Debug leak & cycle detector:** Enabled under `--cfg debug_alloc` / `nexa test` to flag leaked `Shared<T>` cycles or unmatched allocations.

### 3.3 Async Scheduler, Tasks & Cancellation (`nxr-async`, Phase 8)
- Runs compiler-generated **stackless future state machines** (zero per-task stack reservation).
- **I/O Reactors:** Linux `epoll` (MVP 3; optional `io_uring` evaluation later post-MVP 3 once kernel/security policy verified), macOS/iOS `kqueue`, Windows IOCP.
- **Work-stealing M:N thread pool** (sized to available CPU cores, or single-threaded mode for deterministic tests & CLI).
- **Structured Cancellation:** Every task belongs to a `CancellationToken` hierarchy. Dropping a `TaskScope` cancels children and awaits bounded cleanup. Cooperative cancellation checks occur at `.await` points; blocking syscalls/FFI calls MUST be offloaded to a dedicated **blocking thread pool** (avoiding reactor stalls — same lesson as `dart:ffi` & Tokio).
- **Timers:** Hierarchical timing wheel for `timeout(dur, fut)` and sleep without spawning threads.

### 3.4 Networking, Filesystem & Process Services (`nxr-sys`)
- **Networking:** TCP/UDP sockets, non-blocking wrappers in `nxr-async`, DNS resolution via OS resolver (offloaded to blocking pool), TLS delegated to audited native library (`rustls` / BoringSSL / OpenSSL 3) — **never custom TLS**.
- **Filesystem:** UTF-8 path handling (`Path` / `PathBuf`), streaming buffered `File` (RAII close on drop), atomic temp-write-rename helper, explicit permission flags; symlink/traversal guards exposed as safe helpers.
- **Process Services:** Subprocess spawn with explicit `argv` array (no implicit shell string expansion → prevents command injection!), inherited/isolated env, stdout/stderr pipes, exit status, OS signal handlers (`SIGINT`, `SIGTERM` for graceful shutdown).

### 3.5 Module Loading & Dynamic Libraries
- Default linking is **static** for Nexa code (simple deployment, zero Nexa internal ABI fragility).
- Dynamic loading (`dlopen`/`LoadLibrary`) is **strictly opt-in** for **C ABI / NIDL-declared libraries** only (marked `unsafe` at loader boundary).
- Sandboxed third-party extensions MUST use **Wasm components (`nxr-plugin`)**, never raw `dlopen` into host process memory.

### 3.6 Mobile Services (`nxr-mobile`, Phase 9)
- Thin lifecycle bridge (`onCreate`, `onResume`, `onPause`, `onLowMemory`, `onDestroy`, configuration change / RTL locale).
- Main UI thread dispatcher (`Choreographer` VSync callback → frame tick; zero blocking calls permitted on UI thread).
- JNI safe-handle wrapper managing local vs. global refs, JVM exception translation → Nexa `Result`, and thread attach/detach guards.
- Android 16 KB ELF page-alignment build contract (`NDK r28+/r30+`).

### 3.7 Server Services (`nxr-server`, Phase 8)
- Detailed in [BACKEND_ARCHITECTURE.md](BACKEND_ARCHITECTURE.md): HTTP/1.1 framing, router, middleware, JSON codecs, SQLite/Postgres drivers, config/secrets, health probes, graceful drain.

### 3.8 Plugin Hosting (`nxr-plugin`, Phase 7b / 11)
- Embeds **Wasmtime** supporting **WASI 0.3.0** (`stream<T>`, `future<T>`, `async func`) [2](https://bytecodealliance.org/articles/WASI-0.3).
- Enforces: explicit capability grants (empty by default), memory ceiling (`StoreLimits`), CPU fuel/epoch preemption, zero shared linear memory with host.

### 3.9 Diagnostics, Observability & Dev Runtime (`nxr-dev`)
- **Test runner:** Deterministic parallel execution, stdout/stderr capture, timeout enforcement, panic isolation per test process/worker.
- **Deterministic Mock Providers (`Clock`, `Random`, `Fs`, `HttpClient` traits):** Power both backend unit tests AND headless UI previews (`nexa preview`) with reproducible fixtures and zero live network access.
- **Observability:** Structured JSON logging, `Span` tracing context, OpenTelemetry exporter hooks (zero cost when disabled), task/allocation diagnostics (inspired by Go 1.27's leak-visibility ethos [3](https://go.dev/doc/go1.27)).

---

## 4. Sources

1. Android 16 KB Page Sizes — <https://developer.android.com/guide/practices/page-sizes>
2. Bytecode Alliance, *WASI 0.3 Launched* — <https://bytecodealliance.org/articles/WASI-0.3>
3. Go 1.27 Release Notes (`goroutineleak` profiler inspiration) — <https://go.dev/doc/go1.27>
