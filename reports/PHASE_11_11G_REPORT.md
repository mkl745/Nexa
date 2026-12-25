# Phase 11G (`11G-plugin`) Implementation & Verification Report

## 1. Status, Branch & Pre-Conditions

- **Work item:** Phase 11 — `11G-plugin` (Workstream 9: Plugin Security / Optional Plugin Host + Workstream 6: Local Registry Protocol Conformance Harness).
- **Repository / Branch:** `mkl745/Nexa` on `arena/74fa198f-nexa` (PR #46 `OPEN`, branched from `2e24431ef39651d2f42c7e2aa51943c7cecf9c02` of `main`).
- **Status:** **IN PROGRESS** — Baseline verified; Steps 1–4 (`11G-foundation`, `11G-broker-sandbox`, `11G-trust-audit-revocation`, `11G-cli-and-w6`) complete; Step 5 (`11G-docs-report`) pending.

## 2. Verified Baseline (Start of Phase 11G, commit `1b62d08` — Phase 11F HEAD)

- **Checkout / PR #46 State:** Clean working tree on `arena/74fa198f-nexa` at `1b62d08ceff958fb0fae761d716c1d6c1b7e2181` (`HEAD == origin/arena/74fa198f-nexa`), PR #46 `OPEN`.
- **Dual Rust Toolchains (PyPI wheels, pre-provisioned and verified):**
  - Rust `1.97.0` (`/tmp/arena-rust-197/prefix/bin`): `cargo test --offline --workspace --lib --tests` -> **`1,205 passed / 0 failed across 117 suites`** (exact match to `reports/PHASE_11_11F_REPORT.md`).
  - Rust `1.100.1` (`/tmp/rust-100-inst/rust/bin`, `RUSTFLAGS`/`RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd"`): `cargo test --offline --workspace` -> **`1,205 passed / 0 failed across 117 unit/integration suites` + `4 workspace doctests across 32 nexa* crates` = `1,209 passed / 0 failed across 149 suites`** (`70 doctests across 35 crates` incl. vendored `tinyvec` 63, `unicode_ident` 2, `unicode_normalization` 1; `1,275 passed / 0 failed across 152 suites` incl. vendored doctests) — exact match to `reports/PHASE_11_11F_REPORT.md`.
- **Frozen Core Crates:** `compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir` — 0-line diff vs `9dcc173`.

## 3. Normative Scope & ADR Allowlist

- **Normative docs read:** `docs/architecture/PHASE_11_PLAN.md` (`11G-plugin` row), `docs/tooling/PLUGIN_SECURITY.md`, `docs/tooling/REGISTRY_SECURITY.md`, `docs/tooling/PACKAGE_MANAGER.md`, `docs/specification/SECURITY_MODEL.md`, `docs/specification/COMPATIBILITY_STRATEGY.md`, `docs/decisions/ADR-0041`–`ADR-0046`, `reports/PHASE_11_11A_DESIGN_REPORT.md`, `reports/PHASE_11_11E_REPORT.md`, `reports/PHASE_11_11F_REPORT.md`.
- **Frozen-stage changes:** **NONE.** `compiler/nexa-parser`, `compiler/nexa-sema`, and `compiler/nexa-hir` remain completely untouched (0-line diff vs `9dcc173`). No freeze-lift ADR is required.
- **Non-Operation Boundary (`ADR-0044 §5`, `REGISTRY_SECURITY.md §13`):** No public Nexa registry service is created, deployed, or authorized. All W6 conformance testing operates strictly against local `file://` fixtures and ephemeral `127.0.0.1:0` loopback mock harnesses inside tests.

## 4. Incremental Steps & Commits

### Step 1 (`11G-foundation`) — `OQ-PLG-01` Review, `E0844`–`E0846`, `[[build_extensions]]`, and Optional `compiler/nexa-plugin` Manifest Foundation

- **Delivered:**
  - Formal `OQ-PLG-01` feasibility, license, MSRV, and offline vendoring review in `docs/release/WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md` (primary-source evidence from `bytecodealliance/wasmtime` `v52.0.1` MSRV `1.98.0`, `v40.0.0` MSRV `1.89.0`, `v27.0.0` MSRV `1.80.0` & 143 workspace dep lines, `Apache-2.0 WITH LLVM-exception`, offline `crates.io` unavailability, workspace `unsafe_code = "forbid"`, Contract §6 mandatory optionality) and dated Phase 11G Addendum to `docs/decisions/ADR-0046-plugin-sandboxing-capabilities-and-revocation.md`. `OQ-PLG-02` remains explicitly **OPEN**.
  - Added stable plugin diagnostic codes `E0844` (permission denied), `E0845` (resource limit / trap), and `E0846` (trust / signature / ABI / revoked / engine unavailable) to `compiler/nexa-build/src/codes.rs` and re-exported from `compiler/nexa-pkg/src/codes.rs`.
  - Added additive `[[build_extensions]]` manifest parsing & fail-closed validation (`E0846` on native `.so`/`.dll`/`.dylib`, `E0819` on path escape) in `compiler/nexa-build/src/manifest.rs` and fail-closed `E0846` guard on build in `compiler/nexa-build/src/pipeline.rs` (never silently skipping or executing native code); updated `docs/tooling/PROJECT_MANIFEST.md`.
  - Created optional crate `compiler/nexa-plugin` (`#![forbid(unsafe_code)]`, zero external crates.io dependencies, non-default `wasmtime-backend = []` feature; `runtime/nexa-runtime-core/Cargo.toml` completely untouched) implementing `codes.rs` (`PluginError` with `E0844`/`E0845`/`E0846` and `PLG_*` subcodes) and `manifest.rs` (`nexa.plugin.manifest/v1` strict JSON parser with depth <= 64 & duplicate-key rejection, canonical JSON serializer, ABI/WIT/SemVer compatibility, deny-by-default `PluginPermissions`, normative `PluginLimits`, build-extension class restrictions) + adversarial test suite `compiler/nexa-plugin/tests/manifest_security.rs`.
- **Verification (Rust `1.97.0` & Rust `1.100.1`):**
  - Rust `1.97.0`: `cargo fmt -p nexa-build -p nexa-pkg -p nexa-plugin -- --check` clean; `cargo clippy --offline -p nexa-build -p nexa-pkg -p nexa-plugin --all-targets -- -D warnings` (`0` warnings, `0` errors); `cargo test --offline -p nexa-build -p nexa-pkg -p nexa-plugin --lib --tests` -> **`68 passed / 0 failed`** (`nexa-build` `44/44` [+2 new], `nexa-pkg` `24/24` unchanged, `nexa-plugin` `6/6` `manifest_security`).
  - Rust `1.100.1`: `cargo test --offline -p nexa-build -p nexa-pkg -p nexa-plugin --doc` -> `2 passed / 0 failed` (`nexa_pkg` doctests; `nexa_build` 0, `nexa_plugin` 0).
  - Frozen-crate diff vs `9dcc173`: **0 lines** across `compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir`.
- **Commit:** `7923b0f`.

### Step 2 (`11G-broker-sandbox`) — Resource Limits, Deny-by-Default Capability Broker, Pure-Rust Wasm Validator & Reference Core Wasm Sandbox

- **Delivered:**
  - `compiler/nexa-plugin/src/limits.rs`: host-enforced deterministic ceilings (`InvocationBudget`, `LimitsObserved`) enforcing all seven normative limits (`max_memory_bytes`, `max_fuel`, `max_wall_ms` liveness deadline, `max_host_calls`, `max_output_bytes`, `max_diagnostics`, `max_payload_depth`) with fresh per-invocation state (`E0845`).
  - `compiler/nexa-plugin/src/broker.rs`: deny-by-default `CapabilityBroker` mediating `fs_read`, `fs_write`, `env_get`, `net_connect`, `clock_now`, `random_u32`, `emit_output`, `emit_diagnostic`, and `propose_patch`:
    - Canonical workspace-root containment rejecting `..`, NUL bytes, absolute escapes, and escaping file/parent symlinks (`PLG_PATH_ESCAPE` / `PLG_SYMLINK_ESCAPE`).
    - Unconditional secret file/env blocking & `[REDACTED]` scrubbing (`PLG_SECRET_BLOCKED`), direct `.nx`/`nexa.toml`/`nexa.lock`/`.nexa/` write prohibition, SLSA Build L3 unconditional network denial for build extensions + SSRF/loopback blocking (`PLG_NET_DENIED`), deterministic logical clock & seeded PRNG defaults, and `nexa.semantic_edit.op/v1` confused-deputy defense (blocks direct `apply: true`, `ADR-0009` T3 security-sensitive edits, and `ADR-0034` Core ownership/UI safety fences; never auto-applies).
    - Records structured, secret-redacted `BrokerAuditRecord` entries on every denial/allowance.
  - `compiler/nexa-plugin/src/wasm_validate.rs`: pure-Rust `#![forbid(unsafe_code)]` WebAssembly binary structural validator supporting Core Wasm 1.0 (`\0asm\x01\x00\x00\x00`) and Component Model v1 (`\0asm\x0d\x00\x01\x00`), rejecting shared linear memory (`ADR-0007`), forbidden `wasi:sockets/*` (`E0844` `PLG_NET_DENIED`), and forbidden `wasi:threads/*` / `preopens` (`E0846` `PLG_INVALID_WASM`); honest `WasmtimeWasi03Engine` refusal returning `E0846` `PLG_ENGINE_UNAVAILABLE` (zero fabricated WASI 0.3 execution); and bounded, isolated, fuel-metered, memory-capped, trap-safe `ReferenceCoreWasmSandbox` executing real Core Wasm 1.0 binaries through `CapabilityBroker`.
  - `compiler/nexa-plugin/tests/broker_and_sandbox_security.rs`: 6 adversarial integration test suites covering all boundaries.
- **Verification (Rust `1.97.0` & Rust `1.100.1`):**
  - Rust `1.97.0`: `cargo fmt -p nexa-plugin -- --check` clean; `cargo clippy --offline -p nexa-plugin --all-targets -- -D warnings` (`0` warnings, `0` errors); `cargo test --offline -p nexa-plugin --lib --tests` -> **`12 passed / 0 failed`** (`manifest_security` `6/6` + `broker_and_sandbox_security` `6/6`).
  - Rust `1.100.1`: `cargo test --offline -p nexa-plugin --doc` -> `0 failed`.
  - Frozen-crate diff vs `9dcc173`: **0 lines**.
- **Commit:** `a404e73`.

### Step 3 (`11G-trust-audit-revocation`) — 4-Tier Trust Policy, `nexa.lock` v2 Pinning, Audit JSONL & Fail-Closed Revocation / Advisory Blocking

- **Delivered:**
  - `compiler/nexa-plugin/src/trust.rs`: normative 4-tier trust model (`trusted-first-party`, `signed-verified-publisher`, `explicit-user-approved-local`, `untrusted-blocked`), detached HMAC-SHA256 publisher signature verification and constant-time digest comparison reusing `nexa_pkg::registry`, explicit local approval store pinned by Wasm SHA-256 + canonical manifest SHA-256 + permission subset, `nexa.lock` v2 digest pinning (`pin_plugin_in_lockfile` / `verify_plugin_lock_pin`), and mandatory optionality profile gate (`RuntimeProfile::CoreRuntimeProfile` unconditionally rejects with `E0846` `PLG_PLUGIN_DISABLED_IN_CORE`; default profile rejects with `E0846` `PLG_PLUGIN_DISABLED`).
  - `compiler/nexa-plugin/src/audit.rs`: canonical `nexa.plugin.audit/v1` event schema, append-only `.nexa/audit/plugins.jsonl` writer (`PluginAuditLog`) with automatic `[REDACTED]` secret scrubbing on all targets/details, and `summarize_plugin_audit_log` producing `nexa.plugin.audit.summary/v1`.
  - `compiler/nexa-plugin/src/host.rs`: signed monotonic-sequence `nexa.plugin.revocation/v1` parser/serializer with fail-closed rollback rejection (`E0846` `PLG_REVOCATION_ROLLBACK`), `nexa.registry.advisory/v1` integration hard-blocking `Critical`/`High` advisories with **NO `--allow-unsigned` bypass**, and `PluginSessionManager` enforcing every lifecycle gate + immediate mid-session teardown upon revocation/advisory updates and pre-invocation revocation re-checks.
  - `compiler/nexa-plugin/tests/trust_audit_revocation_security.rs`: 4 adversarial security test suites covering 4-tier trust/forgery/tamper/lockfile pinning, mandatory optionality, revocation rollback/no-bypass/mid-session teardown, and canonical secret-redacted audit logging + honest Wasmtime refusal.
- **Verification (Rust `1.97.0` & Rust `1.100.1`):**
  - Rust `1.97.0`: `cargo fmt -p nexa-plugin -- --check` clean; `cargo clippy --offline -p nexa-plugin --all-targets -- -D warnings` (`0` warnings, `0` errors); `cargo test --offline -p nexa-plugin --lib --tests` -> **`16 passed / 0 failed`** (`manifest_security` `6/6`, `broker_and_sandbox_security` `6/6`, `trust_audit_revocation_security` `4/4`).
  - Rust `1.100.1`: `cargo test --offline -p nexa-plugin --doc` -> `0 failed`.
  - Frozen-crate diff vs `9dcc173`: **0 lines**.
- **Commit:** `5514ae3`.

### Step 4 (`11G-cli-and-w6`) — Optional `nexa plugin` CLI, `nexa audit --plugins` Summary Wiring, and W6 Local Registry Protocol Conformance Harness

- **Delivered:**
  - `compiler/nexa-plugin/src/{audit,host,lib}.rs`: exposed `RevocationListV1::to_json()`, included `\"plugins_feature_enabled\":true` in `PluginAuditSummaryV1::to_json()`, and re-exported trust/revocation/audit APIs needed by the optional CLI surface.
  - `compiler/nexa/Cargo.toml` & `compiler/nexa/src/plugin_cli.rs`: added opt-in non-default `plugins = [\"dep:nexa-plugin\"]` feature in `compiler/nexa/Cargo.toml` (default `nexa` keeps zero `nexa-plugin` dependency; `runtime/nexa-runtime-core/Cargo.toml` remains completely untouched). Implemented `nexa plugin list|info|verify|trust|revoke [args] [--json]` wired into `compiler/nexa/src/main.rs` and `print_help()`:
    - Default build (without `--features plugins`): every `nexa plugin ...` subcommand fails closed deterministically with `E0846` (`PLG_PLUGIN_FEATURE_DISABLED`, exit `1`, canonical JSON diagnostic with `--json`).
    - `--features plugins` build: executes `list`, `info`, `verify` (fail-closed `PLG_UNTRUSTED_BLOCKED` unless signed/approved/explicit `--trust-plugin-sha256`, plus revocation check), `trust --approve-local`, and `revoke` (`nexa.plugin.revocation/v1` monotonic sequence), while honestly refusing Wasmtime WASI 0.3 execution with `E0846 PLG_ENGINE_UNAVAILABLE`.
  - `compiler/nexa/src/pkg_cli.rs`: wired `nexa audit --plugins --json` in all builds (default and `--features plugins`) to read `.nexa/audit/plugins.jsonl` via `nexa_plugin::summarize_plugin_audit_log` when `--features plugins` is enabled, and emit honest deterministic `nexa.plugin.audit.summary/v1` JSON in default builds (with `plugins_feature_enabled: false`, never fabricating events).
  - `compiler/nexa/tests/plugin_cli.rs`: integration tests verifying (1) default build fails closed with `E0846 PLG_PLUGIN_FEATURE_DISABLED` across all 5 `nexa plugin` subcommands + working `nexa audit --plugins --json`, and (2) `--features plugins` end-to-end `list`, `info`, `verify` (untrusted fail-closed & explicit digest trust), `trust --approve-local`, `revoke` (`E0846 PLG_REVOKED`), and `audit --plugins --json`.
  - `compiler/nexa-pkg/src/conformance.rs` & `compiler/nexa-pkg/src/lib.rs`: implemented W6 local registry protocol conformance harness (`check_package_name_grammar`, `LocalLoopbackMockRegistry` bound strictly to `127.0.0.1:0` loopback — never `0.0.0.0`, never public — `run_local_file_mirror_conformance`, `run_loopback_http_conformance`, and `run_full_registry_conformance_suite` covering rollback `E0840`, expiry `E0840`, tampered signature `E0840`, tampered archive SHA-256 `E0837` and extraction `E0838`, yanked `E0839`, and advisory blocking `E0843`).
  - `compiler/nexa-pkg/tests/registry_conformance.rs`: 4 W6 conformance integration tests verifying flat lowercase grammar (`OQ-REG-02` stays OPEN), local `file://` mirror & strictly `127.0.0.1:0` loopback HTTP/1.1 protocol conformance, rollback/expiry/signature/archive tamper rejection, and end-to-end yanked/advisory conformance suite.
  - Updated documentation in `docs/tooling/CLI.md`, `docs/tooling/PACKAGE_MANAGER.md`, `docs/tooling/REGISTRY_SECURITY.md`, `docs/tooling/PLUGIN_SECURITY.md`, and `docs/release/KNOWN_LIMITATIONS.md`.
- **Verification (Rust `1.97.0` & Rust `1.100.1`):**
  - Rust `1.97.0`:
    - `cargo fmt -p nexa-plugin -p nexa-pkg -p nexa -- --check`: clean.
    - `cargo clippy --offline -p nexa-pkg -p nexa-plugin -p nexa --all-targets -- -D warnings`: `0` warnings, `0` errors.
    - `cargo clippy --offline -p nexa --features plugins --all-targets -- -D warnings`: `0` warnings, `0` errors.
    - `cargo test --offline -p nexa-plugin --lib --tests`: **`16 passed / 0 failed`**.
    - `cargo test --offline -p nexa-pkg --lib --tests`: **`28 passed / 0 failed`** (unit `6/6`, `audit_and_query` `3/3`, `compat_and_migrate` `6/6`, `pubgrub_and_registry` `5/5`, `registry_conformance` `4/4`, `semver_spdx_cfg` `4/4`).
    - `cargo test --offline -p nexa --test plugin_cli`: **`1 passed / 0 failed`**.
    - `cargo test --offline -p nexa --features plugins --test plugin_cli`: **`2 passed / 0 failed`**.
  - Rust `1.100.1`:
    - `cargo test --offline -p nexa-plugin --doc`: `0 failed`.
    - `cargo test --offline -p nexa-pkg --test registry_conformance`: **`4 passed / 0 failed`**.
    - `cargo test --offline -p nexa --test plugin_cli`: **`1 passed / 0 failed`**.
    - `cargo test --offline -p nexa --features plugins --test plugin_cli`: **`2 passed / 0 failed`**.
  - Frozen-crate diff vs `9dcc173`: **0 lines**.
