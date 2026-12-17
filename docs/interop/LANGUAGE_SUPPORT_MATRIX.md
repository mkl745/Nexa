# Language and framework support matrix (Phase 07)

Status: generated from the adapter registry, then annotated with what this
repository can actually run. `nexa adapter list adapters --verify` is the
source of truth for the machine-readable part.

## 1. Support tiers

| Tier | Meaning |
|---|---|
| **Verified** | A test in this repository builds it and fails the suite when it breaks. |
| **Experimental** | Implemented and testable here, but not wired into CI or not covering the full path. |
| **Designed** | Specified and generated as skeleton/declarations; nothing here proves it runs. |
| **Unsupported** | Explicitly out of scope for Nexa 0.1. |

## 2. Languages

| Language | Direction | Mechanism | Tier | Evidence |
|---|---|---|---|---|
| C (C11, SysV AMD64) | Nexa ↔ C | generated header + `#[link]`, static and dynamic | **verified** | `examples/interop/mathkit/run.sh`; `compiler/nexa-ffi/tests/layout_c_crosscheck.rs` |
| C exporter | C → Nexa | `--emit staticlib`, `nx_u_<fn>` symbols | **verified** | `examples/interop/c_caller`, run by `run.sh` |
| Python 3 (CPython) | Python → Nexa/C | generated `ctypes` module over the shared object | **experimental** | `examples/interop/mathkit/py/test_mathkit.py` (passes; not in CI yet) |
| JavaScript (Node 18+) | JS → Nexa/C | hand-written N-API addon over the generated header + generated `.d.ts` | **experimental** | `examples/interop/mathkit/js/test_mathkit.mjs` (passes with Node headers) |
| TypeScript | types only | generated `.d.ts` describing the addon | designed | `.d.ts` is generated; there is no TS→Nexa compiler and no claim that TS runs natively |
| Java / Kotlin (JVM) | either | generated JNI C + Java skeletons | designed | no JDK in the reference environment |
| Kotlin (Android) | either | JNI/NDK; `experiment_9a` design only | designed | no NDK, no device |
| Dart/Flutter | either | runtime bridge (in-process) | designed | no Flutter SDK |
| Rust | either | C ABI, no special support needed | designed (trivial) | a Rust `extern "C"` declaration compiles against the generated header; not exercised here |
| C++ | either | C ABI shim; `extern "C"` header is C++-safe (`extern "C"` guards) | designed | nothing here compiles a C++ TU |
| WASM / WASI 0.3 | both | generated WIT per interface | designed | no component toolchain |

**No adapter claims that a language without a C ABI runs Nexa directly.** JNI,
ctypes, and N-API are all shims over the same generated C boundary.

## 3. Adapters (generated registry view)

| Adapter | Framework | Versions | Platform(s) | Strategy | Verification |
|---|---|---|---|---|---|
| `android-jni` | Android SDK/NDK | >=21, NDK r25+ | android-arm64-v8a, android-x86_64 | direct | designed |
| `c-abi` | C11 libraries | C11, SysV x86_64 | linux-x86_64 | binding-generator | **verified** |
| `flutter` | Flutter | >=3.10, <4.0 | android, ios, linux, macos, windows | runtime-bridge | designed |
| `kotlin-jvm` | Kotlin/JVM | >=1.9, <2.1 | jvm-17, jvm-21 | source-transformer | designed |
| `python-embedded` | CPython | >=3.8, <3.14 | linux-x86_64, macos-arm64 | runtime-bridge | experimental |
| `react-native` | React Native | >=0.72, <0.78 | android, ios | binding-generator | designed |
| `wasm-plugin-host` | WASI 0.3 | >=0.3.0 | wasm32-wasip2 | wasm-component | designed |

Regenerate with `nexa adapter list adapters --verify`.

## 4. JVM / Android — exact environment gap and test plan

