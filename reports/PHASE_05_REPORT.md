# Phase 05 Report — IR & Native Compilation

- **Date:** 2026-12-16
- **Branch:** `arena/37290b89-nexa`
- **Base commit:** `32685b4e6e67f08481c52f4046f9b2440b6bdf0d`
- **Status:** Complete for MVP Phase 05 scope (Backend 0 strict C11 + `nxr-core` v0.1), with documented boundaries. Phase 06 has not been started.

## 1. Environment & toolchain notes

- **Host:** Linux `6.1.158+` `x86_64` (glibc 2.36), 2 vCPU (`Intel(R) Xeon(R) Processor @ 2.60GHz`), 4,131,278,848 bytes RAM (~3.85 GiB).
- **C toolchain:** `cc (Debian 12.2.0-14+deb12u1) 12.2.0`, GNU binutils (`ar`, `strip`, `size`, `nm`), ASan and UBSan verified working.
- **Rust toolchain:** The sandbox had no preinstalled Rust toolchain and restricts outbound traffic. Rust `1.97.0` (`rustc 1.97.0 (2d8144b78 2026-07-07)`, `cargo 1.97.0`, `rustfmt 1.9.0-stable`, `clippy 0.1.97`) was provisioned **outside** the repository at `/tmp/arena-rust-installed/prefix/bin` (matches workspace `rust-version = "1.97"`). `rust-toolchain.toml` remains pinned to `1.100.1` untouched. Note: the local prefix does not bundle `rustdoc`, so local verification ran `cargo test --workspace --lib --tests` (verified zero fenced doc-test blocks exist in any new or modified crate; GitHub Actions CI runs `cargo test --workspace` on Rust `1.100.1`).
- **Pre-edit baseline:** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace --lib --tests` passed (98/98 tests).

## 2. Implemented deliverables

All four new crates enforce `unsafe_code = "forbid"`, `missing_debug_implementations = "warn"`, and introduce **zero** new external crate dependencies (`Cargo.lock` unchanged for third-party deps; workspace now has 13 crates).

### Compiler crates & runtime

| Path | Summary |
| --- | --- |
| `compiler/nexa-diag` | Added `Stage::{Hir, Mir, Codegen, Link}` and `Diagnostic::error_without_span` (schema v1 JSON preserved). |
| `compiler/nexa-sema` | Added `analyze_full` / `AnalysisOutput` preserving ASTs and resolution maps, `std::console::write`, `Builtins::fn_paths`, `From` resolution on postfix `?`, plus three semantic bug fixes (Section 3). |
| `compiler/nexa-hir` | Typed, surface-independent HIR (`ir.rs`), AST→HIR lowering with postfix `?` and Compact↔Pro normalization (`lower.rs`), structural verifier (`verify.rs`, `E0901`/`E0902`), readable + canonical printer (`dump.rs`), integration tests (`tests/hir_tests.rs`). |
| `compiler/nexa-mir` | Monomorphized CFG MIR (`ir.rs`), worklist monomorphization (`MAX_MONO_DEPTH = 64`), explicit drop/drop-flag/`defer` lowering (`lower.rs`), dataflow verifier returning `VerifiedMir` (`verify.rs`, `E0910`–`E0915`), `O0`/`O1`/`O2` optimizer with `OptStats` (`opt.rs`), printer (`dump.rs`), integration tests (`tests/mir_tests.rs`). |
| `compiler/nexa-codegen` | Frozen `CodegenBackend` trait (`CODEGEN_ABI_VERSION = 1`), `CodegenOptions`, `ArtifactMetadata` v1 JSON (`lib.rs`), 7-target matrix (`target.rs`), `cc`/`ar`/`strip` driver (`linker.rs`, `E0921`), pure-Rust SHA-256 (`sha256.rs`). |
| `compiler/nexa-codegen-c` | Backend 0 strict ISO C11 emitter (`emit.rs`, `lib.rs`): `-std=c11 -Wall -Wextra -Werror -fno-fast-math -fvisibility=hidden`, UB-free overflow/div/shift/float-cast helpers, `#line` directives, `#[repr(C)]` FFI, `.o`/`.a`/`.so`/bin artifacts, ASan/UBSan support, `E0801` rejection for async, end-to-end tests (`tests/native_tests.rs`). |
| `runtime/nxr-core` | Embedded `nxr_core.h` / `nxr_core.c` (`NXR_CORE_EMBEDDED`, `NXR_API static`): panic/abort, console print/write, UTF-8 `String`/`str`, checked arithmetic & `Vec` growth, `TryFrom`, `Shared` atomic refcounting, `Mutex` (`pthread_mutex_t`). |
| `compiler/nexa` | Extended CLI driver with `build` (`--emit bin|obj|staticlib|dylib|hir|mir|c`, `--release`, `--opt-level`, `--overflow`, `--strip`, `--sanitize`, `--target`, `--cc`, `--link-arg`, `--emit-meta`, `--no-debug`, `--no-line-directives`, `--diagnostic-format json`), `run` (signals → exit `101`), and `targets`, plus `tests/cli_tests.rs`. |

