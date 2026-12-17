# Phase 07 Report — Interoperability, NIDL, and the Adapter Engine

Date: 2026-12-17
Branch: `arena/09b9208d-nexa` (base `9ed501a`)
Status: **complete for the verified surface**, with designed-only adapters
called out explicitly (see §9).

Phase 07's goal was a *real* foreign-function boundary, not a paper one: NIDL
contracts, generated bindings, an ownership/ABI checker, C export, and a
framework-adapter engine that cannot claim support it does not have.

The headline result:

```console
$ ./examples/interop/mathkit/run.sh --check
ok: 9 files generated, deterministic, JSON descriptor is valid
ok: committed bindings match the contract
ok: libmathkit.a + libmathkit.so
ok: Nexa called mk_add/mk_scale/mk_checksum/mk_session_*
ok: C program called Nexa's exported functions
python: ok
node: ok
ok: identical contracts are compatible
ALL INTEROP CHECKS PASSED
```

One contract, one C ABI, four consumers, 0.56 s end to end.

---

## 1. What was built

| Crate | LOC (src) | Tests | Role |
|---|---|---|---|
| `compiler/nexa-ffi` | ~1 450 | 22 (7 unit + 12 boundary-rule + 3 gcc layout cross-check) | ABI model: `CType`, `StructLayout`, `Ownership`, `ErrorTranslation`, `CallbackModel`, `LinkDependency`, `AbiDescriptor`, `collect_link_directives` |
| `compiler/nexa-nidl` | ~5 200 | 7 unit + 8 integration | Lexer, parser, validator, plan (NIDL→C lowering), 7 generators, compatibility checker |
| `compiler/nexa-cbind` | ~1 600 | 4 unit + 1 roundtrip | C header → NIDL contract importer (bindgen) |
| `compiler/nexa-adapter` | ~900 | 7 unit + 5 integration | Adapter manifest model, TOML subset parser, registry, verification rules |
| `compiler/nexa` (CLI) | +~600 | — | `nidl check|gen|compat`, `bindgen c-header`, `adapter validate|list` |
| `examples/interop` | ~1 200 | driven by `run.sh` | mathkit (4 consumers) and c_caller |

Around 9 200 lines of new Rust in the interop crates, all `#![forbid(unsafe_code)]`.

Compiler changes needed to make the boundary real:

