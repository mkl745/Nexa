# Nexa Master Architecture

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Scope:** Cross-cutting system blueprint connecting all 15 Phase 01 workstreams, subsystem boundaries, shared data representations, core invariants, and ADRs.

---

## 1. Architectural Vision & Core Invariants

Nexa is structured as a **strictly layered, acyclic, native-oriented platform**. Every layer communicates across explicit, versioned, testable contracts rather than hidden global state.

### Seven Non-Negotiable Architectural Invariants

1. **Single Semantic Core:** Compact and Pro surfaces MUST lower to the exact same canonical AST/HIR, type system, ownership semantics, and MIR ([ADR-0002](../decisions/ADR-0002-dual-surface-syntax-model.md)).
2. **Compiler ↔ Build Decoupling:** The compiler query engine knows nothing about `nexa.toml`, registries, or Android SDKs; it consumes an abstract `PackageGraph` input ([ADR-0010](../decisions/ADR-0010-query-based-incremental-compilation.md)).
3. **Backend Independence:** Language semantics stop at MIR. Backends (C11/C23 bootstrap, Cranelift dev, LLVM release) implement a frozen `nexa-codegen` contract ([ADR-0003](../decisions/ADR-0003-compiler-backend-strategy.md)).
4. **Zero Mandatory GC / Zero Embedded JS VM:** `nxr-core` is GC-free and `no_std`-capable; Node/JS/Python/JVM are optional external adapters, never core runtime dependencies ([ADR-0004](../decisions/ADR-0004-memory-and-ownership-model.md), [ADR-0006](../decisions/ADR-0006-runtime-profile-architecture.md)).
5. **C ABI + NIDL Boundary Discipline:** All native interop crosses explicit C ABI contracts (or Wasm Component Model for untrusted plugins). No exceptions or compiler-private layouts cross FFI boundaries ([ADR-0007](../decisions/ADR-0007-interop-and-nidl-strategy.md)).
6. **Canonical Layout IR for UI & Preview:** Android hybrid rendering, TUI preview, SVG preview, and the Web Viewer consume the exact same platform-independent Layout IR and Vector Scene Graph ([ADR-0008](../decisions/ADR-0008-ui-rendering-strategy.md)).
7. **Behavior-Preserving Safety on Agent Edits:** Auto-recovery isolates failures via AST `Error` nodes and forbids silent Tier 3 behavior-altering edits. Every applied patch carries pre-image hash verification, inverse diff, and audit trail ([ADR-0009](../decisions/ADR-0009-agent-safety-and-auto-recovery.md)).

---

## 2. End-to-End Platform Diagram