### Examples, benchmarks & documentation

- **Runnable native examples:** `examples/native/01_hello.nx` through `06_closures_and_fnptr.nx`, `07_modules/{geometry,main}.nx`, and `examples/native/README.md`.
- **Benchmarks:** `benchmarks/run_phase05_baseline.py`, `benchmarks/workloads/fib30.nx`, `benchmarks/results/phase05_baseline.json`, and `benchmarks/README.md`.
- **Documentation:**
  - [IR_SPEC.md](../docs/compiler/IR_SPEC.md)
  - [LOWERING.md](../docs/compiler/LOWERING.md)
  - [CODEGEN.md](../docs/compiler/CODEGEN.md)
  - [OPTIMIZATION.md](../docs/compiler/OPTIMIZATION.md)

## 3. Defects found and fixed during implementation

### Phase 04 `nexa-sema` fixes

1. **`compiler/nexa-sema/src/ownership.rs` (`is_copy`)**: `Ty::Infer` integer and float variables now return `true`, fixing false `E0401` use-after-move diagnostics on inferred numeric bindings.
2. **`compiler/nexa-sema/src/check.rs` (`check_struct_literal`)**: switched generic argument resolution on struct literals from `GenericScope::default()` to `self.resolve_type_in` so `Pair::<B, A> { ... }` resolves enclosing type parameters.
3. **`compiler/nexa-sema/src/check.rs` (`check_trait_method`)**: strips substituted `Self` type parameters from `sig.generics` (`sig.generics.retain(|g| !self_map.contains_key(g))`), preventing dangling inference variables (`E0901`) in HIR lowering.

### Phase 05 IR / backend fixes caught by verification & sanitizers

- **MIR lowering (`lower.rs`)**:
  - `alloc_scoped_temp` used for `materialize_place` and `coerce_operand` (`T -> Ref(T)` / `MutRef(T)`), fixing LeakSanitizer-reported leaks on rvalue `String::from(...).as_str()` expressions.
  - Wrapped `HirStmtKind::Expr` in `push_scope`/`pop_scope` so statement-scoped `Mutex::lock()` guards release before the next statement (caught by recursive-lock deadlock in `05_ownership_and_cleanup.nx`).
  - Dropped `HirPatternKind::Wildcard` `let _ = expr` immediately when `needs_drop` is true.
  - Replaced direct `init_state = snapshot` with non-shrinking `restore_init`/`set_init` across `&&`/`||`, `if`, and `match` so `init_state` never shrinks below `locals.len()` after branch temporaries are allocated.
  - Captured `rhs_term` / `else_term` before emitting `Goto(join)` (fixed UBSan `unreachable` on `examples/language/errors.nx`).
  - Skipped `StorageDead` on parameter locals.
  - Auto-dereferenced borrowed receivers on `Result::{ok, err}`.
  - Stopped enqueueing `PendingFn::Normal` and returned a placeholder `AdtDef` when `depth > MAX_MONO_DEPTH` (fixed stack overflow in recursive monomorphization depth test).
