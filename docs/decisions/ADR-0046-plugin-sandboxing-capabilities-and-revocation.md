# ADR-0046: Wasm Component Model Plugin Sandboxing, Capability Broker, and Fail-Closed Revocation

- **Status:** Accepted (Phase 11A design)
- **Date:** 2026-12-24
- **Related:** ADR-0006 (optional modular runtime profiles), ADR-0007 (interop & sandboxed Wasm component rule), ADR-0009 (agent safety & patch tiering), ADR-0010 (sandboxed Wasm build extensions), ADR-0033 (deterministic resource budgets), ADR-0044 (registry trust & signatures)
- **Supersedes:** nothing. **Governs:** `docs/tooling/PLUGIN_SECURITY.md`.

## Context

Phase 11 Workstream 9 requires defining plugin permissions, capability model, resource limits, isolation, version compatibility, signature/trust policy, audit logs, and revocation behavior — explicitly mandating: *"Use WebAssembly sandboxing where appropriate, but do not assume sandboxing alone eliminates every security risk."* Meanwhile, Contract §6 requires that plugin support remain optional and excluded from minimal compiler/runtime builds (`Cargo.toml` currently has no Wasmtime dependency), and `adapters/wasm-plugin-host/adapter.toml` remains `verification = "designed"`.

## Decision

1. **Untrusted third-party plugins MUST run in Wasm Component Model (`wasm32-wasip2` / WASI 0.3 via Wasmtime):** Applies to build extensions (`[[build_extensions]]`, preferred over unrestricted `build.rs` per `ADR-0010`), tooling/LSP/Studio plugins (`nxr-plugin`), and opt-in runtime plugins. Dynamic loading of untrusted native `.so`/`.dll` plugins in-process is forbidden (`ADR-0007`, `SECURITY_MODEL.md` T4/T5).
2. **Optional crate isolation (Contract §6):** Plugin hosting lives in an optional crate (`compiler/nexa-plugin`, gated by explicit feature/crate boundary, `OQ-PLG-01`) so core compiler crates and `nxr-core` take zero Wasmtime dependency. Crate forbids `unsafe_code`.
3. **Deny-by-default capability broker (`nexa.plugin.manifest/v1`):** Plugins declare explicit minimal permissions (`fs_read` scoped globs, `fs_write` isolated output dir only, `net: []` default, `env: []` for build extensions, `clock: logical`, `random: seeded`, `propose_patch: false` default). Host mediates all I/O with canonical path containment (rejecting `..`, absolute escapes, and escaping symlinks), secret redaction (`[REDACTED]`), and structured patch proposals instead of direct source writes (routing proposals through `ADR-0009` T0–T3 and `ADR-0034` Core gates).
4. **Deterministic resource ceilings & crash containment:** Every invocation runs in a fresh isolated Wasmtime `Store` enforcing hard ceilings (`64 MiB` linear memory, `500M` fuel, `5s`/`2s` epoch wall-timeout, `10,000` host-broker calls, `16 MiB` output, `256` diagnostics, depth `64`). Traps terminate only the plugin invocation (`E0845`) without crashing the host.
5. **Explicit "sandboxing alone is insufficient" defense-in-depth:** Explicitly mitigates host-broker bugs, semantic poisoning via generated source output, compromised `.wasm` supply chain, host-call amplification/side channels, Wasmtime/OS CVEs, and confused-deputy privilege escalation (`PLUGIN_SECURITY.md §3.2`).
6. **Trust tiers, digest pinning, audit log, and fail-closed revocation:** Plugins require exact `sha256:` pinning in `nexa.lock` / `nexa.plugins.lock` and verified trust level (`trusted-first-party`, `signed-verified-publisher`, `explicit-user-approved-local`, else `untrusted-blocked`). Every load, permission check, limit hit, patch proposal, and revocation event appends to `.nexa/audit/plugins.jsonl` (`nexa.plugin.audit/v1`, `unsafe_code` forbidden, secrets redacted). Signed revocation lists (`nexa.plugin.revocation/v1`) and registry advisories fail closed (`PLG_REVOKED`) and tear down active instances mid-session.

