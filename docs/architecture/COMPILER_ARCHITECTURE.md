# Language & Compiler Architecture

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Covers:** Workstream 4 (Language Architecture) & Workstream 5 (Compiler Pipeline).  
> **Related ADRs:** [0001](../decisions/ADR-0001-implementation-language.md) (Impl Lang), [0002](../decisions/ADR-0002-dual-surface-syntax-model.md) (Dual Surface), [0003](../decisions/ADR-0003-compiler-backend-strategy.md) (Backends), [0004](../decisions/ADR-0004-memory-and-ownership-model.md) (Ownership), [0005](../decisions/ADR-0005-error-handling-model.md) (Errors), [0010](../decisions/ADR-0010-query-based-incremental-compilation.md) (Queries), [0011](../decisions/ADR-0011-concurrency-model.md) (Concurrency).

---

## PART A — Language Architecture (Workstream 4)

### 1. Compact and Pro Syntax Relationship

Both surfaces share **one reserved keyword namespace**, **brace-delimited `{ }` blocks** (no Python-style significant indentation — critical for error recovery and safe AI patch editing), **identical operator precedence**, and **identical evaluation order**.

| Construct | Pro Surface (explicit, review-first) | Compact Surface (concise, inference-first) | Canonical HIR Equivalent |
|---|---|---|---|
| Module header | `module app.math;` | `mod app.math` | `Module { path: "app.math" }` |
| Visibility | `public fn ...` / default private | `pub fn ...` / default private | `Visibility::Public` |
| Expression fn | `public fn add(a: i64, b: i64) -> i64 { return a + b; }` | `pub fn add(a: i64, b: i64) -> i64 = a + b` | `Fn { body: Block([Return(a + b)]) }` |
| Local binding | `let prefix: str = "hi ";` | `let prefix = "hi "` | `Let { ty: inferred/checked str }` |
| Statement end | Explicit `;` required | Newline-terminated (`;` optional) | Statement list |
| Tail return | `return expr;` | Implicit tail `expr` (or `return`/`ret`) | `Return(expr)` |
| Struct literal | `User { name: name, age: age }` | `User { name, age }` (field shorthand) | `StructLit { fields: ... }` |
| Error propagation | `let v: T = call()?;` | `let v = call()?` | `Match(call(), Ok(v)=>v, Err(e)=>return Err(From::from(e)))` |

**Validation Evidence (`poc/dual_surface_spike.py`, 2026-12-16):** Parsed representative Compact and Pro snippets into **byte-identical canonical HIR JSON** with verified bidirectional round-tripping (`Compact → Pro → HIR` and `Pro → Compact → HIR`). Measured lexical reduction on that small typed sample: **74 → 64 tokens (13.5% fewer)**, **271 → 232 chars (14.4% fewer)**. **Estimate:** Real-world savings rise toward 20–35% on UI trees and local-heavy functions, NOT 70–80%.

**Rule Against Divergence:** Any new construct must define both surface spellings (or explicitly mark a low-level feature like `unsafe` ABI layout attributes as Pro-canonical syntax still accepted inside both files). Keyword aliases (`mod`/`module`, `pub`/`public`, `ret`/`return`) are globally reserved so they never collide with identifiers.

### 2. Parser Strategy
- **Hand-written recursive descent + Pratt expression precedence** (chosen over parser generators like ANTLR/yacc for superior error messages, lossless trivia preservation, panic-mode recovery, zero build-time codegen deps, and IDE performance — same strategy as `rustc`, `rust-analyzer`, `clang`, `go/parser`).
- Produces a **lossless green/red Concrete Syntax Tree (CST)** preserving whitespace, comments, exact token spellings (`pub` vs `public`), and `Error` nodes for incomplete/invalid constructs.
- Surface dialect is detected per-file or auto-permissive in the parser (`nexa check` lints mixed styles when `[lint] style = "pro"` or `"compact"` is configured in `nexa.toml`).