```text
+=============================================================================+
| ECOSYSTEM & USER SURFACES                                                   |
|   Nexa Studio  |  LSP 3.17/3.18 Editors  |  DAP Debugger  |  External AI    |
|   nexa doc     |  Compatibility Registry |  Pkg Registry  |  Agents (MCP)   |
+=============================================================================+
        │                   │                      │                │
        └───────────┬───────┴──────────────────────┴────────────────┘
                    ▼  (JSON-RPC 2.0 over stdio / Unix socket, schema v1)
+=============================================================================+
| TOOLING, AGENT & PREVIEW CONTROL PLANE                                      |
|   nexa CLI / Build Orchestrator  │  nexa-agent (T0-T3 policy, undo log)     |
|   nexa.toml / nexa.lock / DAG    │  nexa-preview (TUI │ SVG │ Web Viewer)   |
+=============================================================================+
                    │  (Abstract PackageGraph + Inputs)
                    ▼
+=============================================================================+
| NEXA COMPILER CORE (Salsa-style Memoized Query Database)                    |
|                                                                             |
|  [Compact src] ─┐                                                           |
|                 ├─> Lexer ─> Parser ─> Lossless CST ─> Canonical AST        |
|  [Pro src]     ─┘                                           │               |
|                                                             ▼               |
|  Name Res ─> Type/Trait/Ownership Analysis ─> HIR ─> MIR (CFG + Drops)      |
|       │                                               │                     |
|       ├─> Structured Diagnostics (E####, JSON)        ├─> Async State Mach. |
|       └─> nexa fmt (compact <-> pro)                  └─> Opt Passes        |
|                                                             │               |
|                         ┌───────────────────────────────────┼─────────┐     |
|                         ▼                                   ▼         ▼     |
|              [Backend 0: C11/C23]             [Backend 1: Cranelift] [LLVM] |
|                 (MVP 1, gcc/clang)              (Phase 5b Dev)     (Ph 12)  |
|                         └──────────────────┬──────────────────────────┘     |
|                                            ▼                                |
|                         Linker (lld / system ld; 16KB ELF on Android)       |
+=============================================================================+
                    │
        ┌───────────┴────────────────────────────┬───────────────────┐
        ▼                                        ▼                   ▼
+---------------------+              +---------------------+  +---------------+
| MODULAR RUNTIME     |              | INTEROP & ADAPTERS  |  | UI ENGINE     |
|  nxr-core (no_std)  |              |  NIDL Compiler      |  |  Declarative  |
|  nxr-async (epoll)  |              |  C ABI (.h + check) |  |  Layout IR    |
|  nxr-server (HTTP)  |              |  WASI 0.3 / Plugins |  |  Scene Graph  |
|  nxr-mobile (JNI)   |              |  Python/JVM/JS/etc. |  |  Android Hyb. |
|  nxr-dev (test/mock)|              |  (Contract-bound)   |  |  (API 35+ 16K)|
|  nxr-plugin (WASM)  |              +---------------------+  +---------------+
+---------------------+
```

---

## 3. Subsystem Map & Authoritative Documents

| Subsystem | Architecture Doc | Key Specification / ADR | First Delivery Phase |
|---|---|---|---|
| **Product Vision & Boundaries** | — | [PRODUCT_VISION.md](../specification/PRODUCT_VISION.md), [MVP_DEFINITIONS.md](../specification/MVP_DEFINITIONS.md) | Phase 01 (frozen) |
| **Technology Research** | — | [TECHNOLOGY_EVALUATION.md](../specification/TECHNOLOGY_EVALUATION.md) | Phase 01 (baseline) |
| **Language & Compiler Pipeline** | [COMPILER_ARCHITECTURE.md](COMPILER_ARCHITECTURE.md) | [ADR-0001](../decisions/ADR-0001-implementation-language.md), [0002](../decisions/ADR-0002-dual-surface-syntax-model.md), [0003](../decisions/ADR-0003-compiler-backend-strategy.md), [0004](../decisions/ADR-0004-memory-and-ownership-model.md), [0005](../decisions/ADR-0005-error-handling-model.md), [0011](../decisions/ADR-0011-concurrency-model.md) | Phases 02–05 |
| **Build System, Toolchain & CLI** | [BUILD_ARCHITECTURE.md](BUILD_ARCHITECTURE.md) | [ADR-0010](../decisions/ADR-0010-query-based-incremental-compilation.md), [COMPATIBILITY_STRATEGY.md](../specification/COMPATIBILITY_STRATEGY.md) | Phase 06 |
| **Modular Runtime Profiles** | [RUNTIME_ARCHITECTURE.md](RUNTIME_ARCHITECTURE.md) | [ADR-0006](../decisions/ADR-0006-runtime-profile-architecture.md), [ADR-0011](../decisions/ADR-0011-concurrency-model.md) | Phases 05 & 08 |
| **Backend Framework & MVP Slice** | [BACKEND_ARCHITECTURE.md](BACKEND_ARCHITECTURE.md) | [ADR-0012](../decisions/ADR-0012-backend-mvp-vertical-slice.md) | Phase 08 |
| **Interoperability, NIDL & Adapters** | [INTEROP_ARCHITECTURE.md](INTEROP_ARCHITECTURE.md) | [ADR-0007](../decisions/ADR-0007-interop-and-nidl-strategy.md) | Phase 07 |
| **Declarative UI & Android Mobile** | [UI_ARCHITECTURE.md](UI_ARCHITECTURE.md) | [ADR-0008](../decisions/ADR-0008-ui-rendering-strategy.md) | Phase 09 |
| **Headless Preview (TUI/SVG/Web)** | [PREVIEW_ARCHITECTURE.md](PREVIEW_ARCHITECTURE.md) | [ADR-0008](../decisions/ADR-0008-ui-rendering-strategy.md) | Phase 10 |
| **Agent API, Auto-Recovery & Studio** | [AGENT_ARCHITECTURE.md](AGENT_ARCHITECTURE.md) | [ADR-0009](../decisions/ADR-0009-agent-safety-and-auto-recovery.md) | Phase 11 |
| **Performance, NFRs & Security** | — | [PERFORMANCE_TARGETS.md](../specification/PERFORMANCE_TARGETS.md), [NON_FUNCTIONAL_REQUIREMENTS.md](../specification/NON_FUNCTIONAL_REQUIREMENTS.md), [SECURITY_MODEL.md](../specification/SECURITY_MODEL.md) | Continuous (gates Phases 05–12) |

