# Nexa Product Vision & Boundaries

> **Document Status:** Phase 01 Draft (2026-12-16)  
> **Source Authority:** Derived from `project.md` (commit `e2591d9e2b5a8a6b46c3dd530f8a3a0afa0f4744`) and Phase 01 architectural analysis.  
> **Epistemic Convention:** Statements are tagged as **Fact** (verified in repo/primary sources), **Estimate** (bounded engineering judgment), or **Recommendation** (proposed design choice).

---

## 1. Core Purpose

**Nexa** is a general-purpose, statically typed, native-oriented programming language and cohesive development platform designed for building reliable software across systems code, backend services, native libraries, developer tooling, mobile applications (Android-first), and agent-assisted development workflows.

Its defining architectural thesis (**Recommendation**) is **unified semantics with dual ergonomic surfaces**:

- **Compact** — a concise, inference-friendly, brace-delimited syntax optimized for rapid authoring, low boilerplate, and structured code generation by AI agents (preliminary Phase 1 spike shows ~13.5% lexical token reduction on simple typed functions; higher reductions are **Estimate** only when boilerplate/field types/UI trees are omitted — see `poc/dual_surface_spike.py`).
- **Pro** — an explicit, strongly annotated, predictable syntax optimized for large codebases, public library contracts, code review, systems programming, and low-level control.

Both surfaces MUST parse and lower to the **exact same canonical AST/HIR, type system, ownership rules, error semantics, and compilation pipeline**. Compact and Pro are *views* of one language, never two divergent languages.

---

## 2. Intended Users and Use Cases

| Persona | Primary Need | Preferred Surface | Target Adoption Phase |
|---|---|---|---|
| **Systems & library engineers** | Predictable memory/resource lifetimes, zero mandatory GC, clean C ABI exports, small binaries | Pro | MVP 1–2 (Phases 3–7) |
| **Backend & cloud engineers** | Fast cold startup, low memory footprint, typed HTTP/JSON/DB services, structured concurrency, observability | Compact or Pro | MVP 3 (Phase 8) |
| **Mobile & app developers (Android-first)** | Native-friendly Android deployment, responsive declarative UI, offline/headless preview, predictable frame timing | Compact (UI) + Pro (core) | MVP 4 (Phases 9–10) |
| **Polyglot teams integrating existing codebases** | Safe, explicit C ABI / NIDL contracts to call C, Python, JVM/Kotlin, WASM, etc. without rewriting everything | Pro (contracts) + Compact (glue) | Phase 7 |
| **AI coding agents & tool builders** | Machine-readable diagnostics, AST/symbol-addressed patches, reversible bounded repairs, context-efficient inspection | Compact + Agent API | Phase 11 (schema frozen earlier) |
| **Solo developers / students / prototypers** | Fast feedback loops, single CLI binary, headless TUI/SVG UI previews without multi-GB SDKs | Compact | MVP 1–4 |

---

## 3. What Makes Nexa Distinct

No single feature in Nexa is unprecedented in isolation. Its differentiation (**Recommendation**) lies in combining five properties deliberately engineered together from day one:

1. **Bidirectionally Isomorphic Dual Surfaces (`Compact` ↔ `Pro`)**: Unlike separate scripting vs. systems languages (e.g., Python + C++), teams can format and migrate code deterministically between concise authoring and strict explicitness (`nexa fmt --surface compact|pro`) without semantic drift.
2. **Staged, GC-Free Deterministic Ownership Without Early Lifetime Tax**: Value-first semantics with move/RAII defaults, scoped parameter ownership modes (`borrow`, `mut`, `take`), and opt-in `Shared<T>` ARC rather than forcing Rust-grade lifetime annotations into day-one application code or mandating a stop-the-world tracing GC.
3. **Contract-Based Polyglot Interop (`NIDL` + C ABI First + Wasm Component Model Alignment)**: Explicit boundary contracts describing ownership, errors, and lifetimes across languages — paired with honest rejection of "automatic universal source translation."
4. **Native-First Platform With Headless Previews**: UI declarations lower to a platform-independent Layout IR and vector scene graph renderable as **TUI** or **SVG** with mocked I/O on a headless CPU before touching an emulator, GPU, or Android SDK.
5. **Agent-Native Compiler Contracts With Hard Safety Boundaries**: Compiler diagnostics, symbol graphs, and edits are first-class typed APIs with confidence scores, reversible transactions, and a strict prohibition against silently altering program semantics to "make it compile."

