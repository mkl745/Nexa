# Nexa

Nexa is a general-purpose, statically typed, native-oriented programming
language and development platform — not a mobile UI DSL and not a wrapper
around another language. It targets systems libraries, command-line tools,
backend services, desktop and mobile applications, and agent-assisted
development.

Nexa has two syntax surfaces that compile to one semantic model:

- **Compact** — concise, low-token, inference-friendly; designed for rapid
  development and AI-agent generation.
- **Pro** — explicit and expressive; suited to large codebases, libraries,
  and systems programming.

## Status

Nexa is under active development (pre-release, version 0.1.0). The project
follows a phased, evidence-based plan (`docs/NEXA_MASTER_PROMPTS.md`) and
reports real status only — see `reports/` for the per-phase record and
`docs/release/KNOWN_LIMITATIONS.md` for what is deliberately not claimed.

As of 2026-12-26: language front-end, semantic engine, HIR/MIR, native C11
compilation, build system/CLI, C-ABI interoperability (NIDL + adapters),
runtime/backend platform (async, net, TLS, HTTP, SQLite), the pure-Rust
UI engine (layout, rendering, text, a11y, navigation), preview systems and
Studio foundations, and the agent/package/LSP ecosystem are implemented
with documented limitations. Phase 12 (release readiness) is closed by
`reports/PHASE_12_REPORT.md` (status
`PASSED_WITH_DOCUMENTED_LIMITATIONS`): the evidence supports a
**source-only release candidate within PD-1's scope**, and **no release
has been made** — no tag, no published artifact, no signed binary, no
registry entry exists, and this text is not itself a release. Android
verification is emulator-only (no physical-device run); see
`docs/release/RELEASE_READINESS.md` for the 13-area readiness matrix,
`docs/release/SUPPORTED_FEATURES.md` for the source-only RC scope (PD-1),
`docs/release/SECURITY_REVIEW.md` for the signed PD-3 security register,
and `docs/release/KNOWN_LIMITATIONS.md` for what is deliberately not
claimed.

## Quick start

Requires a Rust toolchain (see `rust-toolchain.toml`; pinned 1.100.1, MSRV
1.97) and a C11 compiler for native builds.

```sh
cargo build -p nexa
./target/debug/nexa new hello
cd hello
../target/debug/nexa check
../target/debug/nexa build
../target/debug/nexa test
```

Run the language examples with `nexa run examples/language/hello_compact.nx`
(and `hello_pro.nx`), and the interop matrix with
`examples/interop/mathkit/run.sh --check`. See `docs/guides/QUICK_START.md`
for a verified five-minute path, `docs/guides/INSTALLATION.md` for setup
details, `docs/guides/GETTING_STARTED.md` for the longer walkthrough, and
`docs/tooling/CLI.md` for the full CLI.

## Repository layout

| Path | Contents |
|---|---|
| `compiler/` | lexer, parser, AST, sema, HIR, MIR, codegen (C11), FFI, NIDL, build, CLI |
| `runtime/` | core runtime, async, net, TLS, HTTP, DB (SQLite), platform, UI engine, C runtime (`nxr-core`) |
| `backend/` | `nexa-server` sample backend service |
| `adapters/` | framework adapter manifests (C, JNI, Kotlin, Python, Flutter, React Native, WASM) |
| `docs/` | architecture, specification, decisions (ADRs), UI/runtime/interop/tooling docs |
| `reports/` | per-phase reports and audits |
| `examples/` | language, native, interop, and mobile sample material |
| `vendor/` | pinned, patched, provenance-documented dependency sources |

## Documentation map

- Installation: `docs/guides/INSTALLATION.md` · Quick start: `docs/guides/QUICK_START.md`
- Language tutorial: `docs/guides/LANGUAGE_TUTORIAL.md` · Surfaces: `docs/guides/COMPACT_VS_PRO.md`
- Specification: `docs/specification/` (language, type system, memory model, equivalence, …)
- Architecture: `docs/architecture/` · Backend/Android/interop tutorials: `docs/guides/`
- Decisions: `docs/decisions/` (ADR-0001 … ADR-0046)
- More guides: `docs/guides/` — package management, troubleshooting, FAQ, migration
- Known limitations: `docs/release/KNOWN_LIMITATIONS.md` · Support scope: `docs/release/SUPPORTED_FEATURES.md`
- Release candidate: the Phase 12 closure head is formalized as the source-only RC `v0.1.0-rc.1` (see `docs/release/RC_0_1_0_RC1.md`); no published artifacts exist.
- Contributing: `CONTRIBUTING.md` · Security: `SECURITY.md` · Changelog: `CHANGELOG.md`

## License

Licensed under either of Apache License, Version 2.0 or the MIT license, at
your option. The decision is recorded in `CHANGELOG.md` (2026-12-19); both
full texts are in `LICENSE`.