* `nexa-sema`: `#[link(...)]` is a known attribute; `*mut T → *const T` is an
  allowed implicit widening (C's `T * → const T *`), the reverse is an error.
* `nexa-mir`: `assignable()` implements the same widening rule at IR level.
* `nexa-codegen-c`: `c_ty` respects `const` so `const T *` and `T *` do not
  silently unify.
* `nexa-build`: collects link directives from every `extern` block in both file
  and package mode and appends them after user `--link-arg`s.
* `nexa-codegen` (Nexa target of NIDL): pointer/callback parameters are declared
  `take` so the C backend passes the pointer by value; a `*const (*const T)`
  parameter now renders as `const T * *` (verified by compiling it).

## 2. CLI surface added

```console
$ nexa nidl check examples/interop/mathkit/mathkit.nidl
contract mk:mathkit 1.0.0: 2 record(s), 1 enum(s), 1 resource(s), 1 callback(s), 8 function(s) across 1 interface(s)

$ nexa nidl gen mathkit.nidl --target python --out generated
nexa: unsupported: callback-registering function `session_watch` omitted from the nexa target

$ nexa nidl compat --old mathkit.nidl --new mathkit.nidl
compatible: 0 incompatible change(s), 0 breaking change(s)

$ nexa bindgen c-header examples/interop/mathkit/generated/mk_mathkit.h --package mk:mathkit@1.0.0
contract mk:mathkit 1.0.0: … (8 functions, symbol names preserved)

$ nexa adapter list adapters --verify
android-jni   direct   >=21 (API level), NDK r25+  1 api(s)  designed
c-abi         binding-generator  C11, SysV x86_64 (verified)  4 api(s)  verified
…
ok   c-abi (binding-generator) verified — 1 test(s)
7 manifest(s) loaded
```

Every generator also accepts `--no-line-directives` (C debug mapping) and a
provenance note that is carried into every emitted file.

## 3. NIDL and lowering

The contract language is documented in `docs/interop/NIDL.md`; the ABI rules in
`docs/interop/ABI.md`. Key decisions, all enforced by tests:

* ownership (`borrow`/`take`/`copy`/`out`) is **mandatory** on non-scalars;
* records are `repr(C)` values and cannot contain pointers, borrows, or resources;
* `result<T, E>` needs an enum with a `0` variant; scalar/record payloads use
  status+out, pointer/resource payloads use the pointer with `int32_t *status`;
* `string`/`bytes`/`list<T>` cross only as pointer+length with `borrow`;
* `option<T>` is a nullable pointer;
* callbacks are a function pointer plus a `void *user_data` id, with a generated
  trampoline;
* unsupported constructs (`async`, callback registration in the Nexa target) are
  reported as `I0004` and omitted — never silently dropped.

Layout is computed independently of any C compiler and cross-checked against
gcc in `compiler/nexa-ffi/tests/layout_c_crosscheck.rs`; the same test compiles
the emitted `_Static_assert` block with `-Werror`.

## 4. The example (`examples/interop/mathkit`)

`mathkit.nidl` describes `Point { x, y }`, `Stats { calls, last }`, a
`Status` enum (`ok=0, bad_input, overflow, null_handle`), an opaque `Session`
resource, an `OnProgress` callback, and 8 functions.

| Leg | Result |
|---|---|
| generation | 9 files, 7 targets, byte-identical on a second run, JSON descriptor validated with `python3 -m json.tool` |
| C library | `libmathkit.a` (3 260 B) + `libmathkit.so` (15 720 B), compiled `-Wall -Wextra -Werror` |
| Nexa → C | demo calls add/scale/checksum/session open-stats-close, output `5 1 6 -8 2282810 0 1` |
| C → Nexa | `caller.c` linked against `libnexa_c_caller.a`: `add=42`, `scale=6,-8`, `checksum=2282810` |
| Python → C | asserts add, overflow → `Status.OVERFLOW`, `Point` struct, checksum, callback with `(done,total,user_data)`, out-scalar tuple, `session_close(None) → NULL_HANDLE` |
| Node → C | N-API addon: int32, double, `Buffer`, `repr(C)` object, external handle with finalizer, status→`Error` with `.code`/`.status` |
| compat | identical contracts compatible; a field-type change is reported `I0006` and exits 1 |

The Python and JavaScript surfaces are generated by the *same* plan as the C
header, so the ABI cannot drift between languages.

## 5. Ownership boundaries

`docs/interop/OWNERSHIP_BOUNDARIES.md` states the four qualifiers, the
per-language translation, and seven documented hazards (e.g. a C library
mutating through a `const` handle, callbacks outliving unregistration, the
Python GIL during callbacks). `nexa-ffi::boundary_rule` encodes the six
mechanical rules; sema and the MIR verifier enforce pointer widening.

## 6. Adapter engine

`compiler/nexa-adapter` turns a manifest into a checkable claim: strategy
(`direct`, `binding-generator`, `source-transformer`, `runtime-bridge`,
`wasm-component`), framework/version range, platforms, runtime dependencies,
permissions, supported APIs, unsupported APIs, semantic differences, and
verification level.

Validation is strict in the direction that matters:

* a `source-transformer` without a **real parser** is an error (regex is a warning);
* `runtime-bridge` needs a boundary and dependencies; `wasm-component` must be `sandboxed`;
* a `verified` claim without a verified test is a warning, and
  `nexa adapter list --verify` fails the run when a test path does not exist.

Seven manifests ship in `adapters/`: `c-abi` (**verified**, points at the
example), `python-embedded` (experimental), and `android-jni`, `kotlin-jvm`,
`flutter`, `react-native`, `wasm-plugin-host` (designed). CI runs `--verify`.

## 7. Documentation

| File | Content |
|---|---|
| `docs/interop/ABI.md` | calling conventions, full type map, layout rules, ownership, errors, callbacks, threading, link/runtime deps, debug mapping, failure modes |
| `docs/interop/NIDL.md` | grammar, lowering table, versioning/compat classes, targets, bindgen limits, explicit non-goals |
| `docs/interop/OWNERSHIP_BOUNDARIES.md` | qualifier rules, per-language translation, hazards, verification table |
| `docs/interop/ADAPTERS.md` | manifest schema, strategies, validation rules, registry, honest status of each adapter |
| `docs/interop/LANGUAGE_SUPPORT_MATRIX.md` | per-language direction/tier/evidence, exact JVM/Android test plan, Python and JS evaluations |
| `docs/architecture/INTEROP_ARCHITECTURE.md` | (Phase 04) updated architecture, now backed by code |
| `examples/interop/mathkit/README.md` | what the example proves and how to run it |

## 8. Verification and metrics

| Check | Result |
|---|---|
| `cargo test --workspace --lib --tests` | **220 tests, 0 failed** (Phase 06: 125) |
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets` | clean (no warnings in interop crates) |
| `nexa nidl check` | 8 functions, 1 callback, 1 resource, 2 records |
| generator determinism | 7 targets × 2 runs, byte-identical |
| C ABI layout vs gcc | 3 cases (`sizeof`/`alignof`/`offsetof`), `-Werror` |
| interop example | `ALL INTEROP CHECKS PASSED`, 0.56 s |
| bindgen round-trip | contract → header → contract preserves symbols, parameters, returns, layouts, enum values |
| runtime impact | 0 B: `nxr-core` is untouched; generated C has no dependency on the interop tooling |

CI gained an `interop-mathkit` job (build driver, `adapter --verify`, `nidl
check`, the full matrix, and the C-caller leg).

### A bug only CI could find

The first CI run of the example segfaulted in the Python leg on the runner's
Python 3.14 (local Python 3.11 tolerated it). `PYTHONFAULTHANDLER=1` pointed at
`session_pump`: the generated `session_watch` built its `CFUNCTYPE` in a
temporary, so the libffi closure was freed while the C library still held the
function pointer. The generator now keeps every registered callback alive in a
`_CALLBACKS` registry and hands the C side a fresh id as `user_data`; the test
deletes its own reference and calls `gc.collect()` before pumping, so the
regression cannot come back silently. This is exactly the class of lifetime bug
`docs/interop/OWNERSHIP_BOUNDARIES.md` is about.

## 9. Honest gaps

| Gap | Consequence |
|---|---|
| No JDK/NDK in the reference environment | JNI/Java output is generated and *not compiled*; `android-jni`/`kotlin-jvm` stay `designed`, with an exact test plan in the support matrix |
| No Flutter SDK, no component-model toolchain | `flutter`/`wasm-plugin-host` manifests are designed-only; WIT is emitted but not validated by `wasm-tools` |
| TypeScript is a declaration surface | `.d.ts` is generated; nothing claims TS runs natively |
| No embedded interpreters | CPython/JVM/JS are never linked into a Nexa process |
| Callbacks are one-way | Nexa 0.1 cannot construct a C function pointer (`E0203`/`E0502`); `session_watch` is omitted from the Nexa target with `I0004` |
| No pointer arithmetic/indexing in Nexa | byte buffers cross as `repr(C)` records or via generated pointer+length code |
| Windows/C++ ABI unverified | Win64 is modelled, not tested; C++ is limited to the `extern "C"` subset |
| `nexa-cbind` heuristics | tokenizer drops some literals; inference of the error enum and of NIDL names is documented, not semantic-preserving |
| Python/Node legs are in the example, not `cargo test` | CI runs the script; a failure is a job failure, not a unit-test failure |

None of these are hidden: each one is written into the manifest, the support
matrix, or the ABI doc that owns it.

## 10. Recommended next steps (Phase 08+)

1. Function-pointer *values* in Nexa (`E0203`/`E0502`), which unblocks callbacks
   into Nexa and removes the only `I0004` omission in the example.
2. A JVM/Android harness — the manifests already contain the acceptance plan.
3. `wasm-tools validate` on generated WIT in CI once a component toolchain is
   provisioned.
4. Async/promise bridging (N-API promises, Kotlin coroutines) on top of the
   existing callback model.
5. `nexa nidl gen --target ts` → real TurboModule/React-Native glue, driven by
   the `.d.ts` that already exists.
