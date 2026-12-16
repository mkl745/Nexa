# ADR-0007: C-ABI-First Interop, NIDL Contracts & Rejection of Auto-Translation

- **Status:** Accepted
- **Date:** 2026-12-16

## Context

Users adopt new languages alongside existing C, C++, Rust, Java, Kotlin, Python, JS/TS, Swift, Go, C#, and Wasm ecosystems. Attempting universal automatic source-to-source translation across disparate runtime/memory models (GC, dynamic typing, monkey-patching, C++ templates/ABI) creates unsound, unmaintainable results.

## Decision

1. **C ABI (`extern "C"`)** is the Tier 1 universal native boundary.
2. **NIDL (Nexa Interface Definition Language)** defines explicit interface contracts — conceptually aligned with **WebAssembly Component Model WIT / WASI 0.3** (`record`, `variant`, `enum`, `option`, `result`, `resource`, `future`, `stream`) — with mandatory ownership qualifiers (`borrow`, `take`, `copy`).
3. **`nexa nidl`** generates: safe Nexa RAII wrappers, namespaced `.h` C headers, compile-time `_Static_assert` layout checks (`sizeof`/`offsetof`), and optional thin adapter stubs (`.wit`, Python `ctypes`/`cffi`, `.d.ts`, Kotlin JNI).
4. **Framework Adapter Engine** manages curated, version-pinned, ASan-tested wrapper packs — NOT universal automatic translators.
5. **Untrusted plugins/extensions** cross **Wasmtime / WASI 0.3** boundaries, never raw `dlopen`.

## Alternatives Considered

- **Universal automatic source-to-source translator:** **Explicitly Rejected** — semantically unsound for Python/JS/C++/Java/Go/C#.
- **Direct C++ ABI binding (templates/classes):** Rejected for MVP — unstable ABI, name mangling, STL layout variance, exceptions.
- **Hand-written ad-hoc FFI bindings only:** Rejected — drifts silently across structs/enums and leaks handles.

## Consequences

- **Positive:** Sound, auditable boundaries; catches ABI layout bugs at compile time; future-proof alignment with WASI 0.3.
- **Negative:** Requires writing `.nidl` contracts for each wrapped library; C++ APIs need thin `extern "C"` facades; foreign idioms (Python metaclasses, Java inheritance) must be adapted at the contract layer.
