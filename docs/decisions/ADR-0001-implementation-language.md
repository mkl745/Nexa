# ADR-0001: Compiler & Toolchain Implementation Language

- **Status:** Accepted — Provisioned via `ADR-0013` (C23 fallback documented as **INACTIVE contingency only**; binary installation pending in Arena sandbox)
- **Date:** 2026-12-16 (updated for OQ-1 resolution)

## Context

We must select an implementation language for the Nexa compiler (`nexac`), build CLI (`nexa`), incremental query DB, NIDL generator, LSP, and Agent API.

**Environment Fact (verified 2026-12-16):** The current Arena sandbox provides `gcc 12.2.0`, `g++ 12.2.0`, `node v22.22.3`, and `python3 3.11.2` — **neither `rustc`/`cargo` nor `clang`/`llvm` are installed**, and outbound network access is restricted to `github.com`, `codeload.github.com`, `api.github.com`, `registry.npmjs.org`, `pypi.org`, and `files.pythonhosted.org` (not `static.rust-lang.org`).

## Decision

**Target Architecture Choice: Rust (Edition 2024, pinned stable release)** for the production compiler, toolchain, and runtime infrastructure — **conditional on provisioning `rustc`/`cargo`** in the development and CI environments.

**Explicit Fallback Bootstrap Contingency (if CI/sandbox cannot provision Rust):** **C23/C11 (`gcc`/`clang`)** for the MVP 1 bootstrap compiler (emitting C11/C23 and invoking host `gcc`), preserving the exact same modular crate/directory boundaries and canonical JSON schemas so migrating to Rust or self-hosting later remains clean.

## Alternatives Considered

| Option | Strengths | Weaknesses / Why Not Primary |
|---|---|---|
| **Rust (Selected)** | Exhaustive algebraic data types + pattern matching (ideal for AST/HIR/MIR), memory safety without GC, native **Cranelift** & **Salsa** crates, small static CLI binary, zero runtime dependency for end users | Not currently installed in sandbox; slower compiler build times than Go |
| **C23 / C++20 (Fallback)** | Available right now (`gcc 12.2.0` / `g++ 12.2.0`); ultra-fast startup; zero extra SDK needed; trivial C ABI | Higher memory-safety defect risk (mitigated with arenas + ASan/UBSan); no native Rust Cranelift/Salsa integration |
| **Go (1.27)** | Fast compilation & simple concurrency (proven by TypeScript 7.0's 8–12× speedup in Go) | Tracing GC + `cgo` overhead when integrating LLVM/Cranelift/Wasmtime; weaker sum types/exhaustive matching for IR passes |
| **TypeScript / Node.js** | Fast prototyping; already installed | Ships heavy V8/Node runtime dependency, weaker perf/memory on low-end devices (`HW-DEV-LOW`), poor systems/LLVM fit |
| **Python 3.11** | Ideal for throwaway Phase 1 spikes (`poc/`) | Too slow and dynamically typed for a production native compiler |
| **Bootstrap in Nexa directly** | Dogfooding | Chicken-and-egg — Nexa does not exist yet! (Self-hosting considered only post-v1.0) |

## Consequences

- **Positive:** Rust aligns seamlessly with Cranelift (`nexa-codegen-clif`), Salsa (`nexa-query`), Wasmtime (`nxr-plugin`), and safe AST/MIR manipulation.
- **OQ-1 Resolution (see [ADR-0013](ADR-0013-rust-toolchain-provisioning.md)):** Rust **`1.100.1`** is pinned via `rust-toolchain.toml`, `Dockerfile.dev`, and `.github/workflows/ci.yml` (`rust-toolchain-gate`). The **C23 bootstrap fallback is NOT activated** and remains documented solely as an inactive contingency. The binary provisioning gate remains **NOT YET CLEARED** inside the current Arena sandbox (where `static.rust-lang.org` and `ghcr.io` are blocked and `rustc`/`cargo` are absent) until CI or a rebuilt dev container logs `rustc 1.100.1`.
