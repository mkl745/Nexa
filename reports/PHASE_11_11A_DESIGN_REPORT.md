# PHASE 11 — 11A-design: Agent API, Semantic Editing, NACR, Package Manager, LSP/Debug/Profiler, Compatibility & Plugin Architecture (Design Report)

- **Phase:** 11 · **Sub-milestone:** `11A-design` (Architecture, Schemas & Sub-milestone Plan — Design-Only Session)
- **Workstreams Covered:** W1, W2, W3, W4, W5, W6, W7, W8, W9 (Master Prompt PHASE 11)
- **Branch:** `arena/74fa198f-nexa` (branched from `main` commit `2e24431ef39651d2f42c7e2aa51943c7cecf9c02`, Merge PR #45)
- **Date:** 2026-12-24
- **Status (Contract §15 vocabulary):** **`PASSED`** (Design-only session — zero implementation produced or claimed)

Status vocabulary: `PASSED` / `PASSED_WITH_DOCUMENTED_LIMITATIONS` / `INCOMPLETE` / `BLOCKED`. Per Contract §2/§3 and Phase 11 `11A-design` rules, this session is strictly design-only; no Rust compiler, runtime, tooling, or Studio code was modified or added.

---

## 1. Executive Summary

Phase 11 (`11A-design`) delivers the complete normative architecture, versioned wire/data schemas, security boundaries, compatibility/migration contracts, architecture decision records, and dependency-ordered implementation plan (`11A` through `11H`) required before any Phase 11 production Rust implementation begins.

All nine Phase 11 workstreams from `docs/NEXA_MASTER_PROMPTS.md` are now normatively specified and cross-referenced against the actual audited codebase at `2e24431ef39651d2f42c7e2aa51943c7cecf9c02`:
- **W1 & W2 (Agent API & Context-Efficient Operations):** Specified in `docs/tooling/AGENT_API.md` and `ADR-0041` — stdio JSON-RPC 2.0 (`nexa agent serve`), versioned `nexa.agent.{envelope,error}/v1` + 12 query/patch schemas, explicit UTF-8 byte spans, bounded context budgets with deterministic truncation cursors, anti-dumping defaults, strict secret redaction, and read-only default.
- **W3 (Semantic Editing):** Specified in `docs/tooling/SEMANTIC_EDITING.md` and `ADR-0042` — 7 structured AST/symbol edit operations in new crate `compiler/nexa-edit` using a `LosslessSourceIndex` token-trivia overlay over public `nexa-lexer`/`nexa-parser`/`nexa-source`/`nexa-sema` APIs (keeping frozen parser/sema/HIR untouched), minimal localized byte-diff patches preserving 100% of unrelated comments and formatting (explicitly mitigating the audited comment-loss gap in `nexa-format::format_program`), pre-image SHA-256 + comment-conservation verification, atomic rollback, Compact/Pro fidelity, and strict ADR-0034 Core write-gate enforcement (`AGT_CORE_WRITE_GATED`).
- **W4 (NACR Recovery Stages A–E):** Specified in `docs/compiler/RECOVERY_ENGINE.md` and `ADR-0043` — closed 4-state build model (`COMPLETE`, `DEGRADED`, `PREVIEW_ONLY`, `FAILED`) with `release_eligible: (state == Complete)` and `.nexa/partial/` CAS isolation, default-off `--repair=off`, deterministic `T1` syntax opt-in (`--repair=syntax`), advisory-only `T2` semantic suggestions (`--repair=suggest`), hard-blocked `T3` security/ownership edits, atomic `.nexa/agent-tx/` + `nexa.nacr.audit/v1` SHA-256-verified rollback.
- **W5 & W6 (Package Manager & Registry Trust Model):** Specified in `docs/tooling/PACKAGE_MANAGER.md`, `docs/tooling/REGISTRY_SECURITY.md`, and `ADR-0044` (extending `ADR-0015`) — PubGrub CDCL with mandatory MPL-2.0 license review gate (`OQ-PKG-01`), `nexa.lock` v2 (backward-compatible v1 reader), `.nxpkg` SHA-256/tar-slip/bomb defenses, local path/git/`[patch]`/`nexa vendor`, additive & weak features, platform `cfg` dependencies, SPDX/advisory audit, and design-only registry trust model (`nexa-index/v1` ownership, immutability, Sigstore/Ed25519 rollback/freeze defense, yank/deprecation, `nexa.registry.advisory/v1`, explicit no-public-registry boundary).
- **W7 (LSP, Debugger & Profiler Staging):** Specified in `docs/tooling/LSP_DEBUGGER_PROFILER.md` and `ADR-0045` — honest capability matrix, stdio LSP 3.17/3.18 stages L1–L3 (with `documentFormattingProvider: false` until comment-preserving formatting lands), honest debug boundary explicitly separating C11 `#line` + host `-g` from Nexa DAP/DWARF (`nexa.debug.map/v1`, `nexa debug --status`, DAP Stage D2 deferred), and honest profiler staging (`nexa.profile.build/v1` + host-probed `perf` wrapper failing cleanly with `E0847` rather than fabricating profiles).
- **W8 (Compatibility & Migration):** Specified in `docs/specification/COMPATIBILITY_STRATEGY.md` (§6–§9) — `nexa compat check`, `nexa.compat.manifest/v1`, adapter compatibility matrix + `nexa.compat.registry/v1`, disjoint `W0801`–`W0803`/`I0801`/`E0848` codes, and deterministic reversible `T1` migration (`nexa migrate`).
- **W9 (Plugin Security & Sandboxing):** Specified in `docs/tooling/PLUGIN_SECURITY.md` and `ADR-0046` — Wasm Component Model (`wasm32-wasip2` / WASI 0.3 via Wasmtime) optional isolated host crate (`compiler/nexa-plugin`), deny-by-default capability broker, deterministic resource ceilings, explicit 6-risk threat model beyond sandboxing, trust tiers + SHA-256 pinning, `nexa.plugin.audit/v1`, and fail-closed `nexa.plugin.revocation/v1`.
- **Master Architecture & Plan:** Specified in `docs/architecture/PHASE_11_PLAN.md` with strict dependency-ordered milestones `11A-design` → `11B-agent-ro` → `11C-nacr` → `11D-edit` (ADR-0034 gated) → `11E-pkg` (parallel track) → `11F-lsp-dbg` → `11G-plugin` → `11H-closure`.

All baseline verification gates matched **exactly** on both workspace toolchains (`1.97.0`: **1,067 passed / 0 failed / 0 ignored** across 87 targets; `1.100.1` incl. doctests: **1,135 passed / 0 failed / 0 ignored** across 117 targets incl. 30 Doc-tests targets; `cargo clippy -D warnings` PASS; scoped `cargo fmt --check` across 25 non-vendor/non-frozen crates PASS).

---

## 2. Phase Status

| Criterion (Contract §15 / Phase 11 `11A-design`) | Status | Notes |
|---|---|---|
| Baseline verification gates (`1.97.0` + `1.100.1` + clippy + scoped fmt) | **PASSED** | Exact match on both toolchains; zero regressions |
| All 9 Phase 11 workstreams normatively specified (W1–W9) | **PASSED** | 8 new normative design docs + 2 updated specs |
| Significant architectural decisions recorded in ADRs | **PASSED** | `ADR-0041` through `ADR-0046` + `docs/decisions/README.md` updated |
| Sub-milestone dependency plan & handoff to `11B-agent-ro` | **PASSED** | `docs/architecture/PHASE_11_PLAN.md` |
| Zero `.rs` edits; frozen `nexa-parser`/`nexa-sema`/`nexa-hir` untouched | **PASSED** | Verified via `git status` & `git diff` |
| Zero existing OPEN OQs silently resolved | **PASSED** | All preserved OPEN OQs recorded verbatim; new OQs logged OPEN |
| Zero public registry / no Phase 12 / no unauthorized code execution | **PASSED** | Explicit design-only boundary honored |

**Overall `11A-design` Verdict:** **`PASSED`**

---

## 3. Repository Baseline

### 3.1 Git & Remote State (Pre-Work Check)

- **Repository root:** `/home/user/Nexa`
- **Active branch:** `arena/74fa198f-nexa` (status: `active`)
- **Base commit (`main` HEAD):** `2e24431ef39651d2f42c7e2aa51943c7cecf9c02` (`Merge pull request #45 from mkl745/arena/54a23819-nexa`)
- **Working tree before this session:** completely clean (`nothing to commit, working tree clean`).
- **Remote branch & requested reference check:**
  - Confirmed `origin/arena/54a23819-nexa` (`78abe61`) is already merged into `main` via PR #45 (empty diff between `origin/arena/54a23819-nexa` and `main`).
  - Explicitly checked requested reference commit `00e8e07`: absent locally (`git rev-parse --verify 00e8e07` failed) and absent on GitHub (`gh api repos/mkl745/Nexa/commits/00e8e07` returned HTTP `422 Unprocessable Entity — No commit found for SHA: 00e8e07`). Documented honestly; baseline anchored to current `main` HEAD `2e24431ef39651d2f42c7e2aa51943c7cecf9c02`.

### 3.2 Codebase Audit Ground Truth (Read-First Compliance)

All relevant repository specifications, architecture docs, ADRs, adapter manifests, compiler/build/preview/tooling Rust sources, and Phase 09/10 reports were audited prior to drafting. Key verified facts directly shaping Phase 11 design:
1. **Workspace structure:** 32 Rust crates in `Cargo.toml` (`edition = "2024"`, `rust-version = "1.97"`, pinned `rust-toolchain.toml = 1.100.1`, `unsafe_code = "forbid"` workspace lint; `vendor/` contains `tinyvec`, `unicode-ident`, `unicode-normalization`, `text-shaper`).
2. **Frozen front-end:** `compiler/nexa-parser`, `compiler/nexa-sema`, and `compiler/nexa-hir` are frozen (`ADR-0030`, `ADR-0034`).
3. **Comment-loss gap in `nexa-format`:** `nexa-token` (`Token.leading`) and `nexa-lexer` retain `Trivia::{Whitespace, LineComment, BlockComment}` with byte spans, but `nexa-ast` stores no comments and `nexa-format::format_program` prints purely from the AST, discarding comments. Phase 11 W3 and W7 designs explicitly prevent whole-file AST reprinting from discarding comments.
4. **Build & package manager (`nexa-build`):** Currently path-only (`E0825` for registry dependencies), `nexa.lock` `version = 1`, no Stage C/D partial build isolation.
5. **Debug / profiler ground truth:** `nexa-codegen-c/src/emit.rs:978` emits `#line` directives and `nexa-codegen/src/linker.rs:288` passes `-g` to host `cc` in Debug profile (C11 line mapping only — NO Nexa DAP server, NO native Nexa DWARF variable inspection, NO integrated runtime profiler).
6. **Adapters (`adapters/*/adapter.toml`):** 7 directories (`c-abi` verified; `python-embedded` experimental; `android-jni`, `kotlin-jvm`, `flutter`, `react-native`, `wasm-plugin-host` designed).
7. **Diagnostic codes:** `E0800`–`E0899` (`E0802`–`E0832` currently used), `A0001`–`A0005` agent diagnostics in `nexa-diag`, `E0920`/`E0921` Core/State codes.

---

## 4. Objectives and Acceptance Criteria

Phase 11 `11A-design` acceptance criteria and verification status:

| Acceptance Criterion | Verification |
|---|---|
| Agent operations structured and versioned (W1, W2) | `docs/tooling/AGENT_API.md`, `ADR-0041` — 12 interfaces + 7 context-efficient ops under `nexa.agent.*/v1` |
| Semantic editing preserves comments, formatting, and source mappings (W3) | `docs/tooling/SEMANTIC_EDITING.md`, `ADR-0042` — `LosslessSourceIndex` token-trivia overlay + minimal localized `BytePatchSet` |
| NACR stages A–E, closed partial build states, reversible audit/rollback (W4) | `docs/compiler/RECOVERY_ENGINE.md`, `ADR-0043` — `Complete`/`Degraded`/`PreviewOnly`/`Failed`, `release_eligible` guard, `nexa.nacr.audit/v1` |
| Package manager + registry trust model without creating a public service (W5, W6) | `docs/tooling/PACKAGE_MANAGER.md`, `docs/tooling/REGISTRY_SECURITY.md`, `ADR-0044` |
| Staged LSP/debugger/profiler with no fake debugger claims (W7) | `docs/tooling/LSP_DEBUGGER_PROFILER.md`, `ADR-0045` — honest capability matrix, `dap_server: false`, `E0847` |
| Compatibility policy + adapter registry + reversible migration (W8) | `docs/specification/COMPATIBILITY_STRATEGY.md` §6–§9 — `nexa.compat.{manifest,registry}/v1`, `W0801`–`W0803`, T1 `nexa migrate` |
| Plugin sandboxing, capabilities, limits, trust, audit, revocation (W9) | `docs/tooling/PLUGIN_SECURITY.md`, `ADR-0046` — Wasm Component Model optional host, 6 residual risks beyond sandboxing |
| Significant decisions recorded in ADRs | `ADR-0041`..`ADR-0046` + `docs/decisions/README.md` updated |
| Dependency-ordered implementation sub-milestones & handoff | `docs/architecture/PHASE_11_PLAN.md` (`11A`–`11H`) |

---

## 5. Work Completed

All Phase 11 design deliverables were completed in structured batches (**18 files total created/updated**: 15 newly created + 3 existing documents updated):

| # | Path | Action | Scope |
|---|---|---|---|
| 1 | `docs/tooling/AGENT_API.md` | Created | W1 (12 interfaces) + W2 (7 context-efficient ops), stdio JSON-RPC 2.0, `nexa.agent.*/v1` schemas, budgets, redaction, `OQ-AGT-01..03` |
| 2 | `docs/tooling/SEMANTIC_EDITING.md` | Created | W3 (7 semantic edit ops), `LosslessSourceIndex`, comment-preserving region formatting, ADR-0034 Core write gates, `OQ-EDT-01..02` |
| 3 | `docs/compiler/RECOVERY_ENGINE.md` | Created | W4 (NACR Stages A–E), 4-state build model (`Complete`/`Degraded`/`PreviewOnly`/`Failed`), `.nexa/agent-tx/` + `nexa.nacr.audit/v1` rollback, `OQ-REC-01..02` |
| 4 | `docs/tooling/PACKAGE_MANAGER.md` | Created | W5 PubGrub CDCL + `OQ-PKG-01` license gate, `nexa.lock` v2, integrity/tar-slip defenses, features/`cfg`/SPDX/audit, `E0833`–`E0843`, `OQ-PKG-02` |
| 5 | `docs/tooling/REGISTRY_SECURITY.md` | Created | W6 design-only registry trust model, `nexa-index/v1` schemas, ownership/immutability/signatures/rollback/yank/advisories, `OQ-REG-01..02` |
| 6 | `docs/tooling/LSP_DEBUGGER_PROFILER.md` | Created | W7 honest capability matrix, stdio LSP 3.17/3.18 L1–L3, honest debug D0–D1 (`nexa.debug.map/v1`, D2 deferred), profiler P1 (`E0847`, P2 deferred), `OQ-LSP-01..02` |
| 7 | `docs/tooling/PLUGIN_SECURITY.md` | Created | W9 Wasm Component Model/WASI 0.3 optional host, capability broker, 6 residual risks beyond sandboxing, limits, trust, audit, revocation, `E0844`–`E0846`, `OQ-PLG-01..02` |
| 8 | `docs/specification/COMPATIBILITY_STRATEGY.md` | Updated | W8 normative §6–§9: `nexa compat check`, `nexa.compat.{manifest,registry}/v1`, adapter matrix, `W0801`–`W0803`/`I0801`/`E0848`, reversible T1 `nexa migrate`, `OQ-CMP-01..02` |
| 9 | `docs/specification/ROADMAP.md` | Updated | Additive Phase 10/10.5 status + Phase 11A-design progress note (existing Phase 11 roadmap preserved) |
| 10 | `docs/architecture/PHASE_11_PLAN.md` | Created | Master Phase 11 architecture, schema/code index, dependency DAG, `11A`–`11H` milestone plan, exit gates & handoffs |
| 11–16 | `docs/decisions/ADR-0041-*.md` .. `ADR-0046-*.md` | Created (6 files) | Formal ADRs for Agent API/budgets, Semantic Editing/comment preservation, NACR/partial builds, Lockfile v2/Registry trust, LSP/Debug/Profiler honesty, Plugin sandboxing/revocation |
| 17 | `docs/decisions/README.md` | Updated | Complete ADR index updated from `ADR-0001`..`ADR-0033` through `ADR-0046` |
| 18 | `reports/PHASE_11_11A_DESIGN_REPORT.md` | Created | This 21-section Phase 11A-design report |

---

## 6. Architecture and Design Decisions

### 6.1 Decision Ledger

| ID | Decision Summary | Normative Location |
|---|---|---|
| **D-11A-01** | Stdio-only JSON-RPC 2.0 transport (`nexa agent serve`, zero TCP bind); versioned `nexa.agent.*/v1` envelopes with UTF-8 byte spans and bounded caller-controllable context budgets (`256 KiB` default, `4 MiB` hard cap) + deterministic truncation cursors | `ADR-0041`, `docs/tooling/AGENT_API.md` |
| **D-11A-02** | Lossless token-trivia overlay (`LosslessSourceIndex`) in new `compiler/nexa-edit` without editing frozen `nexa-parser`/`nexa-sema`/`nexa-hir`; localized minimal `BytePatchSet`s preserving 100% of unrelated comments and formatting; prohibit whole-file `nexa_format::format_program` when comments exist | `ADR-0042`, `docs/tooling/SEMANTIC_EDITING.md` |
| **D-11A-03** | Enforce `ADR-0034` Core ownership sequencing gate on mutating semantic editing (`AGT_CORE_WRITE_GATED`) and T0–T3 repair tiers; hard-block `T3` (auth/crypto/payments/persistence/concurrency/`unsafe`/FFI/NIDL ABI) | `ADR-0041`, `ADR-0042`, `docs/tooling/SEMANTIC_EDITING.md` |
| **D-11A-04** | Closed 4-state NACR build model (`Complete`, `Degraded`, `PreviewOnly`, `Failed`) with `release_eligible: (state == Complete)` and `.nexa/partial/` CAS isolation; `--repair=off` default; `.nexa/agent-tx/` + `nexa.nacr.audit/v1` SHA-256-verified rollback | `ADR-0043`, `docs/compiler/RECOVERY_ENGINE.md` |
| **D-11A-05** | Extend `ADR-0015`: `nexa.lock` v2 (backward-compatible v1 reader), `.nxpkg` SHA-256 + tar-slip + bomb defenses, mandatory `OQ-PKG-01` MPL-2.0 review gate before adding `pubgrub`, design-only registry trust model (`nexa-index/v1`), explicit no-public-registry boundary | `ADR-0044`, `docs/tooling/PACKAGE_MANAGER.md`, `docs/tooling/REGISTRY_SECURITY.md` |
| **D-11A-06** | Honest LSP/Debug/Profiler staging: stdio LSP 3.17/3.18 L1–L3 (`documentFormattingProvider: false` until comment-preserving formatter lands); explicitly separate C11 `#line`+`-g` from Nexa DAP/DWARF (`nexa debug --status` reports `dap_server: false`); honest build timing + host-probed `perf` (`E0847`) with zero fabricated output | `ADR-0045`, `docs/tooling/LSP_DEBUGGER_PROFILER.md` |
| **D-11A-07** | Compatibility contract (`nexa compat check`, `nexa.compat.{manifest,registry}/v1`, `W0801`–`W0803`/`I0801`/`E0848`) and deterministic reversible `T1` migration (`nexa migrate`) | `docs/specification/COMPATIBILITY_STRATEGY.md` §6–§9 |
| **D-11A-08** | Optional Wasm Component Model (`wasm32-wasip2` / WASI 0.3 via Wasmtime) plugin host (`compiler/nexa-plugin`), deny-by-default capability broker, 6 explicit residual risks beyond sandboxing, SHA-256 pinning, `nexa.plugin.audit/v1`, fail-closed `nexa.plugin.revocation/v1` | `ADR-0046`, `docs/tooling/PLUGIN_SECURITY.md` |
| **D-11A-09** | Strict disjoint error-code allocation in `E0833`–`E0849` (`E0833`–`E0843` pkg, `E0844`–`E0846` plugin, `E0847` profiler, `E0848` registry/compat protocol, `E0849` reserved) and `W0801`–`W0803`/`I0801` | `PACKAGE_MANAGER.md`, `PLUGIN_SECURITY.md`, `LSP_DEBUGGER_PROFILER.md`, `COMPATIBILITY_STRATEGY.md` |

### 6.2 Versioned Schema Registry Introduced in Phase 11A-Design

- **Agent API:** `nexa.agent.{envelope,error,capabilities,project,outline,symbols,source_range,symbol_inspect,type_inspect,deps,dep_slice,diagnostics,diagnostic_summary,check_build,symbols_changed,symbol_summary,api_signatures,compat,preview,test,patch}/v1`
- **Semantic Editing:** `nexa.semantic_edit.{op,plan}/v1`
- **NACR:** `nexa.nacr.{build_state,audit}/v1`
- **Package & Registry:** `nexa.audit.{licenses,report}/v1`, `nexa.registry.{config,entry,root,advisory}/v1`, `nexa.lock` `version = 2`
- **LSP / Debug / Profiler:** `nexa.debug.map/v1`, `nexa.profile.{build,heap,ui}/v1`
- **Compatibility:** `nexa.compat.{manifest,registry}/v1`
- **Plugins:** `nexa.plugin.{manifest,abi,audit,revocation}/v1`

---

## 7. Repository Changes

- **Modified existing tracked files (3):**
  - `docs/decisions/README.md` (added index rows for `ADR-0034`..`ADR-0046`, preserving pre-existing dual `ADR-0035` filenames untouched)
  - `docs/specification/COMPATIBILITY_STRATEGY.md` (updated header + appended §6–§9 W8 normative specifications)
  - `docs/specification/ROADMAP.md` (additive Phase 10/10.5 status + Phase 11A-design progress note)
- **Created new files (15):**
  - `docs/tooling/AGENT_API.md`
  - `docs/tooling/SEMANTIC_EDITING.md`
  - `docs/compiler/RECOVERY_ENGINE.md`
  - `docs/tooling/PACKAGE_MANAGER.md`
  - `docs/tooling/REGISTRY_SECURITY.md`
  - `docs/tooling/LSP_DEBUGGER_PROFILER.md`
  - `docs/tooling/PLUGIN_SECURITY.md`
  - `docs/architecture/PHASE_11_PLAN.md`
  - `docs/decisions/ADR-0041-agent-api-protocol-and-context-budgets.md`
  - `docs/decisions/ADR-0042-semantic-editing-and-source-preservation.md`
  - `docs/decisions/ADR-0043-nacr-stages-partial-builds-and-repair-audit.md`
  - `docs/decisions/ADR-0044-package-lockfile-v2-and-registry-trust-model.md`
  - `docs/decisions/ADR-0045-lsp-dap-profiler-honest-capability-staging.md`
  - `docs/decisions/ADR-0046-plugin-sandboxing-capabilities-and-revocation.md`
  - `reports/PHASE_11_11A_DESIGN_REPORT.md`
- **Rust source files modified:** **0** (strictly design-only).

---

## 8. Build and Execution Results

Baseline verification commands executed prior to design authoring (strictly read-only against tracked `.rs` sources; no `.rs` file was edited afterward):

| Toolchain | Command | Result | Duration |
|---|---|---|---|
| Rust `1.97.0` (`2d8144b78 2026-07-07`, MSRV) | `cargo clippy --offline --locked --workspace --all-targets -- -D warnings` | **PASS** (exit 0, 0 warnings) | 23.13s |
| Scoped `cargo fmt --check` | `cargo fmt --check -p <25 non-vendor, non-frozen packages>` | **PASS** (exit 0) | <2s |
| Rust `1.97.0` (MSRV) | `cargo test --offline --locked --workspace --lib --tests --no-fail-fast` | **PASS** (exit 0) | 184s |
| Rust `1.100.1` (`20ddd0171 2026-11-25`, authoritative, incl. `rustdoc 1.100.1`) | `RUSTFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd" RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd" cargo test --offline --locked --workspace --no-fail-fast` | **PASS** (exit 0) | ~208s |

---

## 9. Test Results

Exact baseline test counts verified on clean `2e24431ef39651d2f42c7e2aa51943c7cecf9c02`:

| Toolchain | Scope | Suites (`test result:`) | Passed | Failed | Ignored | Doctests |
|---|---|---:|---:|---:|---:|---|
| Rust `1.97.0` | `--workspace --lib --tests` | 87 | **1,067** | **0** | **0** | Not run (`--lib --tests`) |
| Rust `1.100.1` | `--workspace` (lib + tests + doctests) | 117 (incl. 30 `Doc-tests`) | **1,135** | **0** | **0** | 30 Doc-tests targets, 0 failures |

**Note on `cargo fmt --all -- --check`:** Whole-repository `cargo fmt --all -- --check` fails on pre-existing diffs in vendored (`vendor/*`) and frozen (`nexa-parser`/`nexa-sema`/`nexa-hir`) crates outside Phase 11A scope; scoped `cargo fmt --check` across all 25 non-vendor, non-frozen workspace packages exited `0`.

---

## 10. GitHub Actions and CI

No `.github/workflows/*` files were modified in this design-only session. Per `ADR-0017`, CI runs both Rust `1.97.0` (MSRV) and Rust `1.100.1` (authoritative) under `--offline --locked` with vendored crates. All baseline gates passed locally in this sandboxed environment. Note: no GitHub Actions run is triggered by local workspace verification; PR opened from `arena/74fa198f-nexa` will trigger standard repository CI checks.

---

## 11. Performance Results

No runtime benchmarks were executed or altered (design-only session). Quantitative performance/latency budgets for future implementation are defined normatively in:
- `docs/tooling/AGENT_API.md` §5 (default `256 KiB` response budget, `4 MiB` hard ceiling, `1 MiB` max JSON-RPC request, bounded AST/dependency depth `64`).
- `docs/tooling/PLUGIN_SECURITY.md` §4 (initial deterministic Wasmtime limits: `64 MiB` linear memory, `500M` fuel, `5s`/`2s` epoch timeout, `10,000` host-broker calls, `16 MiB` output).
- `docs/tooling/LSP_DEBUGGER_PROFILER.md` §5–§6 (explicit separation of deterministic logical counts vs host wall-clock metrics; no timing claims in simulated preview modes per `ADR-0031`).

---

## 12. Security Findings

Security architecture and threat-model audits incorporated into the Phase 11 designs include:
1. **Unauthenticated network listeners (`SECURITY_MODEL.md §4`):** Agent API (`ADR-0041`) and LSP (`ADR-0045`) are strictly `stdio`-only; zero TCP binds; Studio stays `127.0.0.1`-only with strict CSP.
2. **Path traversal, symlink escapes & secret leakage (T1/T6/T7/T12):** Agent API, Semantic Editing, NACR rollback, Package Manager archive extraction (`E0838`), and Plugin FS broker (`E0844`) all mandate canonical path containment, secret-file redaction (`[REDACTED]`), `Secret<T>` redaction, and strict input size/depth limits.
3. **Supply chain & archive tampering (T2/T4):** Package Manager (`ADR-0044`) and Plugin Security (`ADR-0046`) require mandatory SHA-256 verification, immutable versions, Sigstore/Ed25519 rollback/freeze defense, explicit git commit `rev` pinning, zero install-time code execution, and fail-closed signed revocation (`nexa.plugin.revocation/v1`).
4. **Explicit "sandboxing alone is insufficient" (W9):** `PLUGIN_SECURITY.md §3.2` explicitly documents 6 residual risks not eliminated by Wasmtime alone (host-broker bugs, semantic poisoning via generated code, compromised `.wasm` supply chain, host-call amplification/side channels, Wasmtime/OS CVEs, confused-deputy privilege escalation) and pairs each with concrete controls.
5. **Untrusted autonomous edits (T10):** All mutating agent/editor/plugin changes route through explicit T0–T3 policy (`ADR-0009`), pre-image SHA-256 verification, and `ADR-0034` Core write gates.

---

## 13. Issues Found and Root Causes

Read-first codebase inspection surfaced five important factual constraints that directly shaped Phase 11 designs (none were defects introduced by this session; all were existing codebase realities):
1. **Commit `00e8e07` absent on local and GitHub remotes:** Confirmed absent (`git rev-parse --verify` failed; GitHub API returned HTTP 422). Root cause: requested reference commit does not exist in `mkl745/Nexa`; `main` is at `2e24431ef39651d2f42c7e2aa51943c7cecf9c02` (which already includes PR #45 from `arena/54a23819-nexa`).
2. **`nexa-format::format_program` drops all comments:** `nexa-token`/`nexa-lexer` retain comment trivia, but `nexa-ast` omits comments and `nexa-format` prints purely from the AST. Root cause: Phase 04 formatter predates lossless CST. Addressed in design by building `LosslessSourceIndex` + minimal localized `BytePatchSet`s in `compiler/nexa-edit` and advertising `documentFormattingProvider: false` in LSP until comment-preserving formatting lands (`OQ-EDT-01`).
3. **No native Nexa debugger or integrated profiler exists:** C11 emits `#line` + `-g` only. Root cause: C11-first backend (`ADR-0003`) without LLVM/DWARF backend yet. Addressed honestly in `LSP_DEBUGGER_PROFILER.md` and `ADR-0045`.
4. **Pre-existing dual `ADR-0035` numbering in `docs/decisions/`:** Both `ADR-0035-core-owned-event-transfer.md` and `ADR-0035-native-pixel-renderer-workstream.md` exist in the repository. Recorded transparently in `docs/decisions/README.md` without renaming historical ADRs.
5. **Whole-repo `cargo fmt --all -- --check` fails on pre-existing vendor/frozen files:** Scoped `cargo fmt --check` across 25 non-vendor/non-frozen packages passes cleanly.

---

## 14. Issues Fixed

During Phase 11A design authoring and cross-document consistency review:
- **Disjoint diagnostic code alignment (`E0844`–`E0849`):** Caught and removed an editorial drafting note in `docs/tooling/PLUGIN_SECURITY.md:246` and verified strict disjointness across all Phase 11 docs: `E0833`–`E0843` (package manager), `E0844`–`E0846` (plugin security), `E0847` (native profiler unavailable), `E0848` (registry/compat protocol boundary, cross-referenced between `REGISTRY_SECURITY.md` and `COMPATIBILITY_STRATEGY.md`), `E0849` (reserved), plus `W0801`–`W0803`/`I0801` (compat warnings/info).
- **Cross-reference consistency:** Verified all `nexa.*/v1` schema identifiers, `OQ-*` IDs, and ADR references align across all 18 updated/created documents.

---

## 15. Unresolved and Deferred Issues

### 15.1 Preserved Existing OPEN Questions (ZERO Resolved in `11A-design`)

- **`OQ-UI-22`** (inspector transport & cross-process authorization) — preserved OPEN in `AGENT_API.md`, `LSP_DEBUGGER_PROFILER.md`, `PHASE_11_PLAN.md`. (Session-local read-only inspection remains usable; cross-process inspector transport/authorization stays blocked.)
- **`OQ-UI-23`** (fixture encoding for arbitrary types & per-instance selector) — preserved OPEN; v1 scope stays JSON-compatible scalar/enum/record.
- **`OQ-UI-21`** (`ui::run` contract) and **`OQ-UI-16`** (erased closures native ABI) — preserved OPEN.
- **`OQ-PRV-01`, `OQ-PRV-02`, `OQ-PRV-03`, `OQ-PRV-04`** — preserved OPEN (`OQ-PRV-02` explicitly blocks preview state mutation in Agent API / LSP / Studio).
- **`OQ-4`** (package resolver / mirror policy details beyond `ADR-0015`) — preserved OPEN alongside new `OQ-PKG-01`/`OQ-PKG-02`.
- Unrelated existing UI/Lay/Rnd/Txt/Gfx/A11Y OPEN OQs (`OQ-LAY-06`, `OQ-RND-04`, `OQ-TXT-01`, `OQ-GFX-02`, etc.) — untouched.

### 15.2 Newly Surfaced OPEN Questions from Phase 11A-Design

| ID | Exact Open Question | Normative Doc |
|---|---|---|
| `OQ-AGT-01` | Whether/when to add a user-private `0600` Unix socket warm-query daemon alongside stdio `nexa agent serve` | `docs/tooling/AGENT_API.md` |
| `OQ-AGT-02` | Default secret-file redaction policy extensibility (project-level `.nexa/agent-policy.toml` custom secret globs) | `docs/tooling/AGENT_API.md` |
| `OQ-AGT-03` | Long-lived server notification (`$/progress` vs custom `nexa/agent/progress`) for long `check/build` calls | `docs/tooling/AGENT_API.md` |
| `OQ-EDT-01` | Timing and freeze-lift ADR for comment-preserving `nexa-format` / green-tree CST | `docs/tooling/SEMANTIC_EDITING.md` |
| `OQ-EDT-02` | Scope of ownership-aware `extract_function` and `change_type` allowed once `ADR-0034` Core debt steps 1–4 close | `docs/tooling/SEMANTIC_EDITING.md` |
| `OQ-REC-01` | `.nexa/agent-tx/` snapshot retention/GC policy and allowlist expansion for `--repair=syntax` | `docs/compiler/RECOVERY_ENGINE.md` |
| `OQ-REC-02` | Intra-package partial `SemanticModel` failure isolation (requires future `nexa-sema` freeze-lift ADR) | `docs/compiler/RECOVERY_ENGINE.md` |
| `OQ-PKG-01` | MPL-2.0 transitive license review decision: adopt vendored `pubgrub` crate vs clean-room CDCL PubGrub solver in `compiler/nexa-pkg` (mandatory gate before 11E implementation) | `docs/tooling/PACKAGE_MANAGER.md`, `ADR-0044` |
| `OQ-PKG-02` | Lockfile policy for inactive optional dependencies (universal lock vs active-closure lock) | `docs/tooling/PACKAGE_MANAGER.md` |
| `OQ-REG-01` | Trust root governance (Sigstore/OIDC vs project Ed25519 root key) if/when a registry service is ever authorized | `docs/tooling/REGISTRY_SECURITY.md` |
| `OQ-REG-02` | Scoped package namespace policy (`@org/pkg` vs flat) for any future authorized registry | `docs/tooling/REGISTRY_SECURITY.md` |
| `OQ-LSP-01` | Shared warm incremental query index (`nexa-source`/`nexa-sema`) inside `nexa lsp` vs stateless per-request analysis in L1 | `docs/tooling/LSP_DEBUGGER_PROFILER.md` |
| `OQ-LSP-02` | Target phase for native Nexa DAP debugger (depends on Phase 12 LLVM/DWARF backend) | `docs/tooling/LSP_DEBUGGER_PROFILER.md` |
| `OQ-PLG-01` | Wasmtime crate vendoring / optional feature packaging under dual-toolchain (`1.97.0` / `1.100.1`) offline constraints | `docs/tooling/PLUGIN_SECURITY.md` |
| `OQ-PLG-02` | Optional Linux Landlock / seccomp-bpf syscall layering under Tier 1 Wasmtime plugin execution | `docs/tooling/PLUGIN_SECURITY.md` |
| `OQ-CMP-01` | Horizon for first breaking language edition (`edition = "2027"` or later) and edition opt-in syntax | `docs/specification/COMPATIBILITY_STRATEGY.md` |
| `OQ-CMP-02` | Governance for external third-party adapter compatibility certification badges | `docs/specification/COMPATIBILITY_STRATEGY.md` |

---

## 16. Incomplete or Experimental Features

Per the explicit scope of `11A-design`, **none** of the Phase 11 features are implemented yet. Every component (`nexa agent serve`, `compiler/nexa-edit`, NACR Stages A–E, `compiler/nexa-pkg`, `nexa.lock` v2, `nexa lsp`, `nexa debug --status`, `nexa profile --build`, `compiler/nexa-plugin`, `nexa compat check`, `nexa migrate`) is currently **design-only** and MUST NOT be described in user-facing documentation or CLI output as shipped or functional until its corresponding implementation milestone (`11B`–`11G`) passes verification.

---

## 17. Technical Debt

Existing repository technical debt explicitly preserved and respected (neither worsened nor hidden):
- `ADR-0034` / `docs/compiler/CORE_DEBT_PLAN.md` — Core ownership safety debt (`P0.1` done; `P0.2`–`P2` fenced before unrestricted Core semantic editing).
- Pre-existing `nexa-format` comment-dropping behavior (`OQ-EDT-01`).
- Pre-existing dual `ADR-0035` filename collision in `docs/decisions/`.
- Pre-existing vendor/frozen formatting diffs outside scoped `cargo fmt --check`.
- `reports/PHASE_10_5_REPORT.md` absent in the repository checkout (not fabricated here).

---

## 18. Compatibility Matrix

| Interface / Artifact | Compatibility Commitment | Reference |
|---|---|---|
| Language & Compiler Versions | Dual-toolchain MSRV `1.97.0` + authoritative `1.100.1`; Compact/Pro single-IR parity | `ADR-0002`, `ADR-0017`, `COMPATIBILITY_STRATEGY.md` |
| Existing `nexa.lock` `version = 1` | Fully readable and build-compatible; v2 additive for registry/features/provenance | `ADR-0044`, `PACKAGE_MANAGER.md` |
| `nexa-diag` `schema_version: 1` | Preserved backward-compatible; new Phase 11 codes strictly additive (`E0833`–`E0849`, `W0801`–`W0803`, `I0801`) | `COMPATIBILITY_STRATEGY.md`, `PACKAGE_MANAGER.md` |
| Agent API `nexa.agent.*/v1` | Deterministic sorted JSON, additive optional fields only in `v1`, breaking changes require `/v2` | `ADR-0041`, `AGENT_API.md` |
| Preview & UI Inspector schemas | `nexa.preview.{provenance,subset}/v1` and `nexa.ui.state-inspector/v1` preserved unchanged | `ADR-0031`, `ADR-0032` |
| Adapter Compatibility Matrix | `c-abi` (verified), `python-embedded` (experimental), 5 others (designed), governed by `nexa.compat.registry/v1` | `COMPATIBILITY_STRATEGY.md` §7 |

---

## 19. Reproduction Instructions

To reproduce baseline verification and inspect all `11A-design` deliverables from `/home/user/Nexa` on branch `arena/74fa198f-nexa`:

```bash
git rev-parse HEAD
git status --short
git diff --stat

# Inspect new ADRs and updated ADR index
ls -1 docs/decisions/ADR-004[1-6]*.md

# Verify zero .rs modifications
git status --short | grep '\.rs$' || echo "Zero .rs files modified (OK)"

# Baseline MSRV 1.97.0 check (when toolchain provisioned)
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo test --offline --locked --workspace --lib --tests --no-fail-fast

# Authoritative 1.100.1 check (when toolchain provisioned)
RUSTFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd" \
RUSTDOCFLAGS="-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd" \
cargo test --offline --locked --workspace --no-fail-fast
```

---

## 20. Next Phase Handoff

Per `docs/architecture/PHASE_11_PLAN.md`, Phase 11A-design is complete and unblocks the following dependency-ordered execution milestones:

1. **Immediate Next Milestone — `11B-agent-ro` (Read-Only Agent API & Context-Efficient Operations):**
   - **Unblocked immediately?** **YES.** Read-only `nexa agent serve` (stdio JSON-RPC 2.0) consumes existing public APIs of `nexa-source`, `nexa-parser`, `nexa-sema`, `nexa-diag`, `nexa-build`, and `nexa-preview` without touching frozen front-end crates and is NOT blocked by `ADR-0034`.
   - **Deliverables for 11B:** New crate `compiler/nexa-agent` (`unsafe_code = "forbid"`), `nexa agent serve` CLI subcommand, all W1 read-only methods + all 7 W2 context-efficient methods with budget/truncation/redaction enforcement, `nexa.agent.*/v1` schemas, golden JSON + redaction + path-escape + no-TCP-bind security tests, and Rust `1.97.0` / `1.100.1` dual-toolchain verification.
   - **Explicitly NOT in 11B:** Mutating `patch/apply` (lands in `11D-edit` gated by `ADR-0034` + `--allow-writes`), NACR repair apply/rollback (`11C-nacr`), package resolver/registry (`11E-pkg`), LSP/DAP/profiler (`11F-lsp-dbg`), plugins (`11G-plugin`).
2. **Parallel / Subsequent Milestones:**
   - `11C-nacr` (after `11B`): NACR Stages A–E, closed 4-state build model, `.nexa/agent-tx/` audit & rollback.
   - `11D-edit` (after `11B`/`11C`, **gated by `ADR-0034` Core ownership fences**): `compiler/nexa-edit` lossless semantic editing.
   - `11E-pkg` (independent parallel track once `OQ-PKG-01` MPL-2.0 license review completes): `compiler/nexa-pkg`, `nexa.lock` v2, `file://` mirror conformance (no public registry).
   - `11F-lsp-dbg` (after `11B`/`11D`): stdio LSP 3.17/3.18 L1–L3, `nexa.debug.map/v1` & `nexa debug --status`, `nexa profile --build` & honest `perf` wrapper.
   - `11G-plugin` (after `11E` lockfile/integrity base + `OQ-PLG-01` Wasmtime feasibility spike): optional `compiler/nexa-plugin` Wasmtime host, broker, revocation, audit.
   - `11H-closure`: Cross-workstream integration, compatibility/migration (`W8`) closure, dual-toolchain verification, independent security review & honest Phase 11 closure report.

**STOP honored:** No Phase 11B or any implementation work was started in this session.

---

## 21. Final Honest Assessment

**`PASSED`** — Phase 11 `11A-design` satisfied every design-only requirement in full honesty:
- Verified baseline test/clippy/fmt gates matched exactly on both Rust `1.97.0` (1,067/0/0) and Rust `1.100.1` (1,135/0/0, 30 doctests).
- Delivered all 8 normative Phase 11 workstream architecture documents (`W1`–`W9`), updated `COMPATIBILITY_STRATEGY.md` and `ROADMAP.md`, authored `ADR-0041` through `ADR-0046`, updated `docs/decisions/README.md`, and produced this 21-section report.
- Modified zero `.rs` files, kept frozen `nexa-parser`/`nexa-sema`/`nexa-hir` untouched, respected `ADR-0034`, did not create or authorize a public registry, did not claim fake debugger/profiler capabilities, and preserved every existing OPEN question while recording 17 newly surfaced OPEN questions transparently.
- Ready to hand off cleanly to **`11B-agent-ro`**.