### 3. Type System (Minimal Coherent v0.1)
- **Nominal static typing** with **local bidirectional Hindley-Milner-style inference** (within function bodies; **top-level function signatures and public struct fields require explicit types** — prevents spooky action-at-a-distance errors and preserves incremental query firewalls!).
- **Primitives:** `i8, i16, i32, i64, u8, u16, u32, u64, isize, usize, f32, f64, bool, char, unit` (`()`). Fixed two's-complement integer layout (aligned with C23).
- **Text & Sequences:** `str` (immutable borrowed UTF-8 slice), `String` (owned growable UTF-8), `[T; N]` fixed array, `Slice<T>` (`&[T]`), `Vec<T>` (`nxr-core`).
- **Sum & Product Types:** `struct`, tagged `enum` with payloads, built-in `Option<T>` (**no implicit `null`!**) and `Result<T, E>`.
- **No implicit lossy numeric conversions** (`i32` does not silently widen/narrow to `u32` or `f64`).
- **Deferred post-MVP 1:** Higher-kinded types, GADTs, dependent/refinement types, union subtyping (`A | B`), structural duck-typing, runtime reflection.

### 4. Generics & Traits Model
- **MVP 1:** Parametric generics (`fn id<T>(x: T) -> T`, `struct Pair<A, B>`) compiled via **monomorphization** (zero runtime boxing/vtables for value types; bounded recursion limit e.g. 64 to prevent infinite instantiation DoS).
- **Traits (Phase 4b / MVP 1 minimal):** Single-dispatch static trait bounds (`T: Display`, `T: Eq + Ord`, `trait` + `impl Trait for Type`), plus **dynamic trait objects (`dyn Trait`)** deferred to Phase 5b/7 only where needed for runtime polymorphism (fat pointer `{ data_ptr, vtable_ptr }`).
- **Orphan Rule:** To prevent diamond coherence ambiguity, `impl Trait for Type` is allowed only if either `Trait` or `Type` is declared in the current package.

### 5. Error Handling Model ([ADR-0005](../decisions/ADR-0005-error-handling-model.md))
- **Recoverable errors:** `Result<T, E>` + exhaustive `match` + postfix `?` operator (desugared in HIR). Compiler warns (`W0201`) on discarded `Result` values (`#[must_use]`).
- **Absence:** `Option<T>` — null pointers exist ONLY as raw pointers inside `unsafe` FFI blocks.
- **Unrecoverable bugs:** `panic(msg)` — **abort by default** (zero unwind table bloat, deterministic across C ABI boundaries). Optional catch-unwind restricted strictly to isolated test runners / server worker boundaries if added later.

### 6. Module & Package Model
- **Package** = unit of versioning/manifest (`nexa.toml`) containing one library root and/or binary targets.
- **Module** = explicit lexical namespace (`mod app.math` maps to `src/app/math.nx` or explicit module tree; no hidden global directory scanning magic).
- **Visibility:** `private` (default, module-local), `internal` / `pkg` (current package only), `pub` / `public` (exported to dependents).
- **Acyclic imports** between packages (strict DAG); intra-package module cycles allowed for types/functions resolved in two passes (declarations before bodies).

### 7. Ownership & Memory Model ([ADR-0004 v2](../decisions/ADR-0004-memory-and-ownership-model.md))
- **Value-first + Move-by-default** for non-`Copy` types (like `String`, `Vec<T>`, `File`, handles), inspired by Rust & Swift 6 `~Copyable`. Small POD primitives/structs marked `Copy` duplicate cheaply by memcpy.
- **Deterministic RAII drop:** Every owned value executes its `Drop` hook at end of lexical scope in reverse declaration order (explicit `defer` for ad-hoc cleanup). Recursive owned containers in `nxr-core` (lists/trees) MUST use **iterative `Drop`**.
- **Scoped Parameter Ownership Modes (no `'a` lifetime annotations in v0.1!):**
  - Default / `borrow x: T` — immutable shared borrow for the duration of the call.
  - `mut x: T` (exclusive mutable borrow, Swift `inout`-like) — law of exclusivity prevents aliasing two mutable borrows to the same root place across a call.
  - `take x: T` (consuming move) — transfers ownership into callee.
