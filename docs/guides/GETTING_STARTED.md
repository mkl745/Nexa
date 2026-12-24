# Getting Started with Nexa

## 1. Toolchain

Nexa's compiler and tools are written in Rust. The repository pins a
toolchain in `rust-toolchain.toml` (currently **1.100.1**; components
`rustfmt`, `clippy`; MSRV floor **1.97**). With rustup installed, plain
`cargo build` picks it up automatically.

You also need a C11 compiler (`cc`, `gcc`, or `clang`) on `PATH`: the native
backend emits strict C11 and compiles it with the system compiler.

Offline/sandbox environments can provision Rust 1.97.0 from the
`arena-rust-toolchain` PyPI wheels instead (see
`docs/tooling/SANDBOX_RUST_SETUP.md`); doctests then cannot run (no
`rustdoc`) — see `docs/testing/TESTING.md`.

## 2. Build and run the CLI

```sh
cargo build -p nexa          # builds the nexa driver
./target/debug/nexa --help   # command surface (docs/tooling/CLI.md)
```

## 3. First program

```sh
./target/debug/nexa new hello
cd hello
../target/debug/nexa check    # type-check without emitting code
../target/debug/nexa build    # native binary via the C11 backend
../target/debug/nexa test     # run the package test harness
```

Single files work too: `nexa run ../examples/language/hello_compact.nx`.
Both syntax surfaces are covered by `examples/language/` —
`hello_compact.nx` and `hello_pro.nx` print the same thing.

## 4. Explore the platform

- Language tour: `examples/language/` (ownership, errors, closures, async
  examples) and `examples/native/01…07` for compiled behavior.
- Interop: `examples/interop/mathkit/run.sh --check` runs the full matrix
  (C caller, Nexa→C, Python ctypes, Node N-API, NIDL compatibility).
- Backend sample: `backend/nexa-server` (notes service on the real HTTP +
  SQLite stack).
- UI engine: `runtime/nexa-ui` with the headless mobile MVP in
  `runtime/nexa-ui/tests/mobile_mvp_9i.rs` (Android device execution is not
  yet available — see `reports/PROJECT_AUDIT.md`).

## 5. Where to read next

| Topic | Document |
|---|---|
| Language semantics | `docs/specification/LANGUAGE_SPEC.md`, `TYPE_SYSTEM.md`, `MEMORY_MODEL.md` |
| Tooling and manifests | `docs/tooling/CLI.md`, `BUILD_SYSTEM.md`, `PROJECT_MANIFEST.md` |
| Runtime and UI architecture | `docs/runtime/`, `docs/ui/` |
| Design decisions | `docs/decisions/` (start with ADR-0001…0005) |
| What is not claimed | `docs/release/KNOWN_LIMITATIONS.md` |
| Project state and history | `reports/`, `CHANGELOG.md` |
