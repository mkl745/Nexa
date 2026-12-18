# Code Generation, Runtime (`nxr-core`), and CLI (Phase 05)

This document specifies the frozen backend ABI (`compiler/nexa-codegen`),
Backend 0 (`compiler/nexa-codegen-c`), the embedded C11 runtime
(`runtime/nxr-core`), the target matrix, and the `nexa` CLI compilation
commands (`compiler/nexa`).

Architecture authority: [ADR-0001](../decisions/ADR-0001-implementation-language.md),
[ADR-0003](../decisions/ADR-0003-compiler-backend-strategy.md),
[ADR-0006](../decisions/ADR-0006-runtime-profile-architecture.md), and
[COMPILER_ARCHITECTURE.md](../architecture/COMPILER_ARCHITECTURE.md).

---

## 1. Frozen backend ABI (`compiler/nexa-codegen`)

`CODEGEN_ABI_VERSION = 1` isolates all backends behind a single trait so Tier 1
Cranelift (Phase 05b) and Tier 2 LLVM (Phase 12) can be added without modifying
`nexa-hir`, `nexa-mir`, or `nexa` CLI orchestration:

```rust
pub trait CodegenBackend: Debug {
    fn name(&self) -> &'static str;
    fn abi_version(&self) -> u32 { CODEGEN_ABI_VERSION }
    fn compile(
        &self,
        mir: &VerifiedMir,
        sources: &SourceMap,
        options: &CodegenOptions,
    ) -> Result<CodegenOutput, Diagnostics>;
}
```

Supporting modules:

- **`lib.rs`**: `BuildProfile` (`Debug` | `Release`), `ArtifactKind`
  (`Executable` | `Object` | `StaticLib` | `SharedLib`), `OverflowMode`
  (`Checked` default in **both** profiles | `Wrap` opt-in), `Sanitizer`
  (`Address`, `Undefined`), `CodegenOptions`, `CodegenOutput`, and
  `ArtifactMetadata` (schema v1 JSON emitted by `--emit-meta`, containing ABI
  version, backend, target, profile, opt level, overflow mode, sanitizers,
  artifact kind/path, byte size, SHA-256 digest, exported symbols, and
  `OptStats`).
- **`target.rs`**: `TargetSpec`, `TargetTier`, `TargetStatus` (`Verified`,
  `Experimental`, `Planned`), `TargetSpec::host()`, lookup by triple, and the
  7-target matrix below.
- **`linker.rs`**: external C compiler / archiver / `strip` discovery
  (`--cc`, `NEXA_CC`, `CC`, `cc`, `gcc`, `clang`; `ar`; `strip`), safe
  `Command` invocation (no shell interpolation), and structured diagnostic
  reporting (`E0921` on `cc`/`ar`/`strip` failure).
- **`sha256.rs`**: pure-Rust, zero-dependency SHA-256 (verified against NIST
  FIPS 180-4 test vectors) used for deterministic `ArtifactMetadata` digests.

### Backend diagnostic codes

- **`E0801`** (`Stage::Codegen`): `async fn` or `TerminatorKind::Suspend`
  reached Backend 0 (async runtime execution is deferred to Phase 06+).
- **`E0920`** (`Stage::Codegen`): code generation / contract error (e.g.,
  missing `main` when `ArtifactKind::Executable`, unsupported target, invalid
  option, or the temporary non-Copy user-enum payload restriction described
  below). The enum restriction uses this existing general codegen/contract
  code; it does not introduce a new semantic error family.
- **`E0921`** (`Stage::Link`): C compilation, archiving (`ar`), linking, or
  `strip` invocation failed.

---

## 2. Target matrix

| Triple | Status | Support notes |
| --- | --- | --- |
| `x86_64-unknown-linux-gnu` | `verified` | Host-tested: executables, `.o`, `.a`, `.so`, `-O0`/`-O1`/`-O2`, `--strip`, ASan+UBSan, `extern "C"` round-trip. |
| `aarch64-unknown-linux-gnu` | `experimental` | Supported by C11 emission; requires a cross C toolchain (`--cc`). Not executed on x86_64 host. |
| `x86_64-apple-darwin` | `planned` | Deferred to later phases. |
| `aarch64-apple-darwin` | `planned` | Deferred to later phases. |
| `x86_64-pc-windows-msvc` | `planned` | Deferred to later phases. |
| `aarch64-linux-android` | `planned` | Deferred to Phase 09 (Experiment 9A / NDK r30). |
| `wasm32-unknown-unknown` | `planned` | Deferred to later phases. |

