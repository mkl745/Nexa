# Build System, Package Management & Toolchain Architecture

> **Document Status:** Phase 01 Baseline (2026-12-16)  
> **Covers:** Workstream 6 (Build & Toolchain Architecture).  
> **Related ADRs:** [ADR-0010](../decisions/ADR-0010-query-based-incremental-compilation.md), [COMPATIBILITY_STRATEGY.md](../specification/COMPATIBILITY_STRATEGY.md), [SECURITY_MODEL.md](../specification/SECURITY_MODEL.md).

---

## 1. Design Goals

1. **Cargo-grade ergonomics** (one manifest, one lockfile, one CLI, zero Gradle/CMake boilerplate for normal projects).
2. **Buck2-inspired introspection & explicit DAG** (`nexa query` graph output for LSPs, CI, and AI agents).
3. **Offline-first & Reproducible** (`--locked`, SHA-256 content addressing, `SOURCE_DATE_EPOCH`).
4. **No arbitrary unsandboxed build scripts** (major security upgrade over `npm postinstall` and unrestricted `build.rs`).

---

## 2. Project Manifest (`nexa.toml`)

```toml
[package]
name = "task_api"
version = "0.1.0"
edition = "2027"
surface = "compact"              # advisory lint default: "compact" | "pro" | "mixed"
license = "Apache-2.0"

[targets]
bin = [{ name = "task_api", path = "src/main.nx" }]
# lib = { path = "src/lib.nx", crate_types = ["staticlib", "cdylib"] }

[runtime]
profile = "server"               # "core" | "async" | "server" | "mobile" | "dev"

[dependencies]
# MVP 1: path dependencies only. Registry/git pins added Phase 11+.
math_utils = { path = "../math_utils" }
# sqlite = { version = "^1.0", features = ["wal"] }

[permissions]
# Capability declarations surfaced in `nexa audit` (enforced for Wasm plugins & build tasks)
net = ["listen"]
fs = ["read:./data", "write:./data"]

[profile.dev]
backend = "auto"                 # "c" (MVP 1) | "cranelift" (Ph 5b) | "llvm" (Ph 12)
opt_level = 0
debug_info = true

[profile.release]
backend = "auto"
opt_level = 2
lto = false
strip = true
```

