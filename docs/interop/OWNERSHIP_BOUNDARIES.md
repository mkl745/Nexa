# Ownership at language boundaries (Phase 07)

Status: **implemented** in the C ABI and every validated generator. The rule
set is enforced by `nexa-ffi::boundary_rule` and by NIDL validation (`I0003`).

Nexa's ownership model (Phase 05/06) is value-based with explicit `borrow`,
`mut`, `take`, and `Drop`. A foreign language has none of those guarantees, so
the boundary must *state* ownership in the signature and *translate* lifetimes
explicitly. There is no implicit "the GC will handle it" anywhere.

## 1. The four qualifiers

| Qualifier | Caller | Callee | C spelling |
|---|---|---|---|
| `copy` | keeps its value | receives an independent copy | value or `const T *` |
| `borrow` | owns, must outlive the call | may read during the call only | `const T *` |
| `take` | gives up ownership | must destroy exactly once | `T *` |
| `out` | owns before and after | may write during the call | `T *` |

Rules enforced mechanically:

1. Every non-scalar parameter and return carries a qualifier. Missing qualifier
   is `I0003`, not a default.
2. `borrow` never outlives the call unless the declaration says otherwise
   (`callback.outlives_call` is the only exception, and it is explicit).
3. `take` on a resource means the callee calls the declared destructor
   (`<prefix>_<name>_close`-style function). Nothing else frees it.
4. `out` scalars are write-only from the callee's perspective and are
   returned to the caller on the Nexa/Python side.
5. A pointer obtained with `take` may not be used again after the transfer; the
   Nexa wrapper's signature makes that visible (the value is consumed).
6. `*mut T` may be used where `*const T` is expected, never the reverse (sema
   and the MIR verifier both enforce this).
7. Records are values: no record may contain a pointer, borrow, or resource.

## 2. Per-language translation

| Language | Ownership translation | What is impossible |
|---|---|---|
| C | manual; the header is the contract | nothing is checked for you; `_Static_assert` only checks layout |
| Nexa | `take`/`borrow` in the wrapper signature; `Result` for errors | callback registration (no fn pointers), `null` |
| Python (`ctypes`) | handles are wrapped explicitly; `session_close` closes; `__del__` is not used as a destructor; the generated module keeps every registered callback alive in `_CALLBACKS` | the GC never closes a `take` resource for you, and a callback that Python drops becomes a dangling C function pointer |
| JavaScript / TS | the N-API addon owns lifetimes; an `external` with a finalizer is a *backstop* | JS cannot express `borrow`; a callback must be kept alive by the addon |
| JVM (designed) | `AutoCloseable` wrappers over `take` handles | finalizers are non-deterministic; `Cleaner` is a backstop only |
| WASM (designed) | component resources; host owns the handle table | no raw pointers at all |

The three verified directions in the example:

* **Nexa → C**: `session_open` returns `take Session`; `session_close` consumes
  it; the Nexa demo closes exactly once, and calling `session_close(NULL)`
  from Python reports `null_handle` instead of crashing.
* **C → Nexa**: exported functions take `repr(C)` values; C owns nothing that
  Nexa allocated because no Nexa allocation crosses the boundary.
* **Python → C**: `session_stats` fills caller-allocated `out` scalars; the
  generated module allocates them and returns them, so Python never holds a
  pointer to library-owned memory.

## 3. Documented hazards (reported, not hidden)

| Hazard | Why it is not solved in 0.1 | Test/evidence |
|---|---|---|
| Use-after-close in C/Python | no generation of runtime checks in a library that must stay small | Python test asserts a second close fails with `bad_input`/`null_handle` |
| Callback invoked after unregistration | C has no unregistration in the contract; `outlives_call` is documentation | `CallbackModel::validate` rejects lifetimes it cannot express |
| Foreign runtime frees a callback closure (found on Python 3.14) | ctypes frees the libffi thunk when the `CFUNCTYPE` object is collected, but the library only stored the pointer | the generated Python module owns each registration (`_CALLBACKS`), and `py/test_mathkit.py` deletes its own reference and forces `gc.collect()` before pumping the session |
| Library mutates behind a `const` handle | C's `const` is advisory; the mathkit library does exactly this | documented in the example's C source and in `ABI.md` §3 |
| Thread-affinity | cannot be checked without the library's help | `ThreadConstraint` metadata + documented default (`creator-thread`) |
| Python GIL during callbacks | `ctypes` re-acquires the GIL per callback; a long callback blocks other Python threads | documented in `LANGUAGE_SUPPORT_MATRIX.md` |
| Double free after `take` | the consuming signature makes it a compile error in Nexa | NIDL `take` + wrapper signatures |

## 4. Escape hatches

* `opaque T` lets a contract name a foreign type it does not describe; it can
  only be passed behind a pointer. This is how raw `sqlite3 *`-style handles are
  modelled without pretending to know their layout.
* `nexa bindgen` never invents ownership: where C is ambiguous (`T *`), it
  emits `out` and a skip note if even that is unsafe.
* A project that needs richer semantics must extend the contract by hand — the
  generator is not allowed to guess.

## 5. Verification

| Rule | Where it is tested |
|---|---|
| Qualifier required on non-scalars | `nexa-nidl` unit tests (`I0003`), example contract |
| `take` resource consumed once | `examples/interop/mathkit` Nexa demo + Python test |
| `out` scalars | Nexa demo, Python test, C header `_Static_assert`-free but typed |
| pointer widening only | `nexa-sema` unify rule, `nexa-mir` verifier `assignable` |
| layout identity | `compiler/nexa-ffi/tests/layout_c_crosscheck.rs` |
| error translation | Python/JS tests assert `variant`/`code` on an overflow |

## 6. Minimal-runtime guarantee

The ownership machinery lives entirely in generated code and in `nexa-ffi`
(a build-time library). The Nexa runtime (`nxr-core`) gains nothing: no
Python, JVM, or JS API is referenced by generated C, and `ctypes`/N-API only
appear in the *host* language's own files. Removing `examples/interop` and the
`nexa-*` tooling crates leaves a runtime identical to Phase 06 (verified by the
workspace test suite and by `std`-only builds of the examples).