---

## 3. Backend 0: Strict C11 (`compiler/nexa-codegen-c`)

### Why strict C11 first

Per [ADR-0003](../decisions/ADR-0003-compiler-backend-strategy.md), emitting
portable, warning-free, UB-free ISO C11 gives immediate native codegen with
zero LLVM/Cranelift bootstrap cost, tiny binaries, and first-class sanitizer
coverage (`-fsanitize=address,undefined`).

### Type lowering

- **Zero-sized types**: `Unit`, empty structs, empty tuples, and `Never` lower
  to `typedef struct { uint8_t _z; } nx_unit;` so every C struct/object has
  valid nonzero size under strict ISO C11 (no GNU empty-struct extension).
- **Primitives**: `Bool -> bool`, `Char -> uint32_t`, `Byte -> uint8_t`,
  `I8..I64 -> int8_t..int64_t`, `U8..U64 -> uint8_t..uint64_t`,
  `Isize -> intptr_t`, `Usize -> size_t`, `F32 -> float`, `F64 -> double`.
  `I128`/`U128` use `__extension__ __int128` / `unsigned __int128` wrapped with
  safe shift/overflow helpers so `-std=c11 -Wall -Wextra -Werror` stays clean.
- **Strings & slices**: fat pointers `{ const uint8_t *ptr; size_t len; }`
  (`nx_str`, `nx_sl_N`) and mutable `{ T *ptr; size_t len; }` (`nx_msl_N`).
  Empty slices use a valid non-null/null-guarded convention and never invoke
  `memcpy`/`memcmp` with `NULL` and length `0`.
- **Owning containers**: `nx_string`, `nx_vec_N` (`{ T *ptr; size_t len; size_t
  cap; }`), `Box<T>` (`T *`), `Shared<T>` (heap-allocated control block with
  `_Atomic size_t strong` + payload `T`), `Mutex<T>` (heap/inline
  `pthread_mutex_t` + `T`), `LockGuard<T>` (pointer to locked `Mutex<T>`).
