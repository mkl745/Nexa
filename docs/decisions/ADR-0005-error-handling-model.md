# ADR-0005: Explicit `Result`/`Option` Error Handling & Abort Panics

- **Status:** Accepted
- **Date:** 2026-12-16

## Context

Language error-handling choices cascade directly into ownership drop paths, C/JNI ABI safety, async state machines, and AI-agent readability.

## Decision

1. **Recoverable Errors:** Typed algebraic **`Result<T, E>`** (standard sum type in `nxr-core`) + exhaustive `match` + postfix **`?`** propagation operator (desugared in HIR). Functions returning `Result` are `#[must_use]` (warning `W0201` if silently ignored).
2. **Absence:** **`Option<T>`** — no implicit `null` references anywhere in safe Nexa.
3. **Unrecoverable Faults:** **`panic(msg)`** — **abort by default** (deterministic, zero unwind tables, safe across C ABI boundaries). Unwinding is NOT part of safe language semantics (bounded catch isolation may be explored solely for test runners/server workers later).
4. **Cross-Boundary Rule:** Zero exceptions or panics may unwind across `extern "C"`, NIDL, or JNI boundaries; panics trap or translate cleanly to explicit status codes at wrappers.

## Alternatives Considered

- **Unchecked Exceptions (Java/Python/JS):** Rejected — invisible control flow breaks RAII reasoning, leaks across async boundaries, and causes UB across C/C++ ABI.
- **Go `(T, error)` tuple convention:** Rejected — allows using `T` even when `err != nil` (unrepresented invalid state!). `Result<T, E>` makes invalid states unrepresentable.
- **Checked Exceptions (Java):** Rejected — poor ergonomics with higher-order callbacks/generics.

## Consequences

- **Positive:** Error paths are 100% visible in signatures and ASTs (great for review and AI agents!); maps 1:1 to NIDL/WIT `result<T, E>`.
- **Negative:** Slightly more boilerplate when composing heterogeneous error types (mitigated with standard `From` conversion via `?` and concise error enums).
