# Project manifest and lockfile

Nexa projects are declared in `nexa.toml`. The parser accepts the documented TOML subset and rejects unknown keys and invalid types rather than silently ignoring them.

```toml
[package]
name = "hello"
version = "0.1.0"
edition = "2027"
surface = "compact"

[targets]
bin = [{ name = "hello", path = "src/main.nx" }]

[runtime]
profile = "core"
```

Package names begin with a lowercase ASCII letter and continue with lowercase letters, digits, `_`, or `-`; versions use SemVer. Source roots default to `src/main.nx` and `src/lib.nx`; `[targets]` can declare explicit binary and library targets. A `mod x;` declaration resolves to `x.nx` or `x/mod.nx` relative to its containing source directory; declaring both layouts is an error. Glob imports are not supported.

Path dependencies are declared under `[dependencies]`, for example `util = { path = "../util" }`. Features are declared under `[features]` and selected with `--features` or `--all-features`. Runtime profiles and permissions are manifest inputs; unsupported runtime capabilities are not synthesized by the CLI.

`nexa.lock` records the resolved package name, version, source and content digest. The workspace root owns a shared lockfile. Normal builds/checks update a missing or stale lock; `--locked` reports drift without writing. Commit the lockfile for reproducible CI builds. The initial implementation supports path dependencies; registry resolution is reserved for a later phase.

Optional Wasm build extensions (`[[build_extensions]]`, Phase 11G, `PLUGIN_SECURITY.md §2.1`, `ADR-0046`) may declare `id`, `manifest` (relative path to `nexa.plugin.manifest/v1`), and optional `output_dir`. Native `.so`/`.dll`/`.dylib` extensions (`E0846`) and path escapes (`E0819`) are rejected at parse time; because Wasmtime/WASI 0.3 plugin execution is optional and not vendored in offline builds (`OQ-PLG-01`), building a package declaring `[[build_extensions]]` fails closed with `E0846` rather than silently skipping or executing native code (`[[nidl]]` and `[[assets]]` are preferred per `ADR-0010`).