## Alternatives Considered

- **Unrestricted native dynamic libraries (`dlopen` C/Rust plugins):** Rejected — complete loss of memory safety, credential theft, and host crashes (`SECURITY_MODEL.md` T4/T5).
- **Trust WebAssembly sandboxing alone without capability broker hardening, digest pinning, audit logs, or revocation:** Explicitly rejected — directly violates Master Prompt Phase 11 W9 warning and leaves supply-chain and broker vulnerabilities unaddressed.
- **Bundle Wasmtime directly into `nexa-sema` / `nexa-codegen` by default:** Rejected — violates Contract §6 modularity and bloats minimal compiler builds.

## Consequences

- **Positive:** Strong defense-in-depth isolation, auditable least privilege, crash containment, fail-closed revocation, minimal core compiler footprint.
- **Negative:** Introduces Wasmtime optional dependency provisioning decision (`OQ-PLG-01`) and optional Linux Landlock/seccomp layering (`OQ-PLG-02`).

## Revisit Criteria

- Phase 11G feasibility spike resolves Wasmtime vendoring / optional feature packaging (`OQ-PLG-01`) under dual-toolchain (`1.97.0` / `1.100.1`) offline constraints.
- Phase 12 independent security audit evaluates OS-level Landlock/seccomp-bpf layering on Tier 1 Linux (`OQ-PLG-02`).

## Phase 11G Addendum (2026-12-25): `OQ-PLG-01` Feasibility Spike & Optional Packaging Decision

Per the Revisit Criteria above and `docs/tooling/PLUGIN_SECURITY.md §10`, a formal primary-source feasibility, license, MSRV, and offline vendoring review of `bytecodealliance/wasmtime` (`v52.0.1`, `v40.0.0`, `v27.0.0`) was completed and recorded in `docs/release/WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`:

1. **Primary findings:** Latest `wasmtime v52.0.1` (2026-12-22, `Apache-2.0 WITH LLVM-exception`) requires Rust `1.98.0` (incompatible with Nexa's mandatory Rust `1.97.0` dual-toolchain gate). Even `wasmtime v27.0.0` (`MSRV 1.80.0`) spans 143 workspace dependency lines (~100+ external `crates.io` crates containing internal `unsafe` code). In this offline environment `crates.io` is unreachable and no `wasmtime` binary is installed.
2. **Packaging decision (`OQ-PLG-01` resolved for Phase 11G):** Wasmtime is **NOT** vendored into the default compiler workspace or `vendor/`. Plugin hosting is isolated in optional crate `compiler/nexa-plugin` (`#![forbid(unsafe_code)]`, zero external crates.io dependencies, non-default feature `wasmtime-backend = []`), wired optionally into `compiler/nexa` behind non-default feature `plugins = ["dep:nexa-plugin"]`, while `runtime/nexa-runtime-core` (`nxr-core`) and minimal `nexa-build` profiles take **zero dependency** on `nexa-plugin` or Wasmtime.
3. **Honest execution boundary (zero fabricated execution claims):** Requesting production Wasmtime / WASI 0.3 (`wasm32-wasip2` Component Model) execution fails closed with `E0846` (`PLG_ENGINE_UNAVAILABLE`) and reports `wasmtime_runtime_available: false`, `wasi03_component_execution: false`. `compiler/nexa-plugin` enforces and verifies the deny-by-default capability broker, resource ceilings, crash containment, digest/signature trust tiers, `nexa.plugin.audit/v1`, and fail-closed `nexa.plugin.revocation/v1` (with mid-session teardown) via a real bounded `#![forbid(unsafe_code)]` WebAssembly binary structural validator and isolated Reference Core Wasm sandbox (`ReferenceCoreWasmSandbox`). `adapters/wasm-plugin-host/adapter.toml` remains `verification = "designed"`.
4. **Preserved OPEN Questions:** `OQ-PLG-02` (OS-level Landlock / seccomp-bpf secondary sandboxing) and all other repository OPEN OQs remain explicitly **OPEN**.