- **MIR optimizer (`opt.rs`)**:
  - Bracketed inlined regions with balanced outer `StorageLive`/`StorageDead` and stripped inner ones (fixed `-O2` `E0913` on `examples/language/ownership.nx`).
  - Fixed `int_bounds(128, true)` overflow (`i128::MIN` instead of `-(1i128 << 127)`).
- **C11 emitter (`emit.rs`)**:
  - Replaced zero-init stubs for `RuntimeOp::{VecLen, VecIsEmpty, VecGet, VecIndexPtr}` with real implementations and escaped `AssertMessage::Custom` strings into `nx_panic_cstr`.

## 4. Verification summary

| Check | Command | Result |
| --- | --- | --- |
| Formatting | `cargo fmt --all -- --check` | Pass (exit 0) |
| Lints | `cargo clippy --workspace --all-targets -- -D warnings` | Pass (exit 0, 0 warnings) |
| Workspace unit + integration tests | `cargo test --workspace --lib --tests` | **125 passed, 0 failed, 0 ignored** (98 pre-existing + 1 `sha256` + 5 `hir_tests` + 10 `mir_tests` + 8 `native_tests` + 3 `cli_tests`) |
| Doc-tests | `cargo test --workspace --doc` | Not run locally (`rustdoc` absent in sandbox prefix); 0 fenced doc-test blocks in new/modified crates; covered by CI on Rust `1.100.1` |
| Native examples (`-O0`/`-O1`/`-O2`, ASan+UBSan) | Covered in `native_tests` + direct CLI run | 7/7 pass, exact stdout, `O0 == O1 == O2`, 0 sanitizer/leak errors |
| Existing `examples/language/` fixtures | Covered in `native_tests` + `semantic` | 7/7 non-async fixtures compile and run (or emit `.o` where no `main`) cleanly; `async_examples.nx` emits MIR and rejects codegen with `E0801`; `valid_core.nx` retains expected standalone `E0105` (missing `math`) |
| Dual-surface spike | `python3 poc/dual_surface_spike.py` | Pass |
| Ownership spike (Exp 2B) | `python3 poc/exp_2b_ownership_model.py` | Pass (22/22 sub-cases) |
| Relative Markdown links | CI Python check across all `*.md` | Pass (0 broken links) |

## 5. Performance baseline (`benchmarks/results/phase05_baseline.json`)

Measured with `python3 benchmarks/run_phase05_baseline.py --warmup 5 --runs 30`
against the release-built `nexa` binary (`target/release/nexa`). OS page caches
cannot be dropped without root; `First` is the initial unwarmed run, and
summary statistics reflect warm page-cache runs. Peak RSS values pinned at
`14.4 MiB` reflect the Linux 6.1 `os.wait4` (`ru_maxrss`) floor inherited from
the spawning Python harness (see `benchmarks/README.md`).

