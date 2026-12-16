# Technology & Competitor Evaluation

> **Document Status:** Phase 01 Research Baseline (2026-12-16)  
> **Methodology:** Grounded in official documentation, standards repositories, release notes, and published benchmarks retrieved during Phase 01. Every section clearly distinguishes **Fact** (cited external source), **Estimate** (bounded engineering judgment), and **Recommendation** (lesson applied to Nexa).  
> **Note on Versions:** All version facts reflect publicly released status as of December 2026.

---

## 1. Comparative Languages Matrix

| Technology | Latest Verified Baseline (Dec 2026) | Compilation / Execution | Type System | Memory / Resource Model | Concurrency | Primary FFI | Key Trade-off for Nexa |
|---|---|---|---|---|---|---|---|
| **Rust** | Stable 1.100.1 (2026-11-27); Edition 2024 [1](https://blog.rust-lang.org/releases/) [2](https://devopen.io/rust-release-date/) | AOT via LLVM (alt. Cranelift in dev) | Static, nominal, Hindley-Milner-like local inference, traits, lifetimes | Ownership/affine move + borrow checker + RAII; zero GC | OS threads + stackless `async`/`await` + `Send`/`Sync` | Zero-cost C ABI (`extern "C"`) | Gold standard for safety & native perf; explicit lifetimes & slow LLVM builds hurt ergonomics |
| **Kotlin** | 2.x (K2 default since 2.0; 2.4+ drops legacy compiler) [3](https://kotlinlang.org/docs/whatsnew20.html) [4](https://kotlinlang.org/docs/k2-compiler-migration-guide.html) | JVM bytecode + Kotlin/Native (LLVM) + JS + Wasm | Static, null-safety, smart casts, reified inline generics | Tracing GC (JVM/ART); RC/GC hybrid on Native | Coroutines (CPS suspend fns) + structured concurrency | JNI / JVM calls; C-interop cinterop (Native) | K2 unified frontend (~94% speedup in Anki-Android clean build [4](https://kotlinlang.org/docs/k2-compiler-migration-guide.html)) validates shared semantic IR; Gradle/JVM overhead is heavy |
| **Swift** | Swift 6.x [5](https://www.swift.org/blog/announcing-swift-6/) | AOT via LLVM; Embedded Swift subset | Static, value structs, protocols, `~Copyable` noncopyable generics [5](https://www.swift.org/blog/announcing-swift-6/) | ARC + opt-in unique ownership (`~Copyable`, `consuming`/`borrowing`) | Actors, structured `async`/`await`, region-based isolation (SE-0414) [6](https://developer.apple.com/videos/play/wwdc2024/10136/?time=1723) | Direct C + bidirectional C++ (incl. move-only → `~Copyable`) [5](https://www.swift.org/blog/announcing-swift-6/) | Closest modern precedent to Nexa's ownership ergonomics + Embedded mode; Apple-ecosystem gravity limits non-Apple tooling |
| **Dart / Flutter** | Flutter 3.50 docs (Impeller default iOS/Android API 29+/desktop by 3.47) [7](https://docs.flutter.dev/perf/impeller) | JIT (hot reload dev) + AOT native (prod) | Static, sound null safety, class-based + generics | Tracing GC (generational/isolate-local) | Single-threaded event loop per Isolate + message passing | `dart:ffi` (sync C ABI), MethodChannel/JNIgen/Pigeon [8](https://docs.flutter.dev/interop/dart-ffi) | Impeller offline shader precompilation solves jank; GC + Dart engine weight & pixel-ownership trade off native feel |
| **Go** | Go 1.27 (2026-08-19) [9](https://go.dev/doc/go1.27) | Fast AOT native (custom backend + static linking default) | Static, structural interfaces, generics, minimal inference | Tracing GC (Green Tea GC default in 1.26; 10–40% overhead drop) [10](https://go.dev/blog/17years) | M:N goroutines + channels + `goroutineleak` profiler (GA 1.27) [9](https://go.dev/doc/go1.27) | `cgo` (~30% faster baseline in 1.26, still heavier than raw C ABI) [10](https://go.dev/blog/17years) | Exceptional compile speed, static binaries & ops simplicity; GC + `cgo` friction hurt embedded/systems/mobile library roles |
| **TypeScript** | TS 7.0 native Go port (2026-07-08; 8–12× faster builds); TS 7.1 RC (Dec 2026) [11](https://devblogs.microsoft.com/typescript/announcing-typescript-7-0/) | Type-erased to JS (native Go typechecker `tsc` in 7.0) | Structural, gradual, rich unions/conditional types | Host JS engine GC (V8/JSC) | Host event loop (Promises, async/await, Workers) | Host JS/N-API/Wasm | Structural ergonomics & IDE UX are unmatched; native port lesson proves compiler speed matters—and API breakage (no TS 7.0 programmatic API [11](https://devblogs.microsoft.com/typescript/announcing-typescript-7-0/)) hurts ecosystems |
| **Python** | 3.15.3 & 3.14.11 (2026-12-08); PEP 779 free-threading supported in 3.14+ [12](https://blog.python.org/2026/12/python-3153-31411/) | Bytecode VM + adaptive specializing interpreter + experimental JIT (7–8% x86-64 / 11–12% ARM64 speedup in 3.15) [12](https://blog.python.org/2026/12/python-3153-31411/) | Dynamic; optional static typing (PEPs, typing) | Refcounting + cycle GC | Asyncio + threads (GIL default; `t`-build GIL-free opt-in) [13](https://pydevtools.com/handbook/explanation/what-is-pep-779/) | CPython C-API (stable ABI PEP 803 for free-threading [12](https://blog.python.org/2026/12/python-3153-31411/)), `ctypes`, `cffi` | Best AI/data ecosystem; dynamic runtime semantics make automatic source translation infeasible |
| **Java** | OpenJDK 25 LTS [14](https://openjdk.org/projects/jdk/25/jeps-since-jdk-21) | Bytecode + HotSpot Tiered JIT (+ AOT class loading JEP 483) [14](https://openjdk.org/projects/jdk/25/jeps-since-jdk-21) | Static, nominal, OO, records, sealed classes | Tracing GC (G1/ZGC) | Virtual threads (JEP 491 unpinned `synchronized`) + Scoped Values (JEP 506) [14](https://openjdk.org/projects/jdk/25/jeps-since-jdk-21) | **FFM API** (JEP 454 finalized in JDK 22) + JNI (restricted JEP 472) [14](https://openjdk.org/projects/jdk/25/jeps-since-jdk-21) | Mature server tooling; FFM `Arena`/`MemorySegment` is a major upgrade over JNI for Nexa→JVM host calls |
| **C / C++** | C23 (ISO/IEC 9899:2024; GCC 15+ default `-std=gnu23`) [15](https://gcc.gnu.org/onlinedocs/gcc/Standards.html); partial C++26 in Clang 22/23 [16](https://releases.llvm.org/) | AOT native (GCC, Clang/LLVM, MSVC) | Static, weak/unsafe conversions (C); complex templates/concepts (C++) | Manual `malloc`/RAII/smart pointers; UB hazards | OS threads, atomics, C++20 coroutines | **The universal C ABI** (C); mangled/unstable ABI (C++) | C ABI is mandatory interop substrate; C++ ABI/template/header complexity rejects direct native mapping |
| **C# (.NET)** | .NET 10 LTS (2025-11-11, EoS 2028-11-14) [17](https://www.brainvire.com/blog/all-you-need-to-know-about-net-native/) | RyuJIT + NativeAOT (IL→native) | Static, nominal, generics, nullable ref types | Tracing GC (DATAS dynamic sizing) | Task/async-await + ThreadPool | P/Invoke, NativeAOT `UnmanagedCallersOnly` | NativeAOT trims runtime & cuts cold start, though dynamic loading/reflection emit break under AOT [17](https://www.brainvire.com/blog/all-you-need-to-know-about-net-native/) |

---

## 2. Detailed Technology Notes & Lessons for Nexa

### 2.1 Rust
- **Architecture & Tooling:** Cargo (`Cargo.toml`, `Cargo.lock`, Resolver v3 in Edition 2024 [18](https://doc.rust-lang.org/cargo/reference/resolver.html)), `rust-analyzer` with Salsa incremental query database [19](https://github.com/rust-lang/rust-analyzer/blob/d7c99931d05e3723d878bea5dc26766791fa4e69/docs/dev/architecture.md), 6-week release train + opt-in editions [2](https://devopen.io/rust-release-date/).
- **Facts:** Edition 2024 stabilized in Rust 1.85.0 (2025-02-20); Rust 1.100.1 shipped 2026-11-27 [1](https://blog.rust-lang.org/releases/). `rustc_codegen_cranelift` exists as a faster-dev backend, yet in Feb 2026 Zed incremental benchmarks on 16 cores it was only 5% faster (`debug-info=none`) to 12% faster (`line-tables-only`) end-to-end than LLVM without caching/JIT [20](https://goals.rust-lang.org/2026/improve-cg_clif-performance.html).
- **Recommendation for Nexa:** Adopt Cargo's **edition + lockfile + workspace** model, `rust-analyzer`'s **Salsa query-firewall invariant**, and Rust's **trait + `Result`/`Option` + C ABI** semantics — while avoiding explicit lifetime syntax in MVP 1 and avoiding coupling the core compiler to LLVM alone.

### 2.2 Kotlin
- **Facts:** K2 compiler unified semantic analysis across JVM, Native, Wasm, and JS, yielding up to 94% build speedups (Anki-Android clean build 57.7s → 29.7s) [4](https://kotlinlang.org/docs/k2-compiler-migration-guide.html). Compose Multiplatform 1.13.0 targets Android API 21+ with strict version coupling to Kotlin/Gradle/AGP [21](https://kotlinlang.org/docs/multiplatform/compose-compatibility-and-versioning.html).
- **Recommendation for Nexa:** K2 proves that **one unified semantic frontend** pays huge speed and maintenance dividends — directly validating Compact+Pro → shared HIR. Avoid Compose/Gradle-style tight multi-plugin version matrices.

### 2.3 Swift
- **Facts:** Swift 6 combines ARC default ergonomics with `~Copyable` noncopyable types across generics, `Optional`, `Result`, and protocols, plus region-based isolation (SE-0414) for data-race safety without annotating every type `Sendable`, plus **Embedded Swift** (no runtime metadata/reflection, full generic specialization) [5](https://www.swift.org/blog/announcing-swift-6/) [6](https://developer.apple.com/videos/play/wwdc2024/10136/?time=1723).
- **Recommendation for Nexa:** Strongest reference for Nexa's ownership design ([ADR-0004](../decisions/ADR-0004-memory-and-ownership-model.md)) and zero-reflection `nxr-core` profile.

### 2.4 Dart & Flutter
- **Facts:** Dual JIT (dev hot reload) + AOT (prod native); Impeller offline shader compilation eliminates runtime shader compilation jank (default on iOS, Android API 29+ Vulkan with OpenGL fallback, and desktop by Flutter 3.47; web still uses Skia) [7](https://docs.flutter.dev/perf/impeller). `dart:ffi` runs synchronously on the caller thread, requiring isolates for blocking native work [8](https://docs.flutter.dev/interop/dart-ffi).
- **Recommendation for Nexa:** Borrow **offline shader/display-list discipline** and **non-blocking FFI thread separation**. Do NOT copy Dart's isolate-mandatory GC model or mandate Flutter's engine weight.

### 2.5 Go
- **Facts:** Go 1.27 (Aug 2026) ships GA `goroutineleak` profiler (GC reachability-based leak detection), Green Tea GC (default since 1.26, 10–40% GC drop), size-specialized small allocators (up to 30% faster), static internal linking default, ~30% faster `cgo` baseline [9](https://go.dev/doc/go1.27) [10](https://go.dev/blog/17years).
- **Recommendation for Nexa:** Emulate Go's **zero-friction single binary CLI, fast static builds, and built-in leak diagnostics/profiling** — without copying Go's mandatory GC or implicit heap-escaping goroutine semantics.

### 2.6 TypeScript, Node.js, Deno, and Bun
- **Facts:**
  - **TypeScript 7.0** (July 2026) rewrote the compiler in Go for 8–12× faster full builds via native speed + shared-memory parallelism; **critical warning**: shipping 7.0 without a stable programmatic API broke tools like `typescript-eslint`, Volar, and template checkers until TS 7.1 [11](https://devblogs.microsoft.com/typescript/announcing-typescript-7-0/).
  - **Node.js**: OpenJS-governed; v24 LTS ("Krypton", active→maintenance Oct 2026), v26 LTS (Oct 2026), v22 EOL Apr 2027. Built-in type stripping (Stability 2 in v24.12+, whitespace-erasing only, no typecheck) and `--permission` model (Stability 2 in v22.13+, renamed in v24) [22](https://strapi.io/blog/bun-vs-nodejs-performance-comparison-guide).
  - **Bun**: Acquired by Anthropic (Dec 2025, MIT-licensed), JSC-based; Bun 1.4.0 (Aug 2026) rewrote core Zig→Rust [22](https://strapi.io/blog/bun-vs-nodejs-performance-comparison-guide).
  - **Deno**: Reported Oct 2026 notice of winding down active runtime development after a 1-year support window (keeping MIT open source & JSR) [23](https://github.com/JensWinter/StadtratWatch-web/issues/535) — **Caveat:** treat as secondary issue-cited report until verified against official Deno blog before making any dependency decision; irrelevant to Nexa core since Nexa rejects embedding JS runtimes.
- **Recommendation for Nexa:** **Freeze Nexa's programmatic compiler/Agent API early** (learn from TS 7.0's API break). Consider Node-like explicit `--permission` capability flags for `nxr-plugin`/dev tasks. Do NOT embed V8/JSC inside Nexa's core runtime.

### 2.7 Python
- **Facts:** Python 3.14+ officially supports free-threaded builds (PEP 779: 5–10% single-threaded gap, ≤20% memory ceiling; still opt-in `t` suffix) [13](https://pydevtools.com/handbook/explanation/what-is-pep-779/), and Python 3.15.3 (Dec 2026) adds stable free-threaded ABI PEPs (793/803/820) and an upgraded experimental JIT (7–8% Linux x86-64 geomean speedup) [12](https://blog.python.org/2026/12/python-3153-31411/).
- **Recommendation for Nexa:** Target Python's **stable C ABI** (`ctypes`/`cffi`/C-API limited ABI) when calling Nexa libraries from Python ML/data pipelines — never attempt to emulate CPython object semantics or GIL behavior inside Nexa.

### 2.8 Java & Android SDK / ART / JNI / NDK
- **Facts:**
  - **OpenJDK 25 LTS** includes finalized **FFM API** (JEP 454, JDK 22: `Arena`, `MemorySegment`, zero-glue downcalls, `jextract`), unpinned virtual threads (JEP 491), Scoped Values (JEP 506), and restricted JNI warnings (JEP 472) [14](https://openjdk.org/projects/jdk/25/jeps-since-jdk-21).
  - **Android Runtime (ART)**: Hybrid interpreter/JIT + profile-guided AOT; Baseline Profiles (`assets/dexopt/baseline.prof`) improve execution speed ~30% on first launch [24](https://developer.android.com/topic/performance/baselineprofiles/overview).
  - **Android 15/16 & NDK Mandate**: All apps targeting **Android 15 (API 35)+** with native `.so` libraries **must support 16 KB ELF memory page sizes** on Google Play (hard enforcement for updates starts **2027-02-01** per official docs; AGP ≥ 8.5.1 + **NDK r28+** compile 16 KB-aligned by default; NDK r30 is latest LTS cited as of Nov 2026) [25](https://developer.android.com/guide/practices/page-sizes) [26](https://onextdigital.com/insights/hire-android-ndk-developers-in-2024-what-you-need-to-know-about-the-latest-trends-and-technologies). New apps/updates must target **Android 16 (API 36)** [26](https://onextdigital.com/insights/hire-android-ndk-developers-in-2024-what-you-need-to-know-about-the-latest-trends-and-technologies).
- **Recommendation for Nexa:** **Hard requirement:** Nexa's Android native linker config MUST pass `-Wl,-z,max-page-size=16384 -Wl,-z,common-page-size=16384` (or use NDK r28+/r30+) and never hardcode 4096-byte page assumptions in custom allocators. Use **JNI** on Android (ART) and **FFM** on desktop/server JVM 22+.

---

## 3. Compiler Backend Evaluation

| Backend | License | Language | Targets | Compile Speed (Empirical) | Peak Runtime Perf | Debuginfo / Tooling | Key Risks & Limitations |
|---|---|---|---|---|---|---|---|
| **Portable C11/C23 Emitter** (→ `gcc`/`clang`) | Self-owned emitter | Emits C | Any OS/CPU with a C compiler | Host C compiler speed (~69–335 ms hello world in sandbox probe; slower on large monolithic files) | High (delegates to GCC/Clang `-O2/-O3`) | `#line` mapping; indirect DWARF | UB hazards if emitting sloppy C; weak control over tail calls, safepoints, custom calling conventions, WASM |
| **Cranelift** (0.127.0, Dec 2025) [27](https://en.wikipedia.org/wiki/Cranelift) | Apache-2.0 w/ LLVM exception | Rust | x86-64, AArch64, RISC-V, s390x | CGO 2024 query study: **1.07s** vs LLVM-cheap **1.63s** vs LLVM-opt **11.36s** vs GCC **48.88s** [28](https://home.cit.tum.de/~engelke/pubs/2403-cgo.pdf). End-to-end Rust incremental: only 5–12% faster than LLVM without function caching [20](https://goals.rust-lang.org/2026/improve-cg_clif-performance.html) | Comparable to unoptimized/light-opt LLVM (~4.62s vs 4.12s LLVM-opt in [28](https://home.cit.tum.de/~engelke/pubs/2403-cgo.pdf)) | Improving; weaker than LLVM for full DWARF stepping | Missing/late platform intrinsics (e.g. AArch64 128-bit atomics history [29](https://trifectatech.org/blog/implementing-128-bit-atomics-in-cranelift/)); no C++ mangling/iOS bitcode maturity; smaller target matrix |
| **LLVM** (22.1.8 / 23.1.4, Oct 2026) [16](https://releases.llvm.org/) | Apache-2.0 w/ LLVM exception | C++ | Broadest: x86-64, AArch64, ARM32, RISC-V, Wasm, iOS, Android, GPUs | Slowest optimizing compile (6–10× slower than Cranelift/cheap LLVM [28](https://home.cit.tum.de/~engelke/pubs/2403-cgo.pdf)) | **Highest** (LTO, PGO, vectorization, Zen6/Arm C1-Ultra [16](https://releases.llvm.org/)) | Best-in-class DWARF/CodeView, ASan/TSan/UBSan, LLD | Tens of millions of LOC, multi-GB dev dependency, C++ ABI churn across major versions |
| **QBE** (~15k LOC C99) [30](https://harelang.org/documentation/faq.html) | MIT | C99 | x86-64, AArch64, RISC-V | Very fast (tiny codebase) | **25–75% of LLVM** per Hare FAQ [30](https://harelang.org/documentation/faq.html) | Minimal | Narrow target support, no Windows/Wasm/Android-NDK polish, lower code quality |
| **Custom Native Backend** | Self-owned | Rust/C | Only what we build | Fastest possible (DirectEmit 16× faster than Cranelift in [28](https://home.cit.tum.de/~engelke/pubs/2403-cgo.pdf)) | Hard to match LLVM without years of work | Must build DWARF/unwind/ABI ourselves | Massive engineering cost & subtle ABI/regalloc bugs — **rejected** for Phases 1–11 |

**Recommendation ([ADR-0003](../decisions/ADR-0003-compiler-backend-strategy.md)):** Freeze a clean target-independent **MIR → `nexa-codegen` backend interface**. Ship **C11/C23 emission** first for MVP 1 (zero external LLVM dependency, works immediately in the current GCC-only sandbox, native C ABI proof), add **Cranelift** for fast dev iteration once Rust is provisioned, and adopt **LLVM** for optimizing release builds, Android/iOS cross-compilation, Wasm, LTO/PGO, and sanitizers.

---

## 4. WebAssembly & Component Model

- **Facts:** **WASI 0.3.0** was officially ratified on **2026-06-11** (stable!), moving `stream<T>`, `future<T>`, and `async func` natively into the WebAssembly Component Model canonical ABI (replacing WASI 0.2 `wasi:io` pollables). WASI 0.3.1 adopted `map<K, V>` and `implements`/`external-id` annotations on 2026-08-06. Wasmtime 46 targets WASI 0.3.0 async by default [31](https://bytecodealliance.org/articles/WASI-0.3) [32](https://github.com/WebAssembly/WASI/blob/main/docs/ComponentModelFeatures.md).
- **Recommendation for Nexa:** Align **NIDL** primitive types (`record`, `variant`, `enum`, `result`, `option`, `resource`, `future`, `stream`) conceptually with **WIT**, enabling `nxr-plugin` to sandbox untrusted extensions inside Wasmtime/WASI 0.3 components with zero host memory sharing.

---

## 5. Tooling, Build, Package, UI & Supply-Chain Standards

| Domain | Reference Standard / Prior Art | Key Facts Verified | Nexa Adoption Decision |
|---|---|---|---|
| **Editor Protocol** | **LSP 3.18** (2026-04-06; 3.17 previous) [33](https://safeguard.sh/resources/blog/language-server-protocol-lsp-explained-json-rpc-and-editor-trust) | JSON-RPC 2.0 over stdio; 3.18 adds inline completions, dynamic text doc content, multi-range formatting, snippets in workspace edits; machine-readable meta-model | Target LSP 3.17 core first, 3.18 extensions incrementally; **no built-in auth/encryption** (local trusted process only) |
| **Debug Protocol** | **DAP** [33](https://safeguard.sh/resources/blog/language-server-protocol-lsp-explained-json-rpc-and-editor-trust) | JSON protocol decoupling debugger engines from IDEs; launches untrusted code → gated by workspace trust | Emit DWARF first (Phase 5/12) + thin DAP adapter over LLDB/GDB in Phase 10/11 |
| **Incremental Compiler Engine** | **Salsa** (`rust-analyzer`) [19](https://github.com/rust-lang/rust-analyzer/blob/d7c99931d05e3723d878bea5dc26766791fa4e69/docs/dev/architecture.md) [34](https://rust-analyzer.github.io/book/contributing/guide.html) | Memoized pull queries with early-cutoff equality; "typing inside function body never invalidates global data"; cancellable snapshots via revision counter | Core design for `nexa-query` ([ADR-0010](../decisions/ADR-0010-query-based-incremental-compilation.md)) |
| **Build Systems** | **Cargo** [18](https://doc.rust-lang.org/cargo/reference/resolver.html) [35](https://doc.rust-lang.org/cargo/reference/workspaces.html), **Bazel**, **Buck2** [36](https://github.com/meta/buck2) | Cargo: TOML manifest + lockfile + workspaces; Buck2: dynamic deps + BXL graph introspection, **note**: local-only Buck2 steps are *not* sandboxed (only Remote Execution enforces hermeticity) [36](https://github.com/meta/buck2) | Use Cargo-like `nexa.toml` + `nexa.lock` UX + Buck2-inspired graph introspection (`nexa query`) for LSP/agents; forbid unsandboxed build scripts by default |
| **Text Shaping & Rendering** | **HarfBuzz 15.2.0** [37](https://harfbuzz.github.io/), **Skia / Graphite / Impeller** [7](https://docs.flutter.dev/perf/impeller) | HarfBuzz shapes OpenType/AAT/Graphite for Arabic/RTL/Indic/Latin, includes `hb-subset`/`hb-raster`/`hb-gpu`; Impeller precompiles shaders offline | Do NOT write a custom text shaper! Delegate complex script shaping to HarfBuzz or platform text stack (Android `StaticLayout`/`Paint`) |
| **Supply Chain Security** | **SLSA v1.2** (2025-11-24) [38](https://socket.dev/glossary/supply-chain-levels-for-software-artifacts), **Sigstore** [39](https://nhimg.org/slsa-and-build-provenance-guide), **Reproducible Builds** | SLSA v1.2 adds Source track; Build L3 requires signing material inaccessible to user build steps; Sigstore uses ephemeral OIDC Fulcio certs (10 min); npm provenance alone is L2, not L3 [38](https://socket.dev/glossary/supply-chain-levels-for-software-artifacts) | Mandate `SOURCE_DATE_EPOCH`, SHA-256 lockfiles, reproducible rebuild verification, and SLSA/Sigstore signing for official Nexa releases & future registry |

---

## 6. Sources Index

1. Rust Release Announcements — <https://blog.rust-lang.org/releases/>
2. Rust Release Timeline / Edition 2024 — <https://devopen.io/rust-release-date/>
3. Kotlin 2.0.0 Release Notes — <https://kotlinlang.org/docs/whatsnew20.html>
4. Kotlin K2 Compiler Migration Guide — <https://kotlinlang.org/docs/k2-compiler-migration-guide.html>
5. Announcing Swift 6 — <https://www.swift.org/blog/announcing-swift-6/>
6. What's New in Swift (WWDC24) — <https://developer.apple.com/videos/play/wwdc2024/10136/?time=1723>
7. Flutter Impeller Rendering Engine — <https://docs.flutter.dev/perf/impeller>
8. Dart FFI Interop — <https://docs.flutter.dev/interop/dart-ffi>
9. Go 1.27 Release Notes — <https://go.dev/doc/go1.27>
10. Go Turns 17 (Green Tea GC, small allocator, cgo) — <https://go.dev/blog/17years>
11. Announcing TypeScript 7.0 — <https://devblogs.microsoft.com/typescript/announcing-typescript-7-0/>
12. Python 3.15.3 & 3.14.11 Release Post — <https://blog.python.org/2026/12/python-3153-31411/>
13. PEP 779 Free-Threaded Python — <https://pydevtools.com/handbook/explanation/what-is-pep-779/>
14. OpenJDK 25 JEPs since JDK 21 — <https://openjdk.org/projects/jdk/25/jeps-since-jdk-21>
15. GCC C Standards Support (C23 default) — <https://gcc.gnu.org/onlinedocs/gcc/Standards.html>
16. LLVM Releases (22.1.8, 23.1.4) — <https://releases.llvm.org/>
17. .NET 10 Native AOT Overview — <https://www.brainvire.com/blog/all-you-need-to-know-about-net-native/>
18. Cargo Dependency Resolution — <https://doc.rust-lang.org/cargo/reference/resolver.html>
19. `rust-analyzer` Architecture — <https://github.com/rust-lang/rust-analyzer/blob/d7c99931d05e3723d878bea5dc26766791fa4e69/docs/dev/architecture.md>
20. Rust 2026 Goal: Improve `rustc_codegen_cranelift` — <https://goals.rust-lang.org/2026/improve-cg_clif-performance.html>
21. Compose Multiplatform Compatibility — <https://kotlinlang.org/docs/multiplatform/compose-compatibility-and-versioning.html>
22. Bun vs Node.js 2026 Comparison (Node 22/24/26, Deno 2.9, Bun 1.4) — <https://strapi.io/blog/bun-vs-nodejs-performance-comparison-guide>
23. Deno Runtime Wind-Down Discussion (secondary report) — <https://github.com/JensWinter/StadtratWatch-web/issues/535>
24. Android Baseline Profiles Overview — <https://developer.android.com/topic/performance/baselineprofiles/overview>
25. Android 16 KB Page Sizes — <https://developer.android.com/guide/practices/page-sizes>
26. Android NDK 2026 Trends (API 36 / NDK r30 LTS) — <https://onextdigital.com/insights/hire-android-ndk-developers-in-2024-what-you-need-to-know-about-the-latest-trends-and-technologies>
27. Cranelift Overview — <https://en.wikipedia.org/wiki/Cranelift>
28. Engelke et al., *Compile-Time Analysis of Compiler Frameworks for Query Compilation* (CGO 2024) — <https://home.cit.tum.de/~engelke/pubs/2403-cgo.pdf>
29. Trifecta Tech Foundation, *128-bit Atomics in Cranelift* — <https://trifectatech.org/blog/implementing-128-bit-atomics-in-cranelift/>
30. Hare FAQ (QBE trade-offs) — <https://harelang.org/documentation/faq.html>
31. Bytecode Alliance, *WASI 0.3 Launched* — <https://bytecodealliance.org/articles/WASI-0.3>
32. WASI Component Model Features — <https://github.com/WebAssembly/WASI/blob/main/docs/ComponentModelFeatures.md>
33. LSP 3.18 & DAP Overview — <https://safeguard.sh/resources/blog/language-server-protocol-lsp-explained-json-rpc-and-editor-trust>
34. `rust-analyzer` Salsa Guide — <https://rust-analyzer.github.io/book/contributing/guide.html>
35. Cargo Workspaces — <https://doc.rust-lang.org/cargo/reference/workspaces.html>
36. Meta Buck2 README — <https://github.com/meta/buck2>
37. HarfBuzz 15.2.0 Manual — <https://harfbuzz.github.io/>
38. SLSA v1.2 Glossary / Analysis — <https://socket.dev/glossary/supply-chain-levels-for-software-artifacts>
39. SLSA & Sigstore Provenance Guide — <https://nhimg.org/slsa-and-build-provenance-guide>