- **Exp 2B v2 Revisions ([EXP_2B_OWNERSHIP_WALKTHROUGH.md](../specification/EXP_2B_OWNERSHIP_WALKTHROUGH.md)):**
  - **Second-class `view(owner)` handles** (`!Copy`, `!Send`, `!Sync`, non-escaping) enable `VecIter` and slice views without `'a` syntax.
  - **Single-source return-borrow elision** (1 unambiguous input param); ambiguous multi-source borrow return rejected (`E0411`); audited `split_at_mut` disjoint projection primitive locks parent until both views drop.
  - **Closure captures:** non-escaping `scoped` borrowing closures vs. escaping `move` closures (`E0412`).
  - **Interior mutability:** `RefCell<T>`/`LocalCell<T>` (`!Sync`) and `Mutex<T>`/`Atomic<T>` (`Sync`) paired with `Shared<T>`/`LocalShared<T>`/`Weak<T>` + strong-cycle lint `W0420` (mutating bare `Shared<T>` rejected `E0407`).
  - **Cross-`.await` safety:** relocatable futures forbid raw local borrows across `.await` (`E0420`); self-referential futures opt into `PinFuture` (`~Move` after first poll, `E0421`).
- **Arenas (`Arena<T>`):** Explicit region allocation for ASTs, HTTP per-request scratch, and frame allocators.
- **Escape Hatch:** `unsafe { ... }` unlocks raw `*const T` / `*mut T` strictly for FFI & `nxr-core` internals.
- **Exp 2B Status:** **OQ-2 Design Gate Cleared** (`python3 poc/exp_2b_ownership_model.py` — 22/22 sub-cases PASS). Full CFG-based `nexa-borrow` implementation occurs in Phase 04.

### 8. Concurrency Model ([ADR-0011](../decisions/ADR-0011-concurrency-model.md))
- **MVP 1:** Single-threaded synchronous execution (keeps compiler & runtime lean).
- **Phase 8+:** Stackless `async fn` + `.await` lowered in MIR to explicit **state-machine structs** (zero GC, zero fiber-stack allocation overhead, maps cleanly to WASI 0.3 `future`/`stream`!).
- **Structured Concurrency:** `scope(|s| { s.spawn(...); })` guarantees child tasks cancel/join before leaving scope — prevents detached goroutine/task leaks.
- **Data-Race Safety:** Static `Send` / `Sync` (Share) marker constraints required on values captured across thread boundaries (inspired by Rust & Swift 6 SE-0414 region isolation).

### 9. Compile-Time Capabilities
- **MVP 1:** Typed `const` expressions (literals, arithmetic, simple pure ops evaluated by bounded interpreter with step limit).
- **Phase 7–11:** Restricted declarative derives (`#[derive(Debug, Eq, Clone, JsonCodec)]`) implemented inside the compiler (or later sandboxed Wasm transforms) — **NO arbitrary host-executing procedural macros** ([SECURITY_MODEL.md](../specification/SECURITY_MODEL.md) Threat T5).

### 10. FFI Semantics & Versioning
- `extern "C" fn ...` uses exact C ABI calling conventions, `repr(C)` layouts, and explicit `unsafe` call gates (wrapped safely via NIDL — see [INTEROP_ARCHITECTURE.md](INTEROP_ARCHITECTURE.md)).
- Editions (`edition = "2027"`) isolate breaking syntax/semantic evolution; see [COMPATIBILITY_STRATEGY.md](../specification/COMPATIBILITY_STRATEGY.md).

---

## PART B — Compiler Pipeline Architecture (Workstream 5)

### Pipeline Overview

```text
Source (.nx UTF-8)
  │
  ▼ [1] Lexer ─────────────> Token stream (+ trivia offsets)
  ▼ [2] Parser ────────────> Lossless Green/Red CST (w/ Error nodes)
  ▼ [3] AST Lowering ──────> Canonical Surface-Neutral AST (Compact == Pro)
  ▼ [4] Name Resolution ───> DefId Map + Import Graph + Scope Tables
  ▼ [5] Type/Sem Analysis ─> Typed HIR + Trait Obligations + Ownership Check
  ▼ [6] HIR Construction ──> Desugared IR (`?`, `for`, tail expr, match trees)
  ▼ [7] MIR Lowering ──────> Basic-block CFG + explicit Drop + Async SM + Mono
  ▼ [8] Optimization ──────> DCE, ConstProp, CopyProp, Inlining, Bounds Opt
  ▼ [9] Codegen Backend ───> C11/C23 (MVP 1) │ Cranelift (Dev) │ LLVM (Release)
  ▼ [10] Linker ───────────> Native ELF / Mach-O / PE / .so / Wasm Component
```