---

## 4. What Nexa Is Not

- **Not a mobile-only UI DSL**: UI is a layered framework above the general-purpose language and runtime, not the language's core identity.
- **Not a wrapper/transpiler over JavaScript, Python, JVM, or Rust**: While MVP 1 uses a portable C backend to emit native machine code via the system C compiler ([ADR-0003](../decisions/ADR-0003-compiler-backend-strategy.md)), Nexa's semantics, types, IR, and runtime are independent of C, JS, or JVM semantics.
- **Not a Node.js clone with an embedded JS VM**: Nexa's core runtime is native AOT; JavaScript/TypeScript interop is strictly an optional external adapter ([ADR-0006](../decisions/ADR-0006-runtime-profile-architecture.md)).
- **Not a universal automatic code translator**: Nexa will NOT promise lossless automatic conversion of arbitrary Python, C++, Java, Kotlin, JavaScript, Swift, or Go repositories ([ADR-0007](../decisions/ADR-0007-interop-and-nidl-strategy.md)).
- **Not a universal pixel-parity UI toolkit**: Nexa targets native ergonomics and predictable layout, NOT bit-identical pixel output across Android, iOS, desktop, and web ([ADR-0008](../decisions/ADR-0008-ui-rendering-strategy.md)).
- **Not a "zero-effort AI magically fixes broken logic" tool**: Auto-recovery separates syntax isolation and mechanical fixes from behavior-altering changes; AI suggestions never silently rewrite logic.
- **Not a production-ready platform today**: **Fact** — as of Phase 01 (2026-12-16), the repository contains zero compiler or runtime code (only `project.md`, Phase 01 documentation, and a throwaway syntax spike).

---

## 5. Layer Separation: Language vs. Platform vs. Ecosystem

Keeping these three rings strictly separated prevents language bloat and lets smaller profiles (`nxr-core`) stay lean.

| Layer | Contains | Must NOT Depend On |
|---|---|---|
| **Language Core** | Dual-surface syntax (Compact/Pro), lexical/grammatical rules, module visibility, type system, generics/traits, ownership/borrowing rules, `Result`/`Option`/`?`, `async`/`await` state-machine semantics, `unsafe` boundary, core ABI calling conventions | HTTP, SQL, Android SDK, UI widgets, package registry, LLM/agent services, Node/JVM |
| **Platform (Toolchain & Runtime)** | Compiler (`nexac`), build system (`nexa`), incremental query engine, modular runtimes (`nxr-core`, `nxr-async`, `nxr-server`, `nxr-mobile`, `nxr-dev`, `nxr-plugin`), NIDL generator, backend HTTP/DB vertical slice, UI Layout IR + hybrid renderers, TUI/SVG preview engine, structured diagnostics & Agent API | Specific cloud vendors, proprietary IDE locks, remote registry uptime for local offline builds |
| **Ecosystem (Tooling & Community)** | Nexa Studio, LSP/DAP editor plugins, profiler, package registry & mirror tooling, doc generator, compatibility registry, Framework Adapter Engine packs, third-party libraries, community templates | Modifying core language semantics outside the formal RFC/edition process |

---

## 6. Supported Initial Use Cases vs. Long-Term Targets