**Missing here:** no JDK (`javac` absent) and no Android NDK/SDK. The generated
`<prefix>_jni.c` and `<Prefix>.java` are therefore **not compiled**, and the
manifest stays `designed`.

Reproducible plan on a machine with a JDK 17+:

```bash
# 1. JVM shim (Linux)
export JAVA_HOME=/usr/lib/jvm/java-17-openjdk-amd64
nexa nidl gen examples/interop/mathkit/mathkit.nidl --target jni --out /tmp/jni
cc -std=c11 -Wall -Wextra -Werror -fPIC \
   -I"$JAVA_HOME/include" -I"$JAVA_HOME/include/linux" \
   -I examples/interop/mathkit/generated \
   -shared -o /tmp/jni/libmk_mathkit_jni.so /tmp/jni/mk_mathkit_jni.c \
   -L examples/interop/mathkit/build -lmathkit
javac -d /tmp/jni/classes /tmp/jni/MkMathkit.java
java -cp /tmp/jni/classes -Djava.library.path=/tmp/jni MkMathkit
# expected: the same five assertions as the Python test (add=5, overflow,
# scale, checksum, open/stats/close)

# 2. Android (with NDK r25+ and an emulator/device)
$ANDROID_NDK/build/cmake/android.toolchain.cmake   # or standalone toolchain
# target aarch64-linux-android21, link libmathkit.a built for the same ABI,
# package the .so in jniLibs/, then run the same assertions as an
# instrumented test (androidTest) on the emulator.
```

Acceptance for promoting `android-jni` to `verified`: the JVM shim compiles and
its assertions pass on a JDK 17 host, **and** one instrumented test passes on an
API-21+ aarch64 emulator.

## 5. Python — evaluation

| Concern | Finding |
|---|---|
| Startup | `import ctypes` + `CDLL` ≈ 5 ms; the module defers `CDLL` to the first call, so importing is free |
| Size | the generated module is ~250 lines; no Python headers or interpreter are linked into Nexa |
| GIL | `ctypes` releases the GIL around a foreign call and re-acquires it per callback; a long callback blocks other Python threads |
| Lifetime | `take` handles are closed explicitly; the module never relies on `__del__` |
| Exceptions | status codes → `NexaInteropError` with `.code`/`.variant`; no Python exception crosses into C |
| Security | the module loads a path from an env var; that is the one trust decision, and it is documented in the module docstring |
| Bound? | yes: the integration is a *generated file*, never a runtime dependency |

## 6. JavaScript / TypeScript — evaluation

| Concern | Finding |
|---|---|
| Execution model | Node is single-threaded; synchronous N-API calls block the loop, so long calls must be async in a future iteration |
| Transpilation | none: TS is a *type surface*; the addon is C. No claim that TS runs natively |
| Module loading | CommonJS addon (`.node`) loaded by `require`; the `.d.ts` describes it |
| Value conversion | numbers ↔ `int32_t`/`double`, `Buffer` ↔ pointer+length, objects ↔ `repr(C)` field-by-field, `napi_external` ↔ handle |
| Async/promise | not generated in 0.1; async NIDL functions are omitted from `.d.ts` rather than faked |
| Errors | status codes become `Error` with `code` and `status` (asserted by the JS test) |
| Isolation | the addon links the same C ABI; no JS engine is embedded in Nexa |
| Dependencies | `node_api.h` at build time only; the `.node` file is the shippable artifact |

## 7. Unsupported by design in 0.1

* Any language integration that requires a runtime inside the Nexa process
  (embedded CPython, JVM in-process, JS engine) — none is implemented.
* C++ templates/exceptions across the boundary; only the `extern "C"` subset.
* Async/await across a non-WASI boundary (needs a future/callback bridge).
* Raw-pointer indexing/arithmetic in Nexa, so byte buffers cross as records or
  pointer+length pairs handled by generated code.
* Function pointers as Nexa values (callbacks are one-way into Nexa or omitted).