### Stage-by-Stage Specification

| Stage | Responsibility | Inputs → Outputs | Core Invariants | Error Handling | Data Ownership | Test Strategy | Incremental Potential | API Boundary |
|---|---|---|---|---|---|---|---|---|
| **1. Lexer** | UTF-8 validation, tokenization, keyword alias mapping, line/offset table | `SourceText (Arc<str>)` → `Vec<Token>` (byte spans) | Total function (every byte consumed); spans non-overlapping & sum to input length | Emit `Token::Error` + diagnostic `E0001..E0009` | Zero-copy slices referencing source `Arc<str>` | Snapshot tests, Unicode edge cases, fuzzing | Per-file; cached by content SHA-256 | Internal (tokens exposed to syntax highlighting via LSP) |
| **2. Parser** | Build lossless CST for Compact & Pro rules; recover cleanly | `Vec<Token>` → `GreenNode` (immutable CST) | Exact round-trip: `cst.text() == source`; depth ≤ 256 | Sync on `;`, `}`, `fn`, `pub`/`mod`; wrap junk in `Error` node | Immutable arena/refcounted green nodes (cheap structural sharing) | Golden CST dumps, malformed/truncated input suite, fuzzing | **High:** Reparse only changed file (later block-level incremental) | **Public read API** (`nexa-syntax`) for formatter, LSP, Agent |
| **3. AST Lower** | Strip trivia, normalize Compact/Pro forms (`= expr` → `Block([Return])`, implicit tail → `Return`) | `GreenNode` → `CanonicalAst` + `AstIdMap` | **No surface-dialect tags affect semantics**; deterministic `NodeId` | Skip `Error` CST nodes producing `Expr::Error` poison | Owned compact arenas indexed by `NodeId` | Dual-surface isomorphism tests (byte-identical HIR/AST JSON) | Per-file; **signature hash** extracted here for firewall! | Internal (stable `SymbolSpan` exposed to Agent API) |
| **4. Name Res** | Build module tree, resolve imports, bind lexical names, enforce visibility & duplicate checks | `PackageGraph` + `FileAst[]` → `ResolvedDefs` (`DefId` table) | Every identifier resolves to unique `DefId` or `ErrorDef`; no cyclic packages | Emit `E0100..E0199` + "did you mean" edit-distance hint | Interned symbol strings (`u32`) + indexed maps | Shadowing, private-leak, cycle, glob-import collision tests | **High:** Item-tree hash invariant — editing inside `fn` body preserves global `DefId`s | Internal (`DefId` lookup exposed via query API) |
| **5. Type & Ownership Analysis** | HM-style local inference, trait resolution, exhaustiveness check, `borrow`/`mut`/`take` & move/init checks | `ResolvedDefs` + `Ast` → `TypeckTables` + `BorrowErrors` | Poison `Ty::Error` suppresses cascading fake errors; every well-typed expr has concrete `Ty` | Emit `E0200..E0399` (types), `E0400..E0499` (borrow/move) w/ secondary spans | Per-function `TypeckResult` arena (dropped after MIR!) | 50+ negative diagnostic tests, generic instantiation limit test, move/use-after-move matrix | **Very High:** Per-function body query! Changing `fn foo`'s body NEVER reruns `fn bar` | **Public Query API** (`hover`, `type_of`, `diagnostics`) |
| **6. HIR** | Desugar `?`, `for` ranges, field shorthand, default args, pattern-match decision trees | `Ast` + `TypeckTables` → `HirCrate` | Uniform small core grammar; zero unresolved names/types | Internal ICE only if upstream invariant violated (guarded by asserts + bug report URI) | Flat typed arenas (`HirBody`) | HIR snapshot tests (`--emit=hir`), match exhaustiveness matrix | Per-function body | Internal (debug dump `--emit=hir`) |
| **7. MIR** | Lower HIR to SSA-ish/place-based CFG basic blocks; **explicit `StorageLive`/`Drop` insertion**; `async` state-machine transform; monomorphization | `HirCrate` → `MirModule` (monomorphized) | No nested control expressions; explicit terminators; every moved/dropped path balanced; verified by `MirValidator` | `MirValidator` invariant pass catches malformed CFG before codegen | Value/Block vectors per `MirFn` | CFG dump tests, drop-order tests, ASan leak tests, `async` poll tests | Per-monomorphized instance cached by `(DefId, Substs, body_hash)` | **Frozen Internal Boundary** feeding `nexa-codegen` |
| **8. Opt Passes** | Target-independent dead-code elim, const folding, copy prop, branch simplify, small fn inline, bounds-check hoisting | `MirModule` → `MirModule` | Semantics-preserving (verified via differential `-O0` vs `-O2` test runs) | None (pure transforms) | In-place per-function mutation | Differential testing (unopt == opt output on all tests) | Per-function (inlining tracks callee dep edges in query graph) | Internal |
| **9. Codegen** | Translate validated MIR + ABI metadata into target representation | `MirModule` + `TargetSpec` → `.c` / `.o` / `.ll` | Exact `repr(C)` layout; identifier mangling; checked UB rules; panic calls abort | ICE diagnostics with source span of offending `DefId` | Streaming emitter / per-object buffer | Differential tests across backends; UBSan/ASan; ABI `_Static_assert` | Per-CGU (codegen unit) object cache keyed by MIR hash + flags | **Plugin Trait (`nexa-codegen`)** |
| **10. Linker** | Combine compiled object files + `nxr-*` static libs + system/FFI libs into executable or `.so` | `Object[]` + `LinkSpec` → Binary / `.so` | 16 KB ELF alignment on Android (`-Wl,-z,max-page-size=16384`); reproducible flags | Parse linker errors (undefined symbol) back into structured JSON hint | Temp dir cleaned atomically on completion | End-to-end run tests + `readelf -l` alignment check | Skip relink if input object hashes unchanged | Managed by `nexa-build` |

