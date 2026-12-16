# Nexa language examples (Core-2027)

These examples are specification fixtures, not evidence of an implemented compiler. Compact and Pro examples share semantics. Compile with matching edition/surface; Async-2027 and Interop-2027 examples are feature/profile-gated. Each numbered fixture is an independent source unit unless noted.

- `hello_compact.nx`, `hello_pro.nx`: complete small programs.
- `errors.nx`: typed Result/Option-style error propagation and main error contract.
- `ownership.nx`: move, borrow, heap, shared mutation and defer examples.
- `valid_core.nx`: synchronous language, data, control flow, types, ownership and error examples (IDs 02–47).
- `equivalence.nx`: matching Compact/Pro pairs, separated with explicit section markers.
- `async_examples.nx`: Async-2027 only.
- `ffi_examples.nx`: Interop-2027 syntax example, explicitly not executable until NIDL and audited FFI runtime ship.
- `invalid_examples.md`: compile-fail snippets plus expected diagnostic category (34 cases).
- Normative catalog: `docs/specification/CONFORMANCE_TESTS.md`.
