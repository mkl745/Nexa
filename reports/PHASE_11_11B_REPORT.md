# Nexa Phase 11 — 11B: Read-Only Agent API (`nexa agent serve` + Context-Efficient Operations)

## 1. Executive Summary & Status

- **Sub-milestone:** Phase 11 — 11B: Read-Only Agent API (`nexa agent serve` + Context-Efficient Operations, Workstreams W1 + W2)
- **Branch:** `arena/74fa198f-nexa` (branched from `main` commit `2e24431ef39651d2f42c7e2aa51943c7cecf9c02`, PR #46 `OPEN`/`CLEAN`)
- **Status:** **COMPLETE & VERIFIED** — All 5 incremental steps implemented, tested across Rust `1.97.0` (MSRV) and Rust `1.100.1` (authoritative + `rustdoc`), zero clippy `-D warnings`, zero formatting diffs, zero frozen front-end crate modifications, zero new external crates.io dependencies, and PR #46 updated on `origin arena/74fa198f-nexa`.
- **Hard scope boundaries honored:** Read-only in 11B; mutating/refactor/patch operations (`edit/refactor`, `patch/preview`, `patch/apply`, `patch/rollback`) remain deferred to Phase 11C/11D; `OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01..04`, and `OQ-AGT-01..03` remain **explicitly OPEN**. Phase 11C+ has **NOT** been started.

---

## 2. Pre-Edit Baseline Verification

Verified on clean checkout at `0404e5b` (exact match to `reports/PHASE_11_11A_DESIGN_REPORT.md`):
- **Rust `1.97.0` (MSRV):** `cargo test --offline --locked --workspace --lib --tests --no-fail-fast` → **87 suites, 1,067 passed / 0 failed / 0 ignored**.
- **Rust `1.100.1` (authoritative + `rustdoc`):** `cargo test --offline --locked --workspace --no-fail-fast` → **117 suites (30 Doc-tests), 1,135 passed / 0 failed / 0 ignored**.

---

## 3. Architecture & Implemented Surfaces

### 3.1 Crate Ownership & Dependency Hygiene (`AGENT_API.md` §6.1, Contract §6 & §28)
- Created dedicated workspace crate `compiler/nexa-agent` (12 source modules, 12,578 lines of implementation + tests across `nexa-agent` and `nexa` CLI integration suites; `#![forbid(unsafe_code)]`, `#![warn(missing_debug_implementations)]`).
- **Zero external crates.io dependencies:** `Cargo.toml` and `Cargo.lock` add only the local workspace crate `nexa-agent` depending exclusively on existing in-tree workspace crates (`nexa-adapter`, `nexa-ast`, `nexa-build`, `nexa-codegen`, `nexa-diag`, `nexa-http`, `nexa-lexer`, `nexa-nidl`, `nexa-parser`, `nexa-preview`, `nexa-sema`, `nexa-source`, `nexa-token`, `nexa-ui`).
- **Zero frozen front-end modifications:** `compiler/nexa-parser`, `compiler/nexa-sema`, and `compiler/nexa-hir` have **0 lines changed** vs `0404e5b`, and no core/frozen crate references `nexa-agent`.

### 3.2 Transport, Framing, Security Boundary & Error Contract (§2, §3)
- **CLI entry point (`compiler/nexa/src/main.rs`):** `nexa agent serve [--root <dir>] [--allow-writes] [--offline]`
  - Strictly stdio JSON-RPC 2.0 NDJSON over `stdin`/`stdout`; startup banner goes strictly to `stderr`; zero TCP socket bound; exits `0` on EOF, `2` on invalid CLI usage or unreadable `--root`.
  - Environment variables (`NEXA_AGENT_ALLOW_WRITES`, `NEXA_AGENT_ROOT`, etc.) cannot enable writes or widen the workspace boundary (verified adversarially in `agent_e2e_stdio.rs`).
- **Strict RFC 8259 JSON (`src/json.rs`):** Exact `i64`/`u64` integer preservation, canonical lexicographically sorted key output, explicit UTF-8 BOM rejection, invalid UTF-8 rejection, duplicate object key rejection, max nesting depth `64`, and `1 MiB` (`1,048,576` bytes) bounded line reading without unbounded allocation.
- **Structured error envelope (`src/error.rs`):** `nexa.agent.error/v1` covering all `AGT_*` application error codes (`AGT_INVALID_JSON`, `AGT_INVALID_REQUEST`, `AGT_INVALID_PARAMS`, `AGT_PAYLOAD_TOO_LARGE`, `AGT_MESSAGE_TOO_LARGE`, `AGT_PATH_ESCAPE`, `AGT_WRITES_DISABLED`, `AGT_SCHEMA_UNSUPPORTED`, `AGT_SYMBOL_NOT_FOUND`, `AGT_SECRET_REDACTED`, `AGT_CORE_WRITE_GATED`, `AGT_APPROVAL_REQUIRED`, `AGT_TIER3_BLOCKED`, `AGT_PREIMAGE_MISMATCH`, `AGT_UNSUPPORTED_CAPABILITY`, `AGT_BUILD_FAILED`) paired with JSON-RPC codes `-32700`, `-32600`, `-32601`, `-32602`, `-32001..-32012`.
- **Security containment & secret redaction (`src/security.rs`):**
  - Canonical workspace-root containment rejecting `..` traversal, absolute paths, and symlink escapes with `AGT_PATH_ESCAPE` (`-32002`).
  - Secret-bearing path denylist (`.env`, `.env.*`, `*.pem`, `*.key`, `.git/config`, `.git-credentials`, `.netrc`) rejected with `AGT_SECRET_REDACTED` (`-32010`).
  - Inline secret redaction (`[REDACTED]`) covering PEM private key blocks, `Secret<...>(...)` literals, and sensitive key assignments (`API_KEY`, `API_SECRET`, `SECRET_KEY`, `ACCESS_TOKEN`, `AUTH_TOKEN`, `PRIVATE_KEY`, `PASSWORD`, `PASSWD`, `AWS_SECRET_ACCESS_KEY`, `CLIENT_SECRET`, `BEARER_TOKEN`) across `.env`, Nexa/Rust code, and JSON/YAML lines.
- **Context budgets & deterministic pagination (`src/budget.rs`, `src/protocol.rs`):**
  - Default `max_bytes: 256 KiB`, hard cap `4 MiB`, `max_items` clamping, deterministic pre-truncation sorting, opaque scope-bound pagination cursors (`cur:<digest>:<offset>`), whole-line UTF-8-safe truncation, and explicit envelope disclosure (`truncated`, `truncation_reason`, `total_available`, `returned_count`, `next_cursor`, `refinement_hint`).
  - `accept_schema_major` negotiation accepts `1` or arrays containing `1`; rejects unsupported majors with `AGT_SCHEMA_UNSUPPORTED` (`-32004`).
  - `agent/capabilities` (`nexa.agent.capabilities/v1`) advertises `protocol_version: "2.0"`, `session_mode: "read_only"`, all 17 implemented methods, 7 context-efficient operations, all 20 `nexa.agent.*/v1` schema identifiers, all 16 `AGT_*` error codes, limits, deferred mutating methods, and preserved OPEN questions.

---

## 4. Complete Operation & Schema Matrix (17 Methods, 7 Context-Efficient Operations, 20 Schemas)

| # | Method | Schema (`nexa.agent.*/v1`) | Workstream | Summary & Invariants |
|---|---|---|---|---|
| 1 | `agent/capabilities` | `nexa.agent.capabilities/v1` | W1 | Protocol/schema negotiation, method & boundary inventory |
| 2 | `project/discover` | `nexa.agent.project/v1` | W1 | Manifest, targets, packages, modules; omits `files` unless `include_files: true` |
| 3 | `project/symbols` | `nexa.agent.symbols/v1` | W1 | Deterministically sorted symbol list with cursor pagination |
| 4 | `project/symbols` (`view: "outline"`) | `nexa.agent.outline/v1` | W2 #2 | Body-free hierarchical module/symbol outline |
| 5 | `symbol/summary` | `nexa.agent.symbol_summary/v1` | W2 #1 | Compact body-free batch symbol summaries + Core gate flags |
| 6 | `symbol/inspect` | `nexa.agent.symbol_inspect/v1` | W1 | Detailed AST/sema symbol info; omits bodies unless `include_body: true` |
| 7 | `symbol/inspect` (`view: "api"`) & `symbols/api_view` | `nexa.agent.api_signatures/v1` | W2 #5 | `pub`-only canonical Pro API signatures (incl. `extern "C"`), zero bodies |
| 8 | `type/inspect` | `nexa.agent.type_inspect/v1` | W1 | Primitives, `State`/`Shared`/`LocalShared` honesty, user types, expression types `at: { path, line, column? }` |
| 9 | `source/range` | `nexa.agent.source_range/v1` | W2 #7 | Explicit line/byte/symbol UTF-8 slice; rejects implicit full-file dumps; secret-redacted & line-truncated |
| 10 | `deps/graph` | `nexa.agent.deps/v1` | W1 | Module & symbol dependency graph (`import`, `declares`, `type_ref`, `call`, `impl`, `component_ref`) |
| 11 | `deps/slice` | `nexa.agent.dep_slice/v1` | W2 #3 | Bounded forward/reverse dependency & impact slice (`max_depth`, `max_symbols`) |
| 12 | `symbols/changed` | `nexa.agent.changed_symbols/v1` | W2 #6 | Incremental symbol diff vs `baseline_files` or bounded 32-entry session `baseline_digest` cache; omits unchanged files |
| 13 | `compat/check` | `nexa.agent.compat/v1` | W1 | Edition/lockfile/frozen-core-gate/API-diff/NIDL compatibility audit (`claim_scope: "static_compatibility_and_frozen_core_gate_audit"`) |
| 14 | `diag/check` | `nexa.agent.diagnostics/v1` | W1 | In-memory `changed_files` overlay; preserves `nexa-diag` v1 fields, `COMPLETE|DEGRADED|FAILED`, `T0..T3` repair tiers |
| 15 | `diag/summary` | `nexa.agent.diagnostic_summary/v1` | W2 #4 | Aggregated counts by `(code, severity, stage)` with bounded `max_samples_per_code` (default `2`) |
| 16 | `build/incremental` | `nexa.agent.check_build/v1` | W1 | Disk-clean `check`/`build` (`locked: true, offline: true, no_cache: true`, isolated temp mirror); `repair: "syntax"` -> `AGT_WRITES_DISABLED`; `release_eligible` only on `COMPLETE` + 0 errors |
| 17 | `test/run` | `nexa.agent.test/v1` | W1 | Isolated temp mirror test harness execution with bounded `timeout_ms` (1..600000 ms); never runs tests on `DEGRADED`/`FAILED` |
| 18 | `preview/request` | `nexa.agent.preview/v1` | W1 | Read-only `PreviewSession::compile` + `svg::render_svg` + `web::sanitize_svg`; preserves `nexa.preview.provenance/v1`, `SIMULATED PREVIEW`/`STATIC ANALYSIS` badge, redacted `nexa.ui.state-inspector/v1`, `OQ-UI-22..23` & `OQ-PRV-01..04` OPEN |

Plus envelope (`nexa.agent.envelope/v1`) and error (`nexa.agent.error/v1`) schemas = **20 `nexa.agent.*/v1` schema identifiers total**.

---

## 5. Step-by-Step Commit & Verification History

| Step | Commit | Scope Delivered |
|---|---|---|
| Step 1 | `9f223d4` | `Cargo.toml`/`Cargo.lock`, `compiler/nexa-agent` core (`json`, `error`, `security`, `budget`, `protocol`, `server`, `lib`), `nexa agent serve`, `protocol_security.rs`, `agent_cli.rs` |
| Step 2 | `59d6e45` | `workspace.rs` (read-only loader + `changed_files` overlay + symbol/type/span index), `query.rs` (6 frontend query methods + `symbols/api_view`), `query_operations.rs` |
| Step 3 | `b09ba14` | `deps.rs` (`deps/graph`, `deps/slice`, `symbols/changed`, `compat/check`), `workspace.rs` NIDL & module alignment, `deps_changed_compat.rs` |
| Step 4 | `2df6ef5` | `diagnostics.rs` (`diag/check`, `diag/summary`), `build_test_preview.rs` (`build/incremental`, `test/run`, `preview/request`), `diag_build_test_preview.rs` |
| Step 5 | *(this commit)* | `protocol.rs` 17-method & 20-schema capability inventory, `security.rs` inline code secret redaction, `query.rs` `source/range` envelope truncation fix, `build_test_preview.rs` bounded TUI viewport, `agent_e2e_stdio.rs` (E2E stdio, security & token-budget golden tests), `docs/tooling/CLI.md`, `docs/tooling/AGENT_API.md`, `docs/release/KNOWN_LIMITATIONS.md`, full dual-toolchain verification & report |

---

## 6. Final Dual-Toolchain Verification Results

| Verification Gate | Baseline (`0404e5b`) | Final (`arena/74fa198f-nexa`) | Delta / Status |
|---|---|---|---|
| **Rust `1.97.0` (MSRV) `--workspace --lib --tests`** | 1,067 passed / 0 failed (87 suites) | **1,097 passed / 0 failed (94 suites)** | **+30 passed, +7 suites, 0 regressions** |
| **Rust `1.100.1` (authoritative) `--workspace` incl. `Doc-tests`** | 1,135 passed / 0 failed (117 suites, 30 doc) | **1,165 passed / 0 failed (125 suites, 68 doc across 31 crates)** | **+30 passed, +8 suites, 0 regressions** |
| **Agent API test suites (`nexa-agent` + `nexa` CLI/E2E)** | 0 | **59 passed / 0 failed** (`nexa-agent` lib 9, `protocol_security` 4, `query_operations` 3, `deps_changed_compat` 4, `diag_build_test_preview` 4, `agent_cli` 2, `agent_e2e_stdio` 4) | **All 59 agent tests green** (+25 existing `cli_tests` green) |
| **Clippy (`1.97.0`, `-p nexa-agent -p nexa --lib --tests -- -D warnings`)** | 0 warnings | **0 warnings** | **PASS** |
| **Scoped `cargo fmt --check` (26 workspace crates)** | clean | **clean (0 diffs)** | **PASS** |
| **Frozen front-end crates (`nexa-parser`, `nexa-sema`, `nexa-hir`) vs `0404e5b`** | 0 diffs | **0 diffs** | **PASS** |
| **External crates.io dependencies added (`Cargo.toml` / `Cargo.lock`)** | 0 | **0** (local workspace crate `nexa-agent` only) | **PASS** |
| **Core/frozen crate references to `nexa-agent`** | none | **none** | **PASS** |

---

## 7. Security, Disk-Clean & Context-Budget Golden Verification

1. **End-to-end stdio zero-pollution & disk-clean invariant (`agent_e2e_stdio::e2e_stdio_exercises_all_17_methods_with_zero_stdout_pollution_and_zero_disk_writes`):**
   - Spawned real `nexa agent serve --root <dir> --offline` subprocess, exercised all 17 methods + notification no-op + write-gate rejection across 19 live NDJSON lines.
   - Confirmed every stdout line is canonical RFC 8259 JSON with `jsonrpc: "2.0"`, every success envelope omits `"ok"` and carries `schema`, `compiler_version`, `workspace_root: "."`, `snapshot.workspace_digest` (`sha256:...`), `snapshot.input_fingerprint` (`sha256:...`), `truncated`, `next_cursor`.
   - Confirmed zero `target/` directory, zero `nexa.lock` creation, and untouched source files on disk.
2. **Adversarial security & env isolation (`agent_e2e_stdio::e2e_stdio_security_boundary_and_env_isolation`):**
   - Hostile env (`NEXA_AGENT_ALLOW_WRITES=1`, `NEXA_AGENT_ROOT=/`, `NEXA_AGENT_UNRESTRICTED=1`) left `session_mode: "read_only"` and `writes_enabled: false`; `patch/apply` returned `-32003` / `AGT_WRITES_DISABLED`.
   - `..` traversal, `/etc/passwd`, and symlink escape (`src/escape.nx -> /etc/passwd`) all rejected with `AGT_PATH_ESCAPE` (`-32002`).
   - `.env` and `id_rsa.pem` rejected with `AGT_SECRET_REDACTED` (`-32010`); inline `pub const api_key = "sk-secret-123456"` in `source/range` redacted to `[REDACTED]`.
   - Duplicate JSON keys, nesting depth `> 64`, and `> 1 MiB` line rejected with `AGT_INVALID_REQUEST` / `AGT_PAYLOAD_TOO_LARGE` without terminating the stdio loop; subsequent requests succeeded.
   - `--allow-writes` in 11B rejected mutating calls with `-32011` / `AGT_UNSUPPORTED_CAPABILITY` with zero disk writes.
3. **Context-budget & token-efficiency golden test (`agent_e2e_stdio::e2e_stdio_context_budget_golden_anti_dumping_and_token_efficiency`):**
   - Multi-module 6-module / 120-function fixture (`> 10 KiB` raw source) queried over real stdio twice with identical requests: verified byte-identical output across runs.
   - Verified `project/discover` omits `files` and stays `< 1/3` raw source size; `symbol/summary` for 1 symbol stays `< 1/6` raw source size (820 B); `symbols/api_view` for 1 module omits private symbols & bodies and stays `< 1/3` raw source size; `deps/slice` stays `< 1/4` raw source size.
   - Verified explicit `truncated: true`, `truncation_reason: "max_items"`, deterministic `next_cursor` pagination across pages, and line-bounded `max_bytes` truncation on `source/range`.
4. **Disk-clean build/test & honest preview (`diag_build_test_preview.rs`):**
   - Verified `build/incremental` (`check` + native `build`) and `test/run` (passing + failing `#[test]` + broken `DEGRADED` build blocked) never create `target/` or `nexa.lock` in the workspace.
   - Verified `preview/request` preserves `nexa.preview.provenance/v1`, mandatory `SIMULATED PREVIEW` / `STATIC ANALYSIS` badges, sanitized SVG (no `<script>`), redacted `nexa.ui.state-inspector/v1`, and explicit `OQ-UI-22..23` / `OQ-PRV-01..04` OPEN list.

---

## 8. Honest Boundaries & Preserved OPEN Questions

- **Preserved OPEN (NOT resolved in 11B):**
  - `OQ-UI-22` (Studio/browser state-inspector transport & general authorization representation) — remains OPEN.
  - `OQ-UI-23` (arbitrary state-type fixture encoding & per-instance selector) — remains OPEN.
  - `OQ-PRV-01` (PNG screenshot provenance/raster policy), `OQ-PRV-02` (preview state-mutation triggers), `OQ-PRV-03` (preview hot-reload semantics), `OQ-PRV-04` (native preview default grants) — remain OPEN.
  - `OQ-AGT-01` (warm shared Unix domain socket vs independent stdio child processes), `OQ-AGT-02` (cross-insertion `symbol_id` stability syntax), `OQ-AGT-03` (unsaved buffer overlay vs `.nexa/agent-tx/` pre-image SHA-256 interaction) — remain OPEN.
- **Deferred to Phase 11C/11D (NOT started):**
  - Mutating/refactoring methods (`edit/refactor`, `patch/preview`, `patch/apply`, `patch/rollback`) and audited `.nexa/agent-tx/` rollback transactions.
  - Shared warm IPC socket transport (`OQ-AGT-01`) and git-revision baseline resolution in `symbols/changed`.
