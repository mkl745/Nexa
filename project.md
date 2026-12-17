What the NEXA project is

NEXA is a project to design and build a general-purpose, statically typed, native-oriented programming language and development platform. It is not just a mobile UI DSL and not a wrapper around another language. The goal is a language that can be used for systems programming, backend services, Android/iOS/desktop/cloud applications, native libraries, tooling, and agent-assisted software development.

The project has two syntax surfaces:

· Compact — concise, low-token, inference-friendly, suitable for rapid development and AI-agent generation.
· Pro — explicit, expressive, suitable for large codebases, libraries, systems programming, and precise control.

Both must compile to the same semantic model, type system, and intermediate representation. They must not become two divergent languages.

The proposed platform includes:

· A compiler pipeline: source → lexer → parser → AST → name resolution → semantic/type analysis → HIR → MIR → optimization → backend → linker.
· A modular runtime with profiles such as nxr-core, nxr-mobile, nxr-server, nxr-dev, and nxr-plugin.
· Native interoperability, especially C ABI first, with optional adapters for JVM/Android, Python, JavaScript/TypeScript, WebAssembly, and others.
· A backend framework: HTTP, routing, middleware, JSON, database connectors, logging, configuration, and deployment support.
· A declarative UI engine and mobile platform, starting with Android.
· Preview systems: TUI preview, SVG UI preview, web viewer, and Nexa Studio.
· An agent-oriented API with structured diagnostics, semantic editing, safe recovery, and reversible repair.
· A package manager and ecosystem, introduced gradually.

The project is governed by strict engineering rules: specification-first development, real implementation over stubs, honest reporting, no fake completion, no hidden workarounds, no claiming untested platforms as supported, and no replacing real functionality with mocks while calling it production-ready.

The work is divided into 12 phases:

1. Research, feasibility, product definition, and master architecture
2. Formal language specification
3. Lexer, parser, AST, and compiler frontend
4. Semantic analysis, name resolution, and type system
5. Intermediate representation and native compilation
6. Build system, CLI, package manifest, and toolchain
7. Interoperability, NIDL, and framework adapter engine
8. Runtime and backend platform
9. UI engine and mobile platform
10. Preview systems and Nexa Studio
11. Agent intelligence, auto-recovery, packages, and ecosystem
12. Hardening, security, performance, compatibility, and release

The first MVP is Nexa Language Core: a small but real statically typed compiled language with Compact and Pro syntax subsets, shared semantics, type checking, diagnostics, a real native compilation path, CLI commands, tests, and reproducible example programs. MVP 1 is successful only when a user can write a small Nexa program, get correct diagnostics, compile it to a native executable, run it, and verify behavior with tests.

In short: NEXA is a long-term engineering project to create a real native-oriented programming language and platform, with a compiler, runtime, interoperability layer, backend framework, UI/mobile system, preview tooling, agent API, and package ecosystem — built incrementally, tested, documented, and reported honestly.

## Working environment

The sandbox has no `rustup` and no access to `static.rust-lang.org` or
`crates.io`. Rust is provisioned from PyPI wheels, and the full setup —
including which toolchain has `rustfmt`/`clippy` and which has `rustdoc` — is
documented in [docs/tooling/SANDBOX_RUST_SETUP.md](docs/tooling/SANDBOX_RUST_SETUP.md).
The workspace itself has no registry dependencies (`vendor/` holds the three
crates it needs), so every build runs `--offline`.
