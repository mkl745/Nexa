# Quick Start

> **Status (2026-12-26):** every command below was executed against the
> repository at the Phase 12H head (Rust 1.97.0 debug build). Outputs shown
> are the observed outputs, not ideals. Longer walkthrough:
> `docs/guides/GETTING_STARTED.md`. CLI reference: `docs/tooling/CLI.md`.

## 1. Build the driver once

```sh
cargo build -p nexa
```

(45–60 s on a quiet 2-vCPU host. Use `--release` if you prefer.)

## 2. Hello, end to end

```sh
./target/debug/nexa new hello
cd hello
../target/debug/nexa check
../target/debug/nexa build
../target/debug/nexa test
```

Observed:

```
created cli project `hello`
check passed: 1 function(s) analyzed
built bin:hello -> .../hello/target/debug/x86_64-unknown-linux-gnu/hello
test smoke ... ok
test result: ok. 1 test(s) passed
```

## 3. Run the example programs

From the repository root:

```sh
./target/debug/nexa run examples/language/hello_compact.nx
./target/debug/nexa run examples/language/hello_pro.nx
./target/debug/nexa run examples/native/01_hello.nx
```

Observed outputs:

```
Nexa                                  # hello_compact.nx and hello_pro.nx
Hello from native Nexa!               # 01_hello.nx
```

Both syntax surfaces print the same thing from equivalent programs — see
`docs/guides/COMPACT_VS_PRO.md`. `examples/language/ownership.nx` and
`equivalence.nx` define semantics but **no `main`**, so `nexa run` reports
`error[E0920] 1:1: cannot build executable artifact: no `main` entry function found` — expected, not a bug.

## 4. The interop smoke test (optional)

```sh
NEXA=$PWD/target/debug/nexa ./examples/interop/c_caller/run.sh
```

Observed at the Phase 12H head (identical to Phase 12G's observation):

```
add=42
scale=6,-8
checksum=2282810
```

The full matrix (C, Python ctypes, Node N-API, NIDL) is
`examples/interop/mathkit/run.sh --check` — it needs `python3`, a C
compiler, and optionally Node headers; see `examples/interop/mathkit/README.md`.

## 5. The 60-second language tour

Nexa has two surfaces over one semantic model. Compact:

```nx
use std::console::{print, IoError};

fn greet(name: str) -> Result<(), IoError> = print(name)

fn main() -> Result<(), IoError> {
    let name = "Nexa"
    greet(name)?
    Ok(())
}
```

Pro (same program, explicit):

```nx
use std::console::{print, IoError};

fn greet(borrow name: str) -> Result<(), IoError> {
    print(name)
}

fn main() -> Result<(), IoError> {
    let name: borrow str = "Nexa";
    greet(name)?;
    Ok(())
}
```

Both programs are the committed `examples/language/hello_compact.nx` and
`hello_pro.nx`, both verified to print `Nexa` (2026-12-26).

Ownership (the rule that makes Nexa different): a value has exactly one
owner; passing it by value moves it; borrowing (`borrow`) lends it without
ownership; `?` propagates `Result` errors; there are no exceptions. See
`docs/guides/LANGUAGE_TUTORIAL.md`.

## 6. Things that will bite you, quickly

- `nexa fmt <file-with-comments>.nx` **refuses** (exit 1) rather than
  deleting comments — the whole-file formatter preserves none yet
  (`OQ-EDT-01`). Verified: exit 1, file untouched. Use your editor's
  whitespace trimming or LSP/agent localized formatting instead.
- Deeply nested expressions (~600 parentheses) **abort the compiler**
  (stack overflow, exit 134). It is loud, not silent; see
  `docs/release/KNOWN_LIMITATIONS.md` (Phase 12D addendum).
- `nexa run examples/language/ownership.nx` fails with `E0920 … no main
  entry function found` — that file is a semantics fixture, not a program.
- Desktop/sandbox numbers are never device numbers. There is no verified
  physical-device or macOS/Windows run; see
  `docs/release/SUPPORTED_FEATURES.md`.

## Next steps

`docs/guides/LANGUAGE_TUTORIAL.md` (the tour), then
`docs/release/SUPPORTED_FEATURES.md` (what is actually supported) and
`docs/release/KNOWN_LIMITATIONS.md` (what is deliberately not claimed).
