# ADR-0003: Tiered Compiler Backend Strategy

- **Status:** Accepted
- **Date:** 2026-12-16

## Context

Nexa must generate real native executables in MVP 1 without drowning early phases in multi-GB LLVM build friction or years of custom x86-64/AArch64 machine-code engineering — while still retaining a credible path to peak optimizing performance, Android ARM64, iOS, and WebAssembly.

Published empirical evidence (CGO 2024 query study) shows Cranelift compiles much faster than optimizing LLVM (`1.07s` vs `11.36s`), yet only ~34% faster than cheap LLVM (`1.63s`). In Rust's Feb 2026 Zed incremental benchmark, `rustc_codegen_cranelift` was only 5–12% faster end-to-end than LLVM without per-function caching/JIT.

## Decision

Define a frozen, target-independent **MIR → `nexa-codegen` backend interface**, and ship backends in three stages:

1. **Backend 0 (Phase 5a / MVP 1): Portable C11/C23 Emitter → host C compiler (`gcc`/`clang`).**
   - Works immediately in the current sandbox (`gcc 12.2.0`), zero LLVM dependency, trivial C ABI proof, instant ASan/UBSan verification.
   - Emits strict, identifier-mangled (`nx_u_...`), `-Wall -Wextra -Werror`-clean C with explicit overflow handling and `#line` source maps.
2. **Backend 1 (Phase 5b, conditional on Rust toolchain): Cranelift.**
   - Fast incremental dev builds (combined with per-CGU/function caching), Apache-2.0, Rust-native, x86-64/AArch64/RISC-V.
3. **Backend 2 (Phase 12): LLVM (22/23 series).**
   - Release optimization (LTO, PGO, vectorization), mature DWARF/CodeView debuginfo, Android/iOS/Wasm cross-targets, sanitizers.

## Alternatives Considered

- **LLVM from Day 1:** Rejected — multi-GB SDK, C++ build churn, slow iteration, and LLVM is absent in this sandbox.
- **Cranelift Only (Forever):** Rejected — misses peak optimization, full sanitizer ecosystem, mature DWARF stepping, and niche/mobile/iOS targets.
- **QBE (~15k LOC C99):** Informative reference, rejected as long-term release backend (25–75% of LLVM perf per Hare FAQ; narrow platform/debuginfo scope).
- **Custom Native x86-64/AArch64 Backend:** Rejected for Phases 1–11 — massive ABI, register-allocation, and maintenance defect surface.

## Consequences

- **Positive:** MVP 1 produces real native ELF binaries immediately; C ABI interop and UBSan verification come virtually free; language semantics stay backend-neutral.
- **Negative:** Maintaining a C backend requires strict discipline against C UB (strict aliasing, signed overflow, uninitialized reads, macro/keyword collisions) and has weaker control over tail calls, safepoints, and native Wasm emission.
