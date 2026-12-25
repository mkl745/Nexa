# Wasmtime Feasibility & Optional Packaging Review (`OQ-PLG-01`, Phase 11G)

- **Date:** 2026-12-25 (UTC)
- **Milestone:** Phase 11G (`11G-plugin`, Workstream 9 Plugin Security & Workstream 6 local registry protocol conformance)
- **Governing Decisions:** `ADR-0006`, `ADR-0007`, `ADR-0010`, `ADR-0017`, `ADR-0046` (`OQ-PLG-01`)
- **Normative Specs:** `docs/tooling/PLUGIN_SECURITY.md`, `docs/architecture/PHASE_11_PLAN.md`, `docs/specification/SECURITY_MODEL.md`
- **Related Precedent:** `docs/release/PUBGRUB_LICENSE_REVIEW_OQ_PKG_01.md` (Phase 11E `OQ-PKG-01`)

---

## 1. Question Under Review (`OQ-PLG-01`)

Per `docs/tooling/PLUGIN_SECURITY.md §10` and `docs/decisions/ADR-0046-plugin-sandboxing-capabilities-and-revocation.md`:

> Should `nexa-plugin` vendor Wasmtime (matching the `ADR-0028` offline vendoring pattern for `rustybuzz`) or keep Wasmtime behind an opt-in non-default Cargo feature / separate workspace crate so default offline compiler builds remain zero-Wasmtime under Contract §6 and dual-toolchain (`1.97.0` / `1.100.1`) offline constraints?

---

## 2. Primary-Source Evidence Collected (2026-12-25)

Primary repository metadata inspected directly via `https://api.github.com/repos/bytecodealliance/wasmtime`:

| Release Inspected | Published | License (`SPDX`) | `edition` | `rust-version` (MSRV) | External Dependency Closure |
|---|---|---|---|---|---|
| **`v52.0.1`** (latest) | 2026-12-22 | `Apache-2.0 WITH LLVM-exception` | `2024` | **`1.98.0`** (**exceeds Nexa `1.97.0`**) | 40+ crates (`wasmtime-environ`, `cranelift-*`, `wasmtime-wasi`, `wasmparser`, `wit-parser`, `serde`, `object`, `postcard`, `pulley-interpreter`, ...) |
| **`v40.0.0`** | — | `Apache-2.0 WITH LLVM-exception` | `2024` | `1.89.0` | 40+ external crates.io crates |
| **`v27.0.0`** (matches `adapters/wasm-plugin-host`) | — | `Apache-2.0 WITH LLVM-exception` | `2021` | `1.80.0` | 143 `[workspace.dependencies]` entries (~100+ external crates.io crates incl. `libc`, `cranelift-*`, `serde`, `object`, `rayon`, `indexmap`, `pulley-interpreter`) |

### Environment & Repository Constraints Verified

1. **Network / Offline Constraint (`ADR-0017`):** In this offline build environment, `crates.io` / `static.crates.io` is unreachable (`SSL_ERROR_SYSCALL`); outbound access is restricted strictly to GitHub/npm/PyPI hosts, and no `wasmtime` binary is installed on `PATH`.
2. **Dual-Toolchain Gate (`ADR-0017`):** Nexa mandates passing offline workspace builds and tests on **both** Rust `1.97.0` and Rust `1.100.1`. Latest Wasmtime `v52.0.1` requires Rust `>= 1.98.0`, failing `1.97.0` outright.
3. **Workspace Safety & License Hygiene:** Nexa enforces `[workspace.lints.rust] unsafe_code = "forbid"`. Wasmtime's JIT/Cranelift runtime internally relies heavily on `unsafe` code across dozens of transitive crates (`libc`, `cranelift-*`, `object`). Vendoring 100+ crates.io packages offline into `vendor/` without `crates.io` access is infeasible and would severely bloat default compiler builds.
4. **Contract §6 & `ADR-0006` Modularity Mandate:** *"Plugin support must be optional (no mandatory dependency in minimal builds/runtime profiles)."* `runtime/nexa-runtime-core` (`nxr-core`) and minimal `nexa-build` / `nexa-sema` / `nexa-parser` / `nexa-hir` MUST remain completely free of Wasmtime and `nexa-plugin` dependencies.

---

## 3. Formal Decision (`OQ-PLG-01` Packaging Spike Outcome)

1. **Do NOT vendor Wasmtime into the default compiler workspace or `vendor/`.** Zero Wasmtime dependency is added to `Cargo.toml`, `compiler/nexa-build`, or `runtime/nexa-runtime-core` (`nxr-core`).
2. **Isolate plugin security & host infrastructure in optional crate `compiler/nexa-plugin`:**
   - Pure Rust (`#![forbid(unsafe_code)]`), `MIT OR Apache-2.0`, **zero external crates.io dependencies** in default offline builds.
   - Exposes an explicit opt-in non-default Cargo feature `wasmtime-backend = []` (disabled by default) reserved for future audited online/vendored Wasmtime integration once online `crates.io` access and MSRV alignment (`>= 1.98` or patched LTS release) are formally authorized in a dedicated ADR/release milestone.
   - `compiler/nexa` declares `nexa-plugin` strictly behind a **non-default Cargo feature** `plugins = ["dep:nexa-plugin"]` (`default = []`), and `runtime/nexa-runtime-core` (`nxr-core`) takes **zero dependency** on `nexa-plugin`.
3. **Strict Honesty Boundary (Zero Fabricated Execution Claims):**
   - Because Wasmtime / WASI 0.3 (`wasm32-wasip2` Component Model) is **not vendored in this offline build**, `nexa-plugin` honestly reports `wasmtime_runtime_available: false` and `wasi03_component_execution: false`, and fails closed with `E0846` (`PLG_ENGINE_UNAVAILABLE`, exit `1`) whenever WASI 0.3 Component execution or `--engine wasmtime` is requested — **never fabricating Wasmtime execution**.
   - To enforce and verify every capability-broker, path/symlink containment, secret redaction, resource-limit, crash-containment, trust/signature/digest-pinning, audit-log, and fail-closed revocation contract specified in `PLUGIN_SECURITY.md §2–§11`, `compiler/nexa-plugin` provides a genuine, bounded, `#![forbid(unsafe_code)]` pure-Rust WebAssembly binary structural validator and isolated Reference Core Wasm sandbox (`ReferenceCoreWasmSandbox`, `nexa.plugin.host/v1`) over real WebAssembly 1.0 modules — explicitly labeled as a pure-Rust Core Wasm conformance/broker sandbox, NOT a substitute for audited Wasmtime/WASI 0.3 production execution.
   - `adapters/wasm-plugin-host/adapter.toml` remains `verification = "designed"` (honestly unverified for full WASI 0.3 Component execution).
4. **Preserved OPEN Questions:**
   - **`OQ-PLG-02`** (OS-level secondary sandboxing: Linux Landlock / seccomp-bpf / non-root container layered with Wasmtime on Tier 1 Linux hosts) remains explicitly **OPEN** (Phase 12 security hardening).
   - All other Phase 11 / Phase 10 OPEN OQs remain explicitly untouched and **OPEN**.