- **Enums**: tagged unions `{ uint32_t tag; union { struct { ... } vN; ... }
  data; }` (omitting `union data` for fieldless/C-like enums to avoid empty C
  unions). Until the separately tracked Core enum ownership fix lands,
  Backend 0 rejects retained user enums with non-Copy variant payloads before
  emission, once at the source declaration span with E0920. Unused declarations
  absent from demand-driven MIR and builtin/opaque ADTs are outside this
  declaration gate; see [the release limitation](../release/KNOWN_LIMITATIONS.md#temporary-core-enum-payload-workaround-phase-09-9b1d-workaround)
  for the exact boundary and removal condition.
- **Closures**: `{ env_fields... }` struct (`nx_cl_N`) passed to the generated
  thunk function; non-capturing closures use a dummy byte field.
- **`#[repr(C)]` structs**: emitted directly with C field order and unmangled
  name (unless colliding with a C keyword).

### Avoiding C undefined behavior

- Checked signed/unsigned `+`, `-`, `*` emit overflow-safe unsigned two's-
  complement helpers (`nx_chk_add_*`, `nx_chk_sub_*`, `nx_chk_mul_*`) returning
  `{ val, overflow }` — never executing signed overflow in C even under
  `OverflowMode::Wrap` (wrapping arithmetic converts to unsigned, computes, and
  converts back bit-preservingly).
- Division/remainder guard `rhs == 0` and `lhs == MIN && rhs == -1` before
  emitting `/` or `%`.
- Shifts guard `rhs >= width` before emitting `<<` or `>>`, and cast signed
  left-shift operands through unsigned.
- Float-to-int casts check `!isnan(x)` and exact exclusive upper / inclusive
  lower bounds before casting.
- Zero-length `memcpy`/`memcmp` calls are skipped when `len == 0`.
- All user string/path literals are byte-escaped (including escaping `?` as
  `\?` to prevent C trigraphs).
- `#line <line> "<file>"` directives map generated C back to original `.nx`
  files (disabled with `--no-line-directives`).

### C compiler & linker flags

Every compilation invokes the host C compiler with:

```text
-std=c11 -Wall -Wextra -Werror -fno-fast-math -fvisibility=hidden
```

plus:
- `-O0` / `-O1` / `-O2` per `CodegenOptions::opt_level`,
- `-g` when `debug_info` is true (default in debug profile),
- `-fPIC` (and `-shared` at link time) for `ArtifactKind::SharedLib`,
- `-fsanitize=address` / `-fsanitize=undefined` with
  `-fno-sanitize-recover=all -fno-omit-frame-pointer` when requested,
- exported symbols (`Linkage::Exported`) annotated with
  `__attribute__((visibility("default")))` (everything else, including
  `nx_u_main` and `nxr-core` helpers, is `static` or hidden).
- `ar rcs` for `ArtifactKind::StaticLib`, and `strip` when `--strip` is set on
  executables or shared libraries.

### Entry point wrapper (`int main(void)`)

For `ArtifactKind::Executable`, Backend 0 generates `int main(void)`:
- Calls `nx_u_main()`.
- If `main` returns `()`, returns `0`.
- If `main` returns `Result<(), E>`, returns `0` on `Ok` and writes an error
  message to `stderr` then returns `1` on `Err`.

---

## 4. Runtime profile: `nxr-core` (`runtime/nxr-core/`)

`nxr_core.h` and `nxr_core.c` implement the minimal `nxr-core` v0.1 runtime
([ADR-0006](../decisions/ADR-0006-runtime-profile-architecture.md)). They are
embedded into emitted C translation units via `include_str!` under
`#define NXR_CORE_EMBEDDED` (`NXR_API static`) so standalone executables and
`.o`/`.a`/`.so` artifacts need no separate runtime link library, suffer zero
symbol collisions between compiled objects, and let the C compiler dead-strip
every unused runtime helper at `-O2`.

Provided primitives:
- **Panic / abort**: `nx_panic_cstr`, `nx_panic_str` (prints
  `panic at <file>:<line>: <msg>\n` to `stderr`, flushes `stderr`, calls
  `abort()` with no unwinding per ADR-0004/ADR-0005).
- **Console I/O**: `nx_print_*` / `nx_write_*` for `str`, `String`, signed/
  unsigned 8–128-bit ints, `f32`/`f64`, `bool`, `char`, `byte`, returning
  `IoError` on `fwrite`/`fflush` failure.
- **Strings & UTF-8**: `nx_string_new`, `nx_string_from_str`, `nx_string_clone`,
  `nx_string_push_str`, `nx_string_drop`, `nx_str_eq`, `nx_str_cmp`,
  `nx_str_contains`, `nx_str_starts_with`, `nx_str_ends_with`, integer/float/
  bool `to_string` helpers (including 128-bit formatting).
- **Checked arithmetic & `Vec` buffer growth**: `nx_chk_*`, `nx_vec_reserve_one`
  (with overflow-checked capacity doubling), `nx_alloc_checked` (aborts on
  OOM).
- **Synchronization**: `Shared` atomic refcounting helpers (`stdatomic.h`) and
  `Mutex` wrappers over `pthread_mutex_t` (using `malloc`/`free` + POSIX
  threads).
- **Checked narrowing**: overflow-checked `TryFrom` conversions returning an
  `ok` flag + value.

---

## 5. CLI driver (`compiler/nexa/src/main.rs`)

Phase 05 preserves `tokens`, `parse`, `fmt`, and `check` (defaulting to
`Surface::Compact`) and adds:

- `nexa build [OPTIONS] <file.nx>` (default `Surface::Mixed`):
  - `-o <path>` output file (defaults to stem / `.o` / `.a` / `.so` / `.hir` /
    `.mir` / `.c`).
  - `--emit <bin|obj|staticlib|dylib|hir|mir|c>` (default `bin`).
  - `--release` (sets `O2`, `debug_info = false`; keeps `overflow = checked`).
  - `--opt-level <0|1|2>` / `--opt-level=<0|1|2>`.
  - `--overflow <checked|wrap>`.
  - `--strip`, `--no-debug`, `--no-line-directives`.
  - `--sanitize <address,undefined>`.
  - `--target <triple>`, `--cc <path>`, `-L <dir>`, `-l <lib>`,
    `--link-arg <arg>`.
  - `--emit-meta <path>` (writes `ArtifactMetadata` v1 JSON).
  - `--surface <compact|pro|mixed>`.
  - `--diagnostic-format <text|json>` (schema v1 JSON array on `stderr`).
- `nexa run [OPTIONS] <file.nx> [-- <args>...]`: compiles to a temporary
  executable and runs it, forwarding exit status (mapping terminating signals
  such as `SIGABRT` from `panic` to exit code `101`).
- `nexa targets`: prints the 7-target support table (`triple`, `status`,
  `notes`).