---

## 4. Major Cross-Cutting Contracts

1. **Canonical Diagnostic Envelope (`schema_version: 1`):** Shared JSON shape emitted by lexer, parser, resolver, typechecker, borrow checker, NIDL compiler, build tool, and Agent API. Every diagnostic carries `code`, `severity`, `primary_span`, `secondary_labels`, `message`, `notes`, and optional `fixes[]` with `repair_tier` (`T0`–`T3`).
2. **Interned IDs & Stable DefIds:** Files, symbols, AST nodes, types, and HIR definitions use compact 32-bit typed indices (`DefId`, `NodeId`, `FileId`) with deterministic ordering so query memoization, LSP navigation, and Agent patches address symbols reliably across edits.
3. **Artifact Layout:** All build outputs live under `target/<profile>/<target-triple>/` with content-addressed cache keys; zero source-tree pollution.
4. **Canonical Error/Result Crossing Rule:** Inside Nexa, errors are `Result<T, E>`. Across C ABI / NIDL, errors become explicit tagged status structs. Across HTTP, errors map deterministically to RFC-compliant status codes + JSON error bodies without leaking stack traces or secrets.

---

## 5. Planned Workspace Module Layout (Target Repo Structure for Phases 2–12)

*(Not created yet — documented as blueprint only.)*

```text
compiler/
  nexa-diag/          # Diagnostics, spans, JSON schema, renderers
  nexa-syntax/        # Lexer, lossless green/red CST, Compact/Pro parser, fmt
  nexa-ast/           # Canonical AST shared across surfaces
  nexa-query/         # Salsa-style incremental memoized database
  nexa-resolve/       # Module graph, scopes, imports, DefId allocation
  nexa-hir/           # Desugared typed-ready High-Level IR
  nexa-ty/            # Type inference, generics, traits, exhaustive match
  nexa-borrow/        # Ownership, move/init, scoped borrow-mode checks
  nexa-mir/           # CFG, explicit drops, async state machine, monomorph
  nexa-opt/           # Target-independent MIR passes (DCE, const-fold, inline)
  nexa-codegen/       # Frozen Backend trait & ABI lowering contract
  nexa-codegen-c/     # MVP 1 portable C11/C23 safe emitter
  nexa-codegen-clif/  # Phase 5b Cranelift dev backend (when Rust available)
  nexa-codegen-llvm/  # Phase 12 LLVM release backend
  nexac/              # Single-invocation compiler driver
toolchain/
  nexa-manifest/      # nexa.toml & nexa.lock parsing, validation
  nexa-resolve-pkg/   # SemVer/MVS/PubGrub resolver
  nexa-build/         # Build graph DAG, cache, SDK discovery, cross-compile
  nexa-cli/           # `nexa` user-facing CLI
  nexa-nidl/          # NIDL parser, verifier, C/.h/Nexa/WIT emitters
  nexa-lsp/           # LSP 3.17/3.18 server
  nexa-agent/         # Agent JSON-RPC API, T0-T3 policy, reversible tx log
runtime/
  nxr-core/           # no_std-capable primitives, allocator, UTF-8, Vec, panic
  nxr-async/          # Cooperative executor, epoll/kqueue/IOCP, cancel tokens
  nxr-server/         # HTTP/1.1, router, middleware, JSON, config, SQLite
  nxr-mobile/         # Android NDK/JNI bridge, 16KB ELF linker config, shell
  nxr-dev/            # Test runner, fixtures, mocked I/O clock/fs/net
  nxr-plugin/         # Wasmtime / WASI 0.3 sandboxed component host
ui/
  nexa-ui/            # Declarative UI DSL -> Layout IR -> Vector Scene Graph
  nexa-preview-tui/   # Headless ANSI box renderer
  nexa-preview-svg/   # Headless deterministic SVG snapshot emitter
  nexa-preview-web/   # Local WebSocket + SVG + inspector web viewer
```