### Backend Trade-Off Summary ([ADR-0003](../decisions/ADR-0003-compiler-backend-strategy.md))

| Backend | Phase | Role | Pros | Cons |
|---|---|---|---|---|
| **Backend 0: C11/C23 Emitter** (`→ gcc/clang`) | **Phase 5a (MVP 1)** | Bootstrap native backend | Works today with GCC 12.2.0; zero LLVM bloat; trivial C ABI; instant `-fsanitize=address,undefined` verification | Host C compiler spawn overhead; indirect debuginfo; careful UB-free emission required; no direct Wasm/JIT |
| **Backend 1: Cranelift** | **Phase 5b** (req. Rust toolchain) | Fast dev/incremental backend | Rust-native, Apache-2.0, x86-64/AArch64/RISC-V, ~6–10× faster than LLVM-opt | Needs per-function cache/JIT to beat LLVM-cheap decisively [1](https://goals.rust-lang.org/2026/improve-cg_clif-performance.html); weaker peak optimization & debug stepping |
| **Backend 2: LLVM (22/23)** | **Phase 12** | Optimizing release & cross backend | Peak runtime perf, LTO/PGO, DWARF/CodeView, iOS/Android/Wasm targets | Multi-GB dependency, slow compile times, C++ API churn |
| **Custom Native Backend** | **Rejected** | N/A | Full control | Huge effort & ABI/regalloc bug risk; starves language/runtime work |

### Public vs. Internal API Boundaries

- **Stable Public APIs:** `nexa-diag` JSON schema (`v1`), `nexa-syntax` lossless CST query helpers, `nexa-query` facade (`diagnostics`, `hover`, `goto_def`, `references`, `format`, `symbol_summary`), CLI `--emit=ast|hir|mir|c` (debug inspection, best-effort format).
- **Unstable Internal APIs:** Exact MIR struct fields, internal `DefId` numbering across rebuilds, backend-private optimization metadata.

---

## References

1. Rust 2026 Goal: Improve `rustc_codegen_cranelift` — <https://goals.rust-lang.org/2026/improve-cg_clif-performance.html>
2. `poc/dual_surface_spike.py` (Phase 01 internal spike, verified 2026-12-16).