| Benchmark | First (ms) | Median (ms) | p95 (ms) | IQR (ms) | Peak RSS (MiB) | Size (B) | HW-DEV-LOW target |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `check/01_hello` | 3.43 | 1.71 | 1.87 | 0.08 | ≤14.4 | — | `< 50 ms` |
| `check/05_ownership` | 2.48 | 2.32 | 2.50 | 0.08 | ≤14.4 | — | `< 50 ms` |
| `compile/01_hello_emit_c_only` | 2.97 | 2.10 | 2.84 | 0.27 | ≤14.4 | 22,159 | — |
| `compile/01_hello_debug` | 177.63 | 183.58 | 200.73 | 10.49 | 37.2 | 78,424 | `100–500 ms` |
| `compile/01_hello_release` | 62.34 | 61.49 | 70.11 | 2.89 | 30.5 | 16,160 | `100–500 ms` |
| `compile/01_hello_release_strip` | 82.59 | 68.58 | 81.59 | 5.76 | 30.4 | **14,496** | `30–250 KiB`, `≤ 256 MiB` |
| `compile/02_control_release` | 101.58 | 94.87 | 115.69 | 3.29 | 33.7 | 16,536 | `≤ 256 MiB` |
| `compile/05_ownership_release` | 124.84 | 122.48 | 129.97 | 4.80 | 35.4 | 16,944 | `≤ 256 MiB` |
| `compile/07_modules_release` | 67.21 | 66.70 | 70.20 | 2.50 | 31.6 | 16,456 | `≤ 256 MiB` |
| `c_reference/gcc_hello_o2` | 30.76 | 31.87 | 34.23 | 2.90 | 25.7 | 15,960 | reference |
| `execute/01_hello_release_strip` | 1.06 | 1.03 | 1.26 | 0.11 | ≤14.4 | 14,496 | `< 5 ms` |
| `c_reference/exec_hello_o2` | 1.09 | 1.00 | 1.10 | 0.04 | ≤14.4 | 15,960 | reference |
| `execute/fib30_o0` | 42.01 | 42.25 | 47.90 | 1.16 | ≤14.4 | 81,392 | — |
| `execute/fib30_o1` | 6.06 | 5.99 | 6.05 | 0.07 | ≤14.4 | 28,832 | — |
| `execute/fib30_o2` | 5.37 | 5.28 | 5.50 | 0.06 | ≤14.4 | 29,200 | **8.0×** vs `-O0` |

`size` on stripped `01_hello_release_strip`: `.text = 1,773 B`, `.data = 600 B`, `.bss = 48 B` (total `2,421 B`); `ldd` reports only `libc.so.6` and `ld-linux-x86-64.so.2` (plus `linux-vdso.so.1`). Debug `01_hello_debug` is larger (`78,424 B`, `.text = 31,225 B`) and slower to compile (`183.58 ms`) because `-O0 -g` retains all unused `static` `nxr_core.c` helpers and emits DWARF for them.

## 6. Known Phase 05 boundaries & deferred items

- **Async execution (`E0801`)**: `async fn` and `.await` lower through HIR/MIR (`TerminatorKind::Suspend`) for inspection via `--emit mir`, and Backend 0 rejects compilation with `E0801`. Async executor lowering (`nxr-async`) belongs to Phase 06+.
- **Targets beyond `x86_64-unknown-linux-gnu`**: `aarch64-unknown-linux-gnu` is marked `experimental` (unexecuted on this host); macOS, Windows, Android, and Wasm32 remain `planned`.
- **Tier 1 / Tier 2 backends**: Cranelift (Phase 05b) and LLVM (Phase 12) are out of scope for Phase 05; the `CodegenBackend` ABI is frozen at v1 for their later integration.
- **Whole-local drop tracking**: MIR dataflow and drop flags track initialization at whole-local granularity rather than per-field granularity; complex partial field moves inside `match` destructuring should be promoted to per-field elaboration in a future pass.
- **Inherited Phase 04 `nexa-sema` quirks** (kept unchanged outside the three blocking fixes in Section 3):
  - `Result` exposes `ok`/`err` (`Borrow`), not `is_ok`/`is_err`.
  - `Shared` exposes `new`, not `clone`.
  - No closure-to-`fn`-pointer coercion (`E0201`).
  - Generic struct literals require turbofish (`Pair::<A, B> { ... }`).
  - No `_`-prefixed identifiers (`E0001`).
  - `normalize_ref` maps `borrow mut T` to `mut T`; `deep_resolved` is single-level; `check_await_borrows` keys on `"_"`; `check_user_method` omits `imp.generics` from `substs`.

## 7. Final acceptance and handoff

- **Phase 05 status:** Complete for the MVP IR & native compilation scope described above (Backend 0 strict C11 + `nxr-core` v0.1).
- **Phase 06 unblocked:** Yes; Phase 06 was **not** started in this phase.
- **Final commit:** `dda0f696bb0bddeba2ca9953dc59d7a40e985b56` — implementation, tests, examples, benchmarks, and docs; this hash line was added by a follow-up commit on the same branch.
