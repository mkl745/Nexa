# Nexa C ABI (Phase 07)

Status: **implemented and exercised**. The interop core lives in
`compiler/nexa-ffi`; generators live in `compiler/nexa-nidl/src/codegen/`; the
end-to-end proof is `examples/interop/mathkit/run.sh`.

The C ABI is the only foreign boundary Nexa 0.1 claims. Everything else (JVM,
Python, JavaScript, WASM) is either generated *from* this ABI or explicitly
marked as designed-only in `docs/interop/LANGUAGE_SUPPORT_MATRIX.md`.

## 1. Scope

| Aspect | Decision |
|---|---|
| Calling conventions | System V AMD64 (verified), AArch64 AAPCS64 (modelled), Win64 (modelled) |
| C standard | C11 (`_Static_assert`, `_Alignof`, `stdint.h`) |
| Symbol naming | `<namespace>_<package>_<name>` for libraries; `nx_u_<fn>` for Nexa exports |
| Layout | `repr(C)` only; no packing attribute in 0.1 |
| Verification | `_Static_assert` block emitted into every generated header |
| Toolchain | `nexa-ffi` is a pure library: no `unsafe`, no FFI of its own |

`AbiFamily::for_target` selects the family from the target triple. `size_t`
width follows the family (8 on all three), so a header generated for one family
is *parseable* on another but only asserted on the one it was generated for.

## 2. Type mapping

| NIDL | C | Nexa | Size / alignment |
|---|---|---|---|
| `i8`..`i64`, `u8`..`u64` | `intN_t` / `uintN_t` | `I8`..`U64` | exact |
| `isize` / `usize` | `intptr_t` / `size_t` | `Isize` / `Usize` | 8 / 8 |
| `bool` | `bool` | `Bool` | 1 |
| `f32` / `f64` | `float` / `double` | `F32` / `F64` | 4 / 8 |
| `()` | `void` | `()` | 0 |
| `record` | `struct <Name>` by value | `#[repr(C)] struct` | computed |
| `enum` | `enum` (C `int`) | `enum` with `I32` values | 4 |
| `resource` | `struct <prefix>_<Name> *` | opaque `*mut`/`*const` | 8 |
| `string` / `bytes` | `const uint8_t *` + `size_t` | `*const U8` + `Usize` | 8 + 8 |
| `list<T>` | `const T *` + `size_t` | pointer + length | 8 + 8 |
| `option<T>` | `T *` (NULL = absent) | pointer | 8 |
| `result<T, E>` | status `int32_t` + `T *out` | `Result<T, E>` | see §4 |
| callback | `typedef … (*<prefix>_<name>_fn)(…, void *user_data)` | not constructible | 8 |
| `opaque T` | `struct T` behind a pointer | `*mut T` | 8 |

`CType::from_nexa_spelling` rejects `String`, `str`, `Vec<U8>`, `I128`, `U128`,
`Option<T>`, and `borrow str` as *by-value* FFI types; those must use the
lowered pointer+length form. `CType::layout` refuses `void`, function types and
unsized aggregates, so a descriptor can never claim a size for something the C
ABI does not define.

Layout rules are the C ones, implemented independently of any C compiler:

* each field is placed at the next offset aligned to its own alignment;
* the struct's alignment is the maximum field alignment (1 if empty);
* the size is rounded up to the struct's alignment;
* nested `repr(C)` structs are laid out as fields (verified against gcc in
  `compiler/nexa-ffi/tests/layout_c_crosscheck.rs`).

Ground truth from that test: `struct Wrap { U8 tag; struct Pair { U8, U8 } pair; I32 buf[3]; }`
has `sizeof = 16`, `alignof = 4`, `offsetof(pair) = 1`, `offsetof(buf) = 4`.

## 3. Ownership at the boundary

| NIDL qualifier | C | Meaning |
|---|---|---|
| `copy` | value / `const T *` | callee receives a copy; caller keeps the original |
| `borrow` | `const T *` | callee may read; caller keeps ownership |
| `take` | `T *` | ownership transfers; callee must destroy |
| `out` | `T *` | callee writes; caller retains ownership |

Pointers cross as *values*: in generated Nexa wrappers a raw pointer parameter
is declared `take` so the C backend passes it by value instead of creating a
pointer-to-pointer (this differs from Nexa's default by-reference parameter
mode and is covered by the example).