---

## 6. Open Architectural Questions & Gate Status Tracker

No major unresolved question is hidden. Current status after OQ-1..OQ-4 resolution pass (2026-12-16):

| ID | Question | Decision / ADR | Affected Phase | Gate Status |
|---|---|---|---|---|
| **OQ-1** | Rust (`rustc`/`cargo`) provisioning vs. C23 fallback | **Rust `1.100.1`** pinned via `rust-toolchain.toml` + `Dockerfile.dev` + `.github/workflows/ci.yml`; C23 fallback kept **inactive** ([ADR-0013](../decisions/ADR-0013-rust-toolchain-provisioning.md)) | Phase 03+ | **NOT YET CLEARED in sandbox** (policy complete; `static.rust-lang.org`/`ghcr.io` blocked — clears on CI/container run logging `rustc 1.100.1`) |
| **OQ-2** | Formal ownership soundness walkthrough (Exp 2B, 10 hard patterns) | **ADR-0004 revised to v2** (fixes 5 gaps: `view`, single-source return borrow, `split_at_mut`, `RefCell`/`Mutex`/`Atomic`, `PinFuture`/no raw cross-`.await` borrow); model-checked 22/22 PASS ([EXP_2B](../specification/EXP_2B_OWNERSHIP_WALKTHROUGH.md)) | Phase 04 | **CLEARED (Design Gate)** — Phase 04 `nexa-borrow` implementation still pending |
| **OQ-3** | Android NDK r30 Experiment 9A (bridge overhead, `.so` size, RTL shaping) | NDK **`r30` (`30.0.16248370`)** + API 35+ protocol & fail-closed script `experiments/exp_9a_android/run_exp_9a.sh` ([ADR-0014](../decisions/ADR-0014-android-ndk-experiment-9a-protocol.md)) | Phase 09 | **CLEARED 2026-12-19** — the Phase 09 gate (a real Nexa UI app builds and runs on a verified Android environment) is met: CI APK build + API 35 x86_64 emulator run (runs 50591046306/50591050127/50591996320) + owner-reported manual physical-device install. **The Exp 9A measurement protocol itself was NOT executed** — bridge overhead, `.so` size, RTL shaping remain unmeasured (NDK r28 used, not r30); recorded as a limitation in `docs/release/KNOWN_LIMITATIONS.md` |
| **OQ-4** | Package resolver & registry mirror format | **PubGrub** (over MVS; incl. `min-publish-age` & `--minimal-versions`) + **`nexa-index/v1`** sparse content-addressed mirror ([ADR-0015](../decisions/ADR-0015-package-resolver-and-mirror-format.md)) | Phase 11 | **CLEARED (Design Gate)** — Phase 11 implementation still pending |