Workspaces use a root `[workspace]` table with `members = ["crates/*"]` and a single shared `nexa.lock` (mirroring Cargo Workspace semantics [1](https://doc.rust-lang.org/cargo/reference/workspaces.html)).

---

## 3. Dependency Graph & Package Resolution

- **MVP 1 (Phase 06):** Local `path = "..."` dependencies + workspace members forming a strict DAG (cycles rejected with full import path trace).
- **Phase 11 (Registry v0.1 — decided in [ADR-0015](../decisions/ADR-0015-package-resolver-and-mirror-format.md)):**
  - **Resolver Algorithm:** **PubGrub** (CDCL-inspired SemVer solver with derivation-tree conflict explanations; **MVS rejected** because native/FFI/pre-1.0 packages require upper bounds and conflict exclusions). Supports default `latest-compatible`, configurable `min-publish-age` supply-chain cooldown, and pluggable `--minimal-versions` CI verification mode.
  - **Mirror Format (`nexa-index/v1`):** Static, zero-DB, content-addressed **sparse HTTP index** (`config.json`, signed `index-root.json` rollback protection, Cargo-style prefix-sharded JSONL metadata, immutable `archives/sha256/<hh>/<sha256>.nxpkg` + optional `.sigstore.json` bundles). Works over HTTPS, S3/CDN, or air-gapped `file://`. No legacy monolithic Git index!
  - **Lockfile (`nexa.lock`):** TOML/JSON with exact resolved version, canonical registry/source alias, **SHA-256 archive digest**, dependency edges, and optional Sigstore provenance bundle hash. Committed for apps; optional/CI-tested for libs. `--locked` fails on drift; `--offline` forbids all network access.
  - **Strict Separation:** Downloading/unpacking/mirroring a package executes **zero code**.

---

## 4. Build Graph, Incremental Compilation & Cache Invalidation

### Two-Tier Incrementality
1. **Intra-Package (Compiler Query DB — Salsa-style):**
   - Inputs: `(FileId, source_text, cfg_flags, PackageGraph)`.
   - Firewall: `item_tree(file)` hash ignores function-body tokens/comments. Editing inside `fn foo()` **never** invalidates `typecheck(bar)` or `item_tree` of dependents ([ADR-0010](../decisions/ADR-0010-query-based-incremental-compilation.md), `rust-analyzer` invariant [2](https://github.com/rust-lang/rust-analyzer/blob/d7c99931d05e3723d878bea5dc26766791fa4e69/docs/dev/architecture.md)).
2. **Inter-Package & Artifact Level (`nexa-build` DAG):**
   - Each action node key = `SHA256(compiler_version_hash, backend_id, target_triple, profile_flags, source_hashes, dep_interface_hashes, nidl_hashes, env_allowlist)`.
   - Outputs stored under `target/<profile>/<target>/` plus optional local content-addressed cache (`~/.cache/nexa/cas/`).
   - **Action Invalidation:** Environment variables NOT explicitly listed in `env_allowlist` are stripped before hashing/running build tasks — eliminating accidental cache misses AND secret leaks!

### Build Extensions Policy
- Prefer **declarative rules** (`[[nidl]]`, `[[assets]]`, `[[shaders]]`) handled natively by `nexa-build`.
- Custom codegen steps (Phase 11+) run as **sandboxed Wasm components** (`nxr-plugin`) with declared inputs, declared outputs, zero network, and zero secret env visibility (aligning with SLSA v1.2 Build L3 isolation [3](https://socket.dev/glossary/supply-chain-levels-for-software-artifacts)).

---

## 5. Cross-Compilation, Linker Integration & SDK Discovery

| Concern | Design |
|---|---|
| **Host vs. Target Triples** | Explicit `--target <arch>-<vendor>-<os>-<abi>` (e.g., `x86_64-unknown-linux-gnu`, `aarch64-linux-android`). Default = host triple. Host build tools/tests run with host triple even during cross builds. |
| **SDK Discovery** | Deterministic priority order: (1) explicit CLI flag / `nexa.toml` toolchain override → (2) standard env vars (`ANDROID_HOME`, `ANDROID_NDK_HOME`, `CC`) → (3) well-known OS paths (`/usr/bin/gcc`, `~/Android/Sdk/ndk/`). `nexa doctor` prints exact discovered paths, versions, and missing requirements — zero silent fallback! |
| **Linker Integration** | **MVP 1:** Invokes system C compiler driver (`gcc`/`clang`) to compile emitted C + link `nxr-core` + `libc`/`libm`. **Phase 12:** Prefer bundled/discovered `lld` for faster parallel linking. **Android target:** Mandatory flags `-Wl,-z,max-page-size=16384 -Wl,-z,common-page-size=16384` (default in NDK r28+/r30+ [4](https://developer.android.com/guide/practices/page-sizes)). |
| **Reproducibility** | Pass `-ffile-prefix-map`, normalize `SOURCE_DATE_EPOCH`, sort inputs/symbol maps deterministically, strip timestamps in archive creation (`ar -D` / deterministic writer). |
| **Artifact Management** | `target/debug/`, `target/release/`, `target/nidl/`, `target/preview/`. `nexa clean` removes build artifacts safely (never touches source files or `~/.cache/nexa` without `--all`). |

---

## 6. CLI Architecture (`nexa`)

All commands support `--json` (machine-readable output), `--offline`, `--locked`, `--color=auto|always|never`, and `--timings`.

| Command | Phase | Purpose |
|---|---|---|
| `nexa new <dir> [--surface compact\|pro] [--template cli\|lib\|server]` | MVP 1 (Ph 6) | Scaffold project + `nexa.toml` + example + test |
| `nexa check [path] [--diagnostic-format=json]` | MVP 1 (Ph 4–6) | Type/borrow check without codegen (fast feedback) |
| `nexa build [--release] [--target ...] [--emit=ast\|hir\|mir\|c]` | MVP 1 (Ph 5–6) | Compile project to native binary/library |
| `nexa run [-- args...]` | MVP 1 (Ph 6) | Build + execute binary target |
| `nexa test [--filter ...]` | MVP 1 (Ph 6) | Compile & run unit/integration tests + doc tests later |
| `nexa fmt [--surface compact\|pro] [--check]` | MVP 1 (Ph 3–6) | Canonical formatting & Compact↔Pro conversion |
| `nexa doctor` | MVP 1 (Ph 6) | Probe host compilers, linkers, NDK/SDKs, Wasmtime, page sizes |
| `nexa nidl <file.nidl>` | Phase 7 | Validate contract & emit Nexa + C header + `_Static_assert` |
| `nexa preview [--mode tui\|svg\|web] [--fixture ...]` | Phase 10 | Headless UI preview without Android SDK/GPU |
| `nexa agent` | Phase 11 | Start stdio JSON-RPC Agent API server |
| `nexa lsp` | Phase 11 | Start stdio LSP 3.17/3.18 server |
| `nexa audit [--unsafe] [--deps]` | Phase 11–12 | Summarize `unsafe`/FFI blocks, capability grants, lockfile integrity |
| `nexa query <deps\|targets\|symbols>` | Phase 11 | Graph introspection for CI/agents/editors |

---

## 7. Build Daemon Feasibility Assessment

- **Recommendation:** **Defer persistent build daemon to Phase 11** (`nexa-lsp` / `nexa-agent` naturally act as the long-lived in-memory query daemon for interactive editing!).
- **Why not MVP 1?** Daemons introduce stale-state bugs, socket permission issues, zombie background processes, and CI/container cleanup complexity (compare Gradle daemon pain). A fast stateless CLI with disk-persisted CAS cache handles small/medium projects cleanly in MVP 1; LSP/Agent already hold hot Salsa databases in RAM for interactive loops.
- **Revisit trigger:** If cold CLI startup + reloading disk query cache exceeds ~150 ms on 50k+ LOC projects, add an opt-in `--daemon` mode over user-private Unix socket (`0600`).

---

## 8. Sources

1. Cargo Workspaces — <https://doc.rust-lang.org/cargo/reference/workspaces.html>
2. `rust-analyzer` Architecture (Salsa Query Firewall) — <https://github.com/rust-lang/rust-analyzer/blob/d7c99931d05e3723d878bea5dc26766791fa4e69/docs/dev/architecture.md>
3. SLSA v1.2 Glossary / Build L3 Isolation — <https://socket.dev/glossary/supply-chain-levels-for-software-artifacts>
4. Android 16 KB Page Sizes — <https://developer.android.com/guide/practices/page-sizes>