Only safe pointer widening is allowed: a `*mut T` value may be used where
`*const T` is expected (C's implicit `T * -> const T *`). The reverse is a type
error in sema *and* in the MIR verifier.

## 4. Errors

`result<T, E>` requires `E` to be an enum with a variant whose value is `0`
(the success value). Lowering:

| Payload | Return | Out parameter |
|---|---|---|
| scalar / record `T` | `int32_t` status | `T *out` |
| `()` | `int32_t` status | none |
| pointer / resource | `T` pointer (NULL on error) | `int32_t *status` |

The pointer form exists because Nexa 0.1 has no `null` literal, so a
pointer-to-pointer out parameter could not be initialised in generated Nexa.
Any non-zero status must map to a declared enum variant; unknown codes are
surfaced as an error with the raw number (`StatusPlan`), never silently
ignored.

## 5. Callbacks

A callback is a C function pointer plus an opaque `void *user_data` id:

```c
typedef void (*mk_mathkit_on_progress_fn)(uint32_t done, uint32_t total, void *user_data);
void mk_mathkit_on_progress_trampoline(uint32_t done, uint32_t total, void *user_data);
```

The trampoline is generated into `<prefix>_callback_shim.c` and forwards to the
Nexa-exported dispatcher `<prefix>_cb_<name>(intptr_t id, …)`. Rules:

* registration functions take the function pointer **and** the `user_data`
  value (two C parameters), so the library never has to guess an id;
* the *binding* owns the closure: Python's `ctypes` frees a `CFUNCTYPE` thunk as
  soon as the object is collected, so the generated module keeps every
  registration alive and passes its id as `user_data`. A library must not invoke
  a callback after the owning handle is closed;
* the callback ABI is fixed at generation time, including `user_data`; a
  library may store the pair and call it later (`outlives_call`);
* Nexa 0.1 cannot construct a C function pointer, so callback-registering
  functions are omitted from the Nexa target with an `I0004` diagnostic
  (reported, not silently dropped). C and Python *can* register callbacks, and
  the example proves both.

## 6. Threading

`ThreadConstraint` (`nexa-ffi`) records `any`, `creator-thread`,
`main-thread`, `blocking`. Generators carry the constraint into documentation
comments; no generator pretends to enforce it, because a C library cannot be
introspected. The rule is documented and tested as metadata, and the FFI
guidance is: a foreign library must be assumed `creator-thread` unless its own
documentation says otherwise.

## 7. Link and runtime dependencies

`#[link(name = "mathkit", kind = "static")]` on an `extern "C"` block is
collected by the driver (`nexa_ffi::collect_link_directives`) in both file and
package mode and appended to the link line, after any `--link-arg`. NIDL
`link "mathkit" (kind = "static");` is carried into the generated Nexa module as
the same attribute, so a contract and its bindings cannot drift.

`LinkDependency::linker_args` expands to `-l<name>`, `-L<dir>`, or a direct
`.a`/`.o` path. `RuntimeDependency` records what must be present at run time
(shared object, interpreter, SDK) and is written into the JSON descriptor.

Unresolved or malformed link attributes are hard errors (`E0513`): a missing
library must fail the build, not fail at run time.

## 8. Debug and source mapping

Generated C keeps `#line` directives by default (`--no-line-directives` turns
them off), so a debugger steps from generated wrappers back to the `.nx` file
and line that caused them. `SourceMapping` in `nexa-ffi` models
Nexa-line ↔ C-line pairs for tooling that prefers a mapping table over
directives; `nexa nidl gen --target json` includes the contract-level mapping
information and the ABI descriptor.

## 9. Failure modes that are reported, never guessed

| Situation | Behaviour |
|---|---|
| type with no C representation | hard error at descriptor validation |
| step/str/Vec by value | `E0512`-style rejection with the lowering that is required |
| `async` function | `I0004` Unsupported; omitted from the C header |
| callback parameter on the Nexa side | `I0004` Unsupported; omitted from the Nexa wrapper |
| unknown status code | reported as an error with the raw code |
| declared library missing | linker error with the attribute span |
| ABI drift | compile-time `_Static_assert` failure in the consumer TU |

## 10. Verification

| Claim | Evidence |
|---|---|
| Layout matches gcc | `compiler/nexa-ffi/tests/layout_c_crosscheck.rs` (3 tests, gcc-compared) |
| Descriptor validates | same file, `c_layout_assertions` compiled with `-Werror` |
| Generated header compiles | `examples/interop/mathkit/run.sh`, `-Wall -Wextra -Werror` |
| Nexa calls C | `run.sh` Nexa demo against `libmathkit.a` |
| C calls Nexa | `run.sh` `c_caller` against `libnexa_c_caller.a` |
| Link metadata drives the link line | `run.sh` Nexa demo: only `-L<build>` is passed by hand |
