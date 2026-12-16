# Interoperability, NIDL & Framework Adapter Architecture

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Covers:** Workstream 8 (12-Language Interop Matrix, NIDL Contract System, Framework Adapter Engine).  
> **Related ADR:** [ADR-0007](../decisions/ADR-0007-interop-and-nidl-strategy.md).

---

## 1. Fundamental Policy: Explicit Boundaries Over Magic Translation

> **EXPLICIT REJECTION:** Nexa **does NOT claim** and **will NOT pursue** universal automatic source-to-source translation between arbitrary languages (e.g., auto-converting full Python, C++, Java, Kotlin, JavaScript, Swift, or Go codebases into idiomatic safe Nexa).
>
> **Why?** Source languages carry incompatible semantic foundations: dynamic monkey-patching/metaclasses (Python), prototypes/eval (JS), template metaprogramming & ADL/exceptions/unstable ABI (C++), tracing GC + reflection + finalizers (JVM/C#/Go), implicit pointer aliasing & UB (C/C++), and Objective-C/ARC runtime rules (Swift). Naive auto-translation produces fragile, unmaintainable, unsound code. Instead, Nexa provides **explicit, contract-checked interop boundaries (NIDL)** and **curated, contract-bound adapters**.

---

## 2. Two-Tier Interop Strategy

1. **Tier 1 — Universal Substrate (`extern "C"` + NIDL + Wasm Component Model):**
   - **C ABI** is the lowest-common-denominator native boundary for trusted libraries in the same address space.
   - **WebAssembly Component Model (WIT / WASI 0.3)** [1](https://bytecodealliance.org/articles/WASI-0.3) is the sandboxed boundary for untrusted plugins and polyglot components.
2. **Tier 2 — Language & Framework Adapter Engine:**
   - Generates **thin, audited boundary glue** (`.h`, Python `ctypes`/`cffi` module, Kotlin JNI stub, JVM 22+ FFM bindings, TS/Node N-API glue) strictly from a declared `.nidl` contract — never guessing ownership from arbitrary foreign headers or source code!

---

## 3. 12-Language Interoperability Matrix

| Language | ABI / Runtime Boundary | Binding Approach | Data & Type Mapping | Ownership & Lifetime | Error Translation | Threading / Async | Toolchain Deps | Packaging Impact | Security Risks | MVP Feasibility | Unsupported Semantics |
|---|---|---|---|---|---|---|---|---|---|---|---|
| **1. C** | Direct **C ABI** (SysV/AAPCS64/Win64) | `extern "C"` + **NIDL** `.h` + `_Static_assert` | Fixed ints, floats, `repr(C)` structs, enums, ptr+len slices | Explicit: `borrow` (call-scoped), `take` (callee frees), opaque handle + `destroy` | Tagged status struct / integer enum → Nexa `Result<T, E>` | Caller thread; sync calls block reactor → offload blocking calls | `gcc`/`clang` | Zero extra runtime; links `.a`/`.so` | UB, buffer over-read, null ptr, double free (`unsafe` gated) | **MVP 2 (Ph 7a) — Tier 1** | Varargs (`...`), bitfields (layout-fragile), preprocessor macros, `setjmp`/`longjmp` |
| **2. C++** | No stable C++ ABI; wrap via **`extern "C"` shim** | Hand/NIDL-declared C facade over C++ classes | Flat POD / opaque handle `void*` for classes | C++ ctor/dtor wrapped behind explicit `create`/`destroy` handles | Catch C++ exceptions inside shim → return status code (**never unwind across ABI!**) | Explicit thread-affinity contract on handles | C++17/20 compiler (`g++`/`clang++`) | Links `libstdc++`/`libc++` (ABI clash risk!) | Exception escape = instant UB; iterator invalidation; ODR violations | **Low/Manual shim only (Ph 7d+)** | Templates, virtual inheritance, overloading, ADL, STL ABI types, move ctors (unless Swift-like future clang bridge) |
| **3. Rust** | **C ABI** (`extern "C"`, `#[repr(C)]`) or **WASM Component** | NIDL → matching Rust `cbindgen`/WIT bindings | 1:1 scalars, `repr(C)` structs, fat ptr `(ptr, len)` slices, `Result`→tagged enum | Strongest fit (both move/RAII!); explicit transfer via `Box::into_raw`/`from_raw` | `Result<T, E>` → C status; `catch_unwind` at Rust boundary (`panic=abort` alt.) | Both `Send`/`Sync` friendly; async via WASI 0.3 / callback poll | `rustc`/`cargo` (optional for consumers) | Static `.a` or `.so` | `unsafe` glue bugs, allocator mismatch (free on creator side!) | **High (Ph 7a/7b) — easy via C ABI** | Generics, Rust lifetimes, trait objects, Rust-native `String`/`Vec` layout (unstable!) |
| **4. Java** | **ART/JNI** (Android) or **OpenJDK 22+ FFM API** (JEP 454) [2](https://openjdk.org/projects/jdk/25/jeps-since-jdk-21) | NIDL → FFM `MemorySegment`/`Arena` bindings (server/desktop); JNI stub (Android) | UTF-8 ↔ UTF-16 copy at boundary; primitives direct; direct `ByteBuffer` zero-copy | JVM GC vs. Nexa RAII → explicit `Arena`/handle `close()`; JNI local/global ref guards | Check JVM pending exception immediately → Nexa `Err`; never throw out of native | Attach/detach native thread to JVM; virtual-thread pinning check (JEP 491) | JDK 25+ (`jextract`) or Android NDK r28+/r30+ | `.so` bundled in JAR/AAB (`jniLibs`, 16 KB aligned on Android!) | JNI crash corrupts JVM; ref leaks; JDK 24+ restricts native access (`--enable-native-access`, JEP 472) | **Medium (Ph 7c / Ph 9 Android JNI)** | Java inheritance/proxies, runtime reflection, dynamic classloading, checked exceptions |
| **5. Kotlin** | **JVM/ART (JNI/FFM)** or Kotlin/Native **C ABI** | Same as Java on Android/JVM; C header for K/N | Same as Java + nullability maps cleanly to `Option<T>`! | Same as Java; K/N has its own GC/ARC | Suspend fns bridged via completion callbacks / `Result` | Coroutine dispatcher bridges to `nxr-async` blocking/callback pool | Kotlin 2.x (K2) / Gradle / AGP (only in host shell) | Thin Kotlin shell + `.so` in AAB | Version skew w/ Gradle/AGP/Compose [3](https://kotlinlang.org/docs/multiplatform/compose-compatibility-and-versioning.html) | **Medium-High for Android shell (Ph 9)** | Kotlin inline reified generics, compiler plugins (Compose compiler), coroutines internal state |
| **6. Python** | **CPython C-API (Limited ABI / PEP 803)** or **`ctypes`/`cffi`** [4](https://blog.python.org/2026/12/python-3153-31411/) | NIDL → `ctypes`/`cffi` Python wrapper (MVP 2) or native `.abi3.so` module later | UTF-8 str copy, int/float, NumPy/buffer-protocol zero-copy slices | Python refcount vs. Nexa handle (`__del__` + `with` context manager!) | Status code → Python Exception subclass | **Release GIL** during heavy Nexa compute; watch PEP 779 free-threaded `t`-builds! | Python 3.11+ (3.14+/3.15 free-threaded) | Platform wheel (`.so`) | GIL deadlocks, borrowed-buffer mutation, Python exception leak | **High (Ph 7a via `ctypes`/C ABI)** | Dynamic attributes, monkey-patching, arbitrary Python objects, generators/async event loop fusion |
| **7. JavaScript** | **Node-API (N-API)** addon or **WebAssembly Component** | NIDL → WASM (browser/edge) or N-API C shim (Node 24/26 / Bun 1.4) | JSON/UTF-8, `ArrayBuffer`/`TypedArray` views (careful lifetime!) | GC finalizer (`FinalizationRegistry` / N-API) + explicit `.dispose()` | Status → rejected `Promise` / `Error` | Offload CPU work via `napi_async_work` to avoid blocking JS event loop | Node headers / `wasm-tools` | Native `.node` binary or `.wasm` | JS callback re-entrancy, `eval`/prototype pollution in host | **Medium (WASM Ph 7b; N-API Ph 7d+)** | Prototypes, `this` binding, `Proxy`, dynamic `typeof`, DOM direct binding (use postMessage/host ABI) |
| **8. TypeScript** | Same runtime as JS; **compile-time `.d.ts` contract** | NIDL emits **`.d.ts`** types + matching N-API or WASM glue | Discriminated unions ↔ Nexa enums; `T \| null` ↔ `Option<T>`; exact numeric caveat (`number` is IEEE `f64` → `i64` uses `bigint`!) | Same as JS | Typed `Result` union or thrown `Error` | Same as JS | TS 6/7 (`tsc` — note TS 7.0 lacks programmatic API [5](https://devblogs.microsoft.com/typescript/announcing-typescript-7-0/)) | Types + `.node`/`.wasm` | Lossy `i64`→`number` silent truncation if `bigint` skipped! | **Medium (`.d.ts` emission alongside JS)** | Structural mapped/conditional types, `any`, runtime decorators |
| **9. Swift** | **C ABI** (Clang modulemap) or bidirectional Swift 6 C++ bridge | NIDL emits `.h` + `module.modulemap` (Swift consumes cleanly!) | `struct`, `enum`, `Option<T>`↔`Optional`, `~Copyable` maps move-only handles! [6](https://www.swift.org/blog/announcing-swift-6/) | Swift ARC / `~Copyable` `deinit` matches Nexa RAII well | Status → Swift typed `throws` wrapper | Swift 6 actor isolation / `Sendable` checks at boundary | Apple Xcode/Swift toolchain (macOS/iOS) | XCFramework (signed) | Unverified without Apple CI runner; ABI stability macOS/iOS vs Linux | **Low-Medium (Post-MVP; C ABI ready, CI absent)** | Swift protocols w/ assoc types, macros, Obj-C dynamic messaging, SwiftUI |
| **10. Go** | **`cgo`** (C ABI) or **Wasmtime / WASI** | NIDL → `.h` consumed by `cgo` (or Go→C-shared `.so`) | Scalars, copied slices/strings (`C.CBytes`/`C.GoString`) | **Go GC pinning rule:** Go pointers must NOT escape into Nexa across calls! | `(val, err)` ↔ `Result` | `cgo` thread/scheduler overhead (~30% faster in Go 1.26, still costly [7](https://go.dev/blog/17years)); batch calls! | Go 1.26/1.27 | `.so` (disables pure-Go static linking [8](https://go.dev/doc/go1.27)) | Pointer escape panic, Go runtime init/signal handler clash inside `.so` | **Low-Medium (Ph 7d+; batch C ABI only)** | Goroutines, channels, Go interfaces, `reflect`, garbage-collected structs |
| **11. C# (.NET)** | **P/Invoke** / NativeAOT `[UnmanagedCallersOnly]` (.NET 10 LTS) [9](https://www.brainvire.com/blog/all-you-need-to-know-about-net-native/) | NIDL → `LibraryImport` (source-gen P/Invoke) `.cs` stub | Blittable structs, UTF-8 `Span<byte>`, `SafeHandle` for opaque handles | `SafeHandle` / `IDisposable` calls Nexa `destroy` | Status → C# `Exception` wrapper | Avoid blocking .NET ThreadPool; async via callback/TaskCompletionSource | .NET 10 SDK | Platform `.so`/`.dll` inside NuGet `runtimes/` | GC relocation if unpinned (`fixed`), AOT reflection limits [9](https://www.brainvire.com/blog/all-you-need-to-know-about-net-native/) | **Low (Post-MVP, community/Ph 7d+)** | Delegates w/ GC closures, LINQ expressions, dynamic COM, reflection emit |
| **12. WebAssembly** | **Wasm Component Model Canonical ABI (WIT / WASI 0.3)** [1](https://bytecodealliance.org/articles/WASI-0.3) | **NIDL ↔ WIT** bijective mapping for shared subset! | `record`, `variant`, `enum`, `option`, `result`, `list`, `string`, `map` (0.3.1), `resource` | Handle tables inside canonical ABI; **zero shared host memory!** | First-class `result<T, E>` | **Native WASI 0.3 `async func`, `future<T>`, `stream<T>`!** | `wasm-tools`, Wasmtime 46+ | Single portable `.wasm` component | Linear-memory sandbox escape (mitigated by Wasmtime isolation, fuel, mem caps) | **High (Ph 7b plugin host; Ph 12 guest target)** | Raw pointers, shared-memory threads (experimental in WASI), OS-specific syscalls |

---

## 4. NIDL (Nexa Interface Definition Language) Design

**Goal:** One declarative, language-neutral contract file (`.nidl`) describing **data layout, ownership transfer, errors, versioning, and optional async** — designed to stay **conceptually aligned with WIT** so native C ABI and Wasm Component Model share one mental model.

### Example NIDL v0.1 Contract

```nidl
package nexa:sqlite@0.1.0;

/// Explicit error variants — never exceptions across the boundary.
enum DbError {
    open_failed,
    constraint_violation,
    invalid_utf8,
    busy,
    internal,
}

/// Opaque resource handle — destructor is mandatory!
resource Connection {
    static fn open(path: borrow str) -> result<take Connection, DbError>;
    fn exec_sql(self: borrow Connection, sql: borrow str, params: borrow list<SqlValue>) -> result<u64, DbError>;
    // Compiler guarantees `nx_sqlite_connection_destroy(Connection*)` is emitted and checked.
}

variant SqlValue {
    null_val,
    int64(i64),
    float64(f64),
    text(copy str),
    blob(copy list<u8>),
}
```

### Mandatory Ownership Qualifiers on Every Non-Scalar Boundary Type

- **`borrow T`**: Valid **only** for the duration of the synchronous call; callee MUST NOT store or free the pointer.
- **`take T`**: Ownership transfers across the boundary; receiver becomes responsible for calling the matching creator-side destructor.
- **`copy T`**: Deep-copied into receiver's allocator; both sides own independent memory.
- **`out` / `result<T, E>`**: Explicit tagged union with discriminant; **C ABI never receives raw unvalidated `T` alongside unchecked error code**.

### Generated Artifacts & ABI Safety Checks (`nexa nidl`)

1. **Safe Nexa wrapper module** (hides `unsafe extern "C"` behind idiomatic RAII structs whose `Drop` calls `destroy`).
2. **C header (`.h`)** with namespaced prefixes (`nx_sqlite_...`), fixed-width `<stdint.h>`, `<stddef.h>`, version getter (`nx_sqlite_abi_version()`).
3. **Compile-time C layout assertions** (`_Static_assert(sizeof(...) == ...)` & `offsetof(...)`) catching struct padding/alignment drift immediately!
4. **Optional adapter outputs (Ph 7b+):** `.wit` (Wasm Component), `.py` (`ctypes`/`cffi`), `.d.ts` (TypeScript), `.kt` (Android JNI).

---

## 5. Framework Adapter Engine Architecture

Rather than claiming universal translation, the **Framework Adapter Engine** is a **registry of small, version-pinned, contract-verified bridge packs**:

```text
  [Upstream Library / Runtime]   (e.g., SQLite 3.x, Python NumPy, Android CameraX)
               │
               ▼  (Explicit `.nidl` contract + capability declaration + compat range)
  [Adapter Manifest (`adapter.toml`)]
     • Supported upstream versions (Compatibility Registry)
     • Verified memory/ownership tests & fuzz harness
     • Declared permissions & `unsafe` audit count
               │
               ▼  (`nexa nidl` codegen + thin hand-audited shim)
  [Safe Typed Nexa Package API]
```

**Admission Rules for Official Adapters:** Every adapter MUST pass (1) ABI layout static asserts, (2) 10,000-iteration create/use/error/destroy leak test under ASan, (3) version compatibility test against declared minimum/maximum foreign version, and (4) explicit documentation of **unsupported features** of the wrapped library.

---

## 6. Sources

1. Bytecode Alliance, *WASI 0.3 Launched* — <https://bytecodealliance.org/articles/WASI-0.3>
2. OpenJDK 25 JEPs (FFM JEP 454, JEP 472, JEP 491) — <https://openjdk.org/projects/jdk/25/jeps-since-jdk-21>
3. Compose Multiplatform Compatibility — <https://kotlinlang.org/docs/multiplatform/compose-compatibility-and-versioning.html>
4. Python 3.15.3 & Free-Threaded Stable ABI (PEP 803) — <https://blog.python.org/2026/12/python-3153-31411/>
5. Announcing TypeScript 7.0 — <https://devblogs.microsoft.com/typescript/announcing-typescript-7-0/>
6. Announcing Swift 6 (`~Copyable` & C++ interop) — <https://www.swift.org/blog/announcing-swift-6/>
7. Go Turns 17 (`cgo` overhead) — <https://go.dev/blog/17years>
8. Go 1.27 Release Notes — <https://go.dev/doc/go1.27>
9. .NET 10 Native AOT — <https://www.brainvire.com/blog/all-you-need-to-know-about-net-native/>
