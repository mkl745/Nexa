# Nexa MVP Definitions & Acceptance Criteria

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Guiding Principle:** Ship narrow, real, end-to-end working vertical slices. No stubbed features marketed as complete. Every MVP must be reproducibly compiled, executed, and verified by automated tests.

---

## MVP Ladder Overview

```text
MVP 1: Nexa Language Core (Phases 2–6)          <-- IMMEDIATE NEXT TARGET
  └─> MVP 2: Native Interop & NIDL v0.1 (Phase 7)
        └─> MVP 3: Runtime & Backend Vertical Slice (Phase 8)
              └─> MVP 4: Android Hybrid UI + Headless Previews (Phases 9–10)
                    └─> MVP 5: Agent API, Safe Recovery & Ecosystem v0.1 (Phases 11–12)
```

---

## MVP 1 — Nexa Language Core (Phases 2–6)

**Goal (from `project.md`):** A user can write a small Nexa program in either Compact or Pro syntax, receive accurate human + JSON diagnostics, compile it to a real native executable, run it, and verify its behavior with automated tests.

### In Scope
- **Syntax Surfaces:** Compact and Pro subsets covering: modules/imports, `fn` (block & `= expr`), `let` / `let mut`, `struct`, `enum`, `impl` inherent methods, `if`/`else`, `while`, `for` over ranges/slices, `match` (exhaustive), `return` / tail expr, postfix `?` error propagation, comments, string/int/float/bool/char literals.
- **Shared Semantics:** Single AST/HIR, deterministic bidirectional formatter (`nexa fmt --surface compact|pro`).
- **Types:** `i8/i16/i32/i64`, `u8/u16/u32/u64`, `f32/f64`, `bool`, `char`, `unit`, `str` (UTF-8 slice/owned `String`), fixed arrays `[T; N]`, dynamic `Vec<T>` (in `nxr-core`), `Option<T>`, `Result<T, E>`, user `struct`/`enum`, simple single-type-parameter generics with monomorphization (no complex HKTs or lifetime parameters).
- **Memory Model:** Deterministic value move + RAII drop (`defer`/scope drop) + scoped `borrow`/`mut`/`take` parameter modes; zero GC.
- **Error Handling:** Typed `Result<T, E>` + `?` + `panic` (abort).
- **Diagnostics:** Colored terminal spans + `--diagnostic-format=json` with stable codes (`E0xxx`, `W0xxx`).
- **Compilation Path:** Lexer → Parser → AST → Name Resolution → Type/Semantic Check → HIR → MIR → **Portable C11/C23 Backend → system `gcc`/`clang`** producing standalone Linux x86-64 ELF binary. (Cranelift backend optional if Rust toolchain provisioned in Phase 5b.)
- **CLI Commands:**
  - `nexa new <name>`
  - `nexa check [path]`
  - `nexa build [--release] [--emit=ast|hir|mir|c]`
  - `nexa run [-- args...]`
  - `nexa test`
  - `nexa fmt [--surface compact|pro] [--check]`
- **Minimal Runtime (`nxr-core` v0.1):** Allocator wrapper (`malloc`/`free` host adapter), UTF-8 string basics, `Vec<T>`, panic/abort handler, CLI args, basic stdout/stderr/exit code, file read/write.
- **Reproducible Examples (minimum 5):** `hello`, `fibonacci`, `cli_wordcount` (reads file, prints counts), `result_parser` (uses `Result` + `match` + `?`), `dual_surface_equiv` (identical logic in Compact and Pro producing identical HIR hash & executable output).

### Explicitly Out of Scope for MVP 1
- Async/await executor, networking, HTTP, databases.
- Dynamic shared-library plugins, Wasm, JVM/Python/JS adapters.
- UI engine, Android NDK/APK, SVG/TUI previews.
- Package registry, remote dependency downloads (local path dependencies + `nexa.toml` only).
- Procedural macros, LLVM backend, debugger (DAP), Nexa Studio.
- Full borrow-checker lifetime syntax (`'a`).

### Acceptance Criteria (Pass/Fail Gates)
1. **Semantic Equivalence:** Automated test suite compiles ≥20 Compact/Pro program pairs and verifies identical HIR canonical digests AND identical stdout/exit codes.
2. **Negative Diagnostic Suite:** ≥50 invalid programs (syntax, unresolved name, type mismatch, non-exhaustive `match`, invalid move/use-after-move, unhandled `Result`) emit expected error codes, line/col spans, and non-zero exit status with zero compiler crashes/panics.
3. **Real Native Execution:** Example programs compile to ELF binaries with no interpreter needed at runtime and pass output assertions under `nexa test`.
4. **Memory Hygiene:** Compiled test suite passes under `AddressSanitizer` + `UndefinedBehaviorSanitizer` (via host `gcc -fsanitize=address,undefined`) with zero leaks/UB on valid safe-Nexa programs.
5. **Determinism:** Two clean builds with identical inputs and `SOURCE_DATE_EPOCH` produce identical emitted C and identical functional outputs (binary byte reproducibility verified or explained per linker variance).
6. **Honest Reporting:** `reports/PHASE_06_REPORT.md` records measured compile times, binary sizes, peak RAM, and known unimplemented features.

---

## MVP 2 — Native Interop & NIDL v0.1 (Phase 7)

**Goal:** Safe, contract-verified C ABI interoperability with zero manual glue drift, plus first sandboxed adapter proof.