### Supported Initial Use Cases (MVP 1 → MVP 3)
1. **CLI utilities & compute kernels** (MVP 1): Pure functions, structs, enums, `Result`/`Option`, basic arrays/strings, stdout/exit code, compiled to standalone native executables via C backend + host C compiler.
2. **Small native C-callable libraries** (MVP 2 / Phase 7a): Exporting typed Nexa functions via C ABI (`extern "C"` / NIDL headers) and importing small C libraries (e.g., `libsqlite3`, `zlib`).
3. **Lightweight single-binary HTTP backend service** (MVP 3 / Phase 8b): HTTP/1.1 router, middleware, typed JSON codecs, structured logging, config/secrets, SQLite driver, health endpoints, graceful shutdown.
4. **Deterministic unit tests & machine-readable compiler diagnostics** (MVP 1+): JSON error output for CI and agent workflows.

### Long-Term Target Use Cases (Phases 9–12+)
1. **Android native applications** (Phase 9): Hybrid native-view + vector-scene UI, NDK r28+ 16 KB ELF alignment, Kotlin/JNI platform bridge, lifecycle/accessibility/IME/RTL support.
2. **Headless UI prototyping & visual regression testing** (Phase 10): TUI & SVG previews, fixture replay, mocked I/O, web viewer, Nexa Studio inspector.
3. **Sandboxed Wasm Component Model plugins** (Phase 7b / 11): Capability-gated third-party extensions using WASI 0.3 async primitives.
4. **Cross-platform mobile/desktop/web targets** (Post-Phase 12): iOS (conditional on Apple toolchain access/signing), Linux/macOS/Windows desktop, WebAssembly browser target.
5. **High-throughput production backend services** (Phase 12+): HTTP/2 & HTTP/3, TLS hardening, PostgreSQL connection pooling, background workers, OpenTelemetry tracing, LLVM-optimized LTO/PGO builds.

---

## 7. Explicit Non-Goals for Early Versions (MVP 1–MVP 2)

To protect engineering focus and ship a real, tested core language before expanding upward:

- **NO** custom x86_64/AArch64 machine-code backend (use C backend → Cranelift → LLVM).
- **NO** general-purpose JIT or REPL VM (ahead-of-time native focus; interpreter only for bounded const-eval/preview later).
- **NO** complex procedural macro system executing arbitrary host code at compile time.
- **NO** full Rust-style explicit lifetime parameter calculus (`<'a, 'b: 'a>`) in v0.1.
- **NO** reflection-based runtime dependency injection or runtime dynamic class loading.
- **NO** distributed build farm, remote execution cache, or public package registry hosting.
- **NO** iOS, Windows, or browser UI guarantees until Linux host + Android MVP are verified on real hardware/CI.
- **NO** unchecked exceptions crossing function/FFI boundaries.
- **NO** automatic translation of legacy repositories from other languages.
- **NO** LLM model bundled inside the compiler binary (Nexa provides the *structured Agent API*, external agents connect to it).

---

## 8. Product Boundaries Summary

```text
+-----------------------------------------------------------------------+
|  ECOSYSTEM: Studio, Registry, LSP/DAP Clients, Third-Party Adapters   |
|  +-----------------------------------------------------------------+  |
|  |  PLATFORM: Build CLI, NIDL, nxr-server/mobile/dev/plugin,       |  |
|  |            Layout IR, Preview (TUI/SVG/Web), Agent Repair API   |  |
|  |  +-----------------------------------------------------------+  |  |
|  |  |  LANGUAGE CORE: Compact & Pro Surfaces -> Shared AST/HIR  |  |  |
|  |  |                 Types, Ownership, Result, Async, nxr-core |  |  |
|  |  +-----------------------------------------------------------+  |  |
|  +-----------------------------------------------------------------+  |
+-----------------------------------------------------------------------+
  Explicitly OUTSIDE Nexa Core: JS VM, Auto-Translators, Bundled LLMs,
                                Universal Pixel Parity, Mandatory GC
```
