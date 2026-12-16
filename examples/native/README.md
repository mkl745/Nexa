# Native Compilation Examples (Phase 05)

Self-contained Nexa programs compiled to native executables via `nexa build` / `nexa run` (Backend 0, strict ISO C11 + `nxr-core`).

| Example | Exercises |
| --- | --- |
| `01_hello.nx` | Minimal hosted `main() -> Result<(), IoError>` and `print` |
| `02_arithmetic_and_control.nx` | Recursion (`factorial`), `while` (`fib`), `for ..=`, `loop`/`break` value, short-circuit `&&`/`\|\|`, `match` with or-patterns and guards |
| `03_structs_enums_generics.nx` | Structs, `impl` methods (`self` / `mut self`), tagged enums, generic `Pair<A, B>` + `swap`, static trait dispatch (`Score`) |
| `04_errors_and_try.nx` | `Result`, `Option`, postfix `?`, `From` error conversion, `.ok()` / `.err()` |
| `05_ownership_and_cleanup.nx` | `String`, `Vec`, `Box`, `Shared`, `Mutex`, `mut` parameter mutation, LIFO `defer`, reverse-order `Drop`, conditional drop flags, statement-end temporary drops |
| `06_closures_and_fnptr.nx` | Named function pointers (`fn(borrow I32) -> I32`), non-capturing and capturing closures |
| `07_modules/main.nx` | Multi-module compilation (`pub mod geometry;`) exporting a `struct` and `fn` |

## Running

```bash
nexa run examples/native/01_hello.nx
nexa build --release --strip -o hello examples/native/01_hello.nx && ./hello
nexa run --opt-level 2 --sanitize address,undefined examples/native/05_ownership_and_cleanup.nx
```