### In Scope
- `extern "C"` declarations (marked `unsafe` at call sites unless wrapped by safe NIDL boundary).
- **NIDL v0.1** compiler (`nexa nidl`) supporting structs (POD/repr(C)), enums, strings (explicit copy vs borrow), byte slices, opaque handles (with destroy fn), and status/error enum mapping.
- Generates: safe Nexa module wrapper + `.h` C header + ABI layout static assertions (`_Static_assert` on `sizeof`/`offsetof`).
- Two proven round-trip demos: (1) Nexa calls `libsqlite3` (or `zlib`) via NIDL; (2) C program + Python `ctypes` script call a Nexa `.so` shared library via NIDL header.
- **Optional stretch (Phase 7b):** Minimal Wasmtime/WASI 0.3 plugin call demo if host tooling is available.

### Out of Scope
- Universal auto-translation of C++/Python/Java headers or source.
- Automatic JNI/Swift/Go/C# generators (deferred post-MVP 2).

### Acceptance Criteria
- ABI layout mismatches caught at C compile time via generated static asserts.
- Valgrind/ASan confirms zero leaks or double-frees across 10,000 handle create/use/destroy iterations and error paths.

---

## MVP 3 — Runtime & Backend Vertical Slice (Phase 8)

**Goal:** A single-binary native HTTP/1.1 JSON API service backed by SQLite, deployed cleanly via container.

### In Scope
- `nxr-async` v0.1 (cooperative executor over `epoll` on Linux; cancellation tokens + timeouts).
- `nxr-server` v0.1: HTTP/1.1 server (bounded headers/body/concurrency), radix router, middleware chain (request-id, logging, error boundary), compile-time JSON codec (no reflection), typed env config with redacted secret fields, SQLite driver (via MVP 2 NIDL) with parameterized queries & transactions, `/healthz` & `/readyz`, graceful `SIGTERM` shutdown.
- Reference app: Task/Notes CRUD API with integration tests and `Dockerfile` (multi-stage, non-root).

### Out of Scope
- HTTP/2, HTTP/3, built-in ACME/TLS termination (behind reverse proxy in MVP 3; TLS option tracked separately), distributed queues, ORM, GraphQL, OAuth/SSO suite.

### Acceptance Criteria
- Passes integration test suite (CRUD, invalid JSON 400, SQL injection attempt parameterized, oversized body 413, graceful shutdown draining in-flight request).
- No crashes under bounded load test (`wrk`/`hey` or scripted client) with measured p50/p95/p99 latency and RSS reported honestly.

---

## MVP 4 — Android Hybrid UI & Headless Preview (Phases 9–10)

**Goal:** Render one simple declarative Nexa screen both headlessly (TUI + SVG) AND on Android (API 29+, 16 KB aligned native `.so`), with interactive local state and accessibility labels.

### In Scope
- Declarative UI builder lowering to **Layout IR** (column, row, stack, padding, gap, flex, text, button, input, scroll, image placeholder) + **Vector Scene Graph**.
- **Preview Engine (`nexa preview`):**
  - Headless **TUI** (ANSI terminal box renderer) with keyboard navigation/state toggles.
  - Headless **SVG** snapshot renderer (deterministic XML output, fixture state injection, mocked I/O).
  - Read-only local **Web Viewer** serving live SVG snapshots + component tree JSON over WebSocket/HTTP.
- **Android Host (`nxr-mobile` v0.1):** Thin Kotlin `Activity` + JNI bridge to 16 KB-aligned `.so` (`-Wl,-z,max-page-size=16384`), hybrid native controls for `EditText`/accessibility/buttons + vector canvas for custom shapes, state diff updates.

### Out of Scope
- iOS runtime/App Store builds, desktop GUI, WebAssembly browser renderer, complex custom animations/physics, universal pixel parity promise.

### Acceptance Criteria
- Headless golden SVG snapshot tests and TUI snapshot tests pass in CI without Android SDK or GPU.
- Android APK passes `zipalign` + ELF 16 KB segment alignment check (`readelf -l`) and runs on an API 35+ emulator/device (marked *untested* if CI lacks Android emulator).

---

## MVP 5 — Agent API, Safe Auto-Recovery & Ecosystem v0.1 (Phases 11–12)

**Goal:** Enable external coding agents and editors (via LSP 3.17/3.18) to inspect symbols, run bounded partial builds, and apply verified reversible patches without silent semantic corruption.

### In Scope
- Stable JSON-RPC / stdio **Agent API** (`nexa agent`) exposing: project graph summary, symbol lookup, slice-scoped AST/type info, structured diagnostics, Tier 0/1/2 fix proposals with confidence & blast-radius tags.
- Transaction engine: apply/preview/rollback patch with SHA-256 pre-image verification, inverse patch emission, and append-only JSONL audit log.
- Minimal **LSP 3.17** server (diagnostics, hover, go-to-definition, formatting, quick fixes for Tier 1).
- Supply-chain hardening baseline: lockfile digests, `SOURCE_DATE_EPOCH`, security audit checklist, fuzzing harness on lexer/parser/NIDL.

### Out of Scope
- Bundled LLM inference, autonomous unreviewed commits, public multi-tenant package registry hosting, full Nexa Studio desktop IDE.

### Acceptance Criteria
- Zero Tier 3 (behavior-altering) edits ever tagged `auto_apply: true`.
- Rollback test suite proves 100% byte-for-byte restoration after any applied patch transaction.
- Lexer/parser fuzz run finds zero crashes/UB across a defined corpus & budget.
