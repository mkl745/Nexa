# ADR-0006: Modular Native AOT Runtime Profiles (No Embedded JS VM)

- **Status:** Accepted
- **Date:** 2026-12-16

## Context

Nexa targets constrained CLI binaries, embedded/library builds, Linux servers, Android apps, dev/preview tooling, and sandboxed plugins. Copying Node.js's architecture (embedding V8 + libuv everywhere) would bloat binaries, double memory usage alongside Android ART, and defeat native systems goals.

## Decision

Build a **strictly layered native AOT runtime** split into independently linkable profiles:

- `nxr-core` — `no_std`-capable primitives, `Allocator` trait, UTF-8, `Vec`/`Option`/`Result`, panic handler (zero OS syscalls required).
- `nxr-sys` — filesystem, TCP/UDP, env, args, process, signals.
- `nxr-async` — stackless future executor (`epoll`/`kqueue`/`IOCP`), timers, cancellation tokens, blocking offload pool.
- `nxr-server` — HTTP/1.1, radix router, middleware, JSON codec, config/secrets, SQLite driver, observability.
- `nxr-mobile` — Android NDK/JNI bridge, lifecycle events, `Choreographer` frame hook, 16 KB page-safe linker contract.
- `nxr-dev` — test runner, fixture loader, deterministic mocked `Clock`/`Random`/`Fs`/`Http`.
- `nxr-plugin` — **Wasmtime / WASI 0.3** sandboxed plugin host (zero host memory sharing, capability gated).

**Explicit Rejection:** Do NOT embed V8, JavaScriptCore, QuickJS, or Node.js inside Nexa's core runtime. JavaScript/TypeScript support is strictly an optional external adapter (WASM or N-API).

## Alternatives Considered

- **Monolithic standard runtime (Go-style):** Rejected — pulls networking/HTTP/scheduler overhead into minimal C-callable `.so` libraries and bare-metal-like `nxr-core` uses.
- **Node.js-style embedded JS VM + libuv:** Rejected — unnecessary VM heap, GC conflict on Android, heavy footprint, contradicts native-first vision.

## Consequences

- **Positive:** Pay only for what you link; crisp separation between `core`, `server`, `mobile`, `dev`, and `plugin`; clean `no_std` story.
- **Negative:** More modular crates/packages to version together and test per profile matrix.
