# Nexa Phase 11 — 11B: Read-Only Agent API (`nexa agent serve` + Context-Efficient Operations)

## 1. Executive Summary & Status

- **Sub-milestone:** Phase 11 — 11B: Read-Only Agent API (`nexa agent serve` + Context-Efficient Operations, Workstreams W1 + W2)
- **Branch:** `arena/74fa198f-nexa` (branched from `main` commit `2e24431ef39651d2f42c7e2aa51943c7cecf9c02`, PR #46 `OPEN`/`CLEAN`)
- **Status:** In Progress — Steps 1–4 completed (all 17 read-only Agent API methods + all 7 context-efficient operations implemented and verified).

## 2. Baseline Verification (Before Phase 11B Edits)

Verified on clean checkout at `0404e5b` (exact match to `reports/PHASE_11_11A_DESIGN_REPORT.md`):
- **Rust 1.97.0 (MSRV):** `cargo test --offline --locked --workspace --lib --tests --no-fail-fast` → **87 suites, 1,067 passed / 0 failed / 0 ignored**.
- **Rust 1.100.1 (authoritative + rustdoc):** `cargo test --offline --locked --workspace --no-fail-fast` → **117 suites (30 Doc-tests), 1,135 passed / 0 failed / 0 ignored**.

## 3. Step-by-Step Implementation Log

### Step 1 — Core Protocol, Strict JSON, Security Boundary, Budgets & `nexa agent serve`
- Added pure-Rust workspace crate `compiler/nexa-agent` (zero external crates.io dependencies, `#![forbid(unsafe_code)]`, `#![warn(missing_debug_implementations)]`).
- Implemented strict RFC 8259 JSON parser & canonical lexicographically-sorted serializer (`src/json.rs`: exact `i64`/`u64` integers, explicit UTF-8 BOM & invalid UTF-8 rejection, duplicate key rejection, depth cap 64, 1 MiB request line cap).
- Implemented `nexa.agent.error/v1` taxonomy (`src/error.rs`) covering all `AGT_*` codes (`-32600`/`-32700`/`-32601`/`-32602`/`-32001..-32012`).
- Implemented workspace-root canonical containment (`AGT_PATH_ESCAPE`), secret path denylist (`.env`, `.env.*`, `*.pem`, `*.key`, `.git/config`, `.git-credentials`, `.netrc` -> `AGT_SECRET_REDACTED`), and secret content redaction (`[REDACTED]`) (`src/security.rs`).
- Implemented deterministic context budgets (`256 KiB` default, `4 MiB` hard cap, pre-truncation deterministic sort, opaque pagination cursors, whole-line truncation) (`src/budget.rs`).
- Implemented JSON-RPC 2.0 framing, notifications (silent response), `accept_schema_major` negotiation (`AGT_SCHEMA_UNSUPPORTED`), `nexa.agent.envelope/v1`, `agent/capabilities` (`nexa.agent.capabilities/v1`), read-only write gate (`AGT_WRITES_DISABLED` `-32003`), and streaming bounded NDJSON I/O (`src/protocol.rs`, `src/server.rs`).
- Wired `nexa agent serve [--root <dir>] [--allow-writes] [--offline]` in `compiler/nexa/src/main.rs` (stdio only, logs strictly on stderr, zero TCP bind).
- Added unit and integration tests (`compiler/nexa-agent/tests/protocol_security.rs`, `compiler/nexa/tests/agent_cli.rs`).
- **Verification (Rust 1.97.0):** `nexa-agent` lib 9/9, `protocol_security` 4/4, `agent_cli` 2/2, `cli_tests` 25/25; clippy `-D warnings` clean; `cargo fmt --check` clean; frozen-crate diff empty. Committed and pushed as `9f223d4`.

### Step 2 — Read-Only Workspace Loader, In-Memory `changed_files` Overlay & Frontend Queries
- Implemented `compiler/nexa-agent/src/workspace.rs`: strictly read-only workspace loader (package mode via `nexa.toml` + single-file mode), in-memory `changed_files` overlay (`{ path, content: string | null }` or map, zero disk writes), lockfile drift inspection (strictly read-only, never writes `nexa.lock`), authoritative UTF-8 byte/scalar-column `SpanDto` projection via `nexa-source`, AST + `nexa-sema` symbol index (`SymbolEntry`), canonical Pro type/signature renderer, NIDL discovery, and import edge extraction.
- Implemented `compiler/nexa-agent/src/query.rs` covering all 6 frontend query methods and their normative schemas (`AGENT_API.md` §4.1–§4.5, §5.1):
  - `project/discover` → `nexa.agent.project/v1`
  - `project/symbols` → `nexa.agent.symbols/v1` (deterministic sort, bounded pagination cursors) and `view: "outline"` → `nexa.agent.outline/v1`
  - `symbol/summary` → `nexa.agent.symbol_summary/v1` (body-free batch summaries)
  - `symbol/inspect` → `nexa.agent.symbol_inspect/v1` (opt-in `include_body`) and `view: "api"` → `nexa.agent.api_signatures/v1` (`pub`-only, body-free, includes `extern "C"` signatures)
  - `type/inspect` → `nexa.agent.type_inspect/v1` (primitives, builtin `ui::State`/`Shared`/`LocalShared` send/sync honesty, user structs/enums/traits/components, and `at: { path, line, column? }` expression types)
  - `source/range` → `nexa.agent.source_range/v1` (explicit line/byte/symbol bounds enforced — rejects implicit full-file dumps with `AGT_INVALID_PARAMS`, redacts secrets, blocks secret paths with `AGT_SECRET_REDACTED` `-32010`)
- Wired all 6 handlers into `AgentServer::dispatch_with_budget` (`src/server.rs`) and added integration suite `compiler/nexa-agent/tests/query_operations.rs`.
- **Verification (Rust 1.97.0):** `nexa-agent` lib 9/9, `protocol_security` 4/4, `query_operations` 3/3, `agent_cli` 2/2, `cli_tests` 25/25; clippy `-D warnings` 0 warnings; `cargo fmt -p nexa-agent -p nexa -- --check` clean; frozen-crate diff empty.

- **Verification (Rust 1.97.0):** `nexa-agent` lib 9/9, `protocol_security` 4/4, `query_operations` 3/3, `agent_cli` 2/2, `cli_tests` 25/25; clippy `-D warnings` 0 warnings; `cargo fmt -p nexa-agent -p nexa -- --check` clean; frozen-crate diff empty. Committed and pushed as `59d6e45`.

### Step 3 — Dependency Graph, Impact Slice, Incremental Symbol Diff & Compatibility/Gate Audit
- Implemented `compiler/nexa-agent/src/deps.rs` covering all 4 graph/diff/compatibility methods and their normative schemas (`AGENT_API.md` §4.6, §4.11, §4.16, §5.1; `COMPATIBILITY_STRATEGY.md`):
  - `deps/graph` → `nexa.agent.deps/v1` (module + symbol nodes, internal/external `import`, `declares`, `type_ref`, `call`, `impl`, `component_ref` edges; `direction: outbound|inbound|both`, `scope_path`, `depth`, bounded cursor pagination).
  - `deps/slice` → `nexa.agent.dep_slice/v1` (bounded incoming/outgoing impact closure around `symbol_ids`, `qualified_names`, or `changed_files`; `related_files`, `core_gate_flags`, `include_reverse`, `max_depth`).
  - `symbols/changed` → `nexa.agent.changed_symbols/v1` (supports both stateless `baseline_files` overlay and bounded 32-entry session `baseline_digest` cache across query calls; omits unchanged files strictly; classifies `added`, `removed`, `signature_changed`, `body_changed`, `moved`; computes reverse `impacted_symbols` and `core_gate_flags`; zero disk writes).
  - `compat/check` → `nexa.agent.compat/v1` (audits parse/semantic cleanliness, lockfile drift read-only, frozen compiler-core gates `async_codegen_gate`, `noncopy_clone_gate`, `e0603_send_gate`, `state_enum_gate`, `unsafe_ffi_gate`, `preview_subset_boundary`, public API diff against `baseline_files`/`baseline_digest`, and NIDL contract compatibility via `nexa_nidl::compat::check_compatibility`; preserves honest `claim_scope: "static_compatibility_and_frozen_core_gate_audit"`, `arbitrary_production_claim: false`, `core_gates_open: true`).
- Updated `workspace.rs` canonical root module paths to match `nexa-build/src/units.rs`, raw `.nidl` text retention, and `server.rs` bounded session snapshot caching.
- Added integration suite `compiler/nexa-agent/tests/deps_changed_compat.rs` (4 integration tests covering all Step 3 methods).
- **Verification (Rust 1.97.0):** `nexa-agent` lib 9/9, `protocol_security` 4/4, `query_operations` 3/3, `deps_changed_compat` 4/4, `agent_cli` 2/2, `cli_tests` 25/25 (46/46 total); clippy `-D warnings` 0 warnings; `cargo fmt -p nexa-agent -p nexa -- --check` clean; frozen-crate diff empty.

- **Verification (Rust 1.97.0):** `nexa-agent` lib 9/9, `protocol_security` 4/4, `query_operations` 3/3, `deps_changed_compat` 4/4, `agent_cli` 2/2, `cli_tests` 25/25 (46/46 total); clippy `-D warnings` 0 warnings; `cargo fmt -p nexa-agent -p nexa -- --check` clean; frozen-crate diff empty. Committed and pushed as `b09ba14`.

### Step 4 — Diagnostics, Disk-Clean Build/Test & Deterministic Preview Operations
- Implemented `compiler/nexa-agent/src/diagnostics.rs`:
  - `diag/check` → `nexa.agent.diagnostics/v1` (in-memory `changed_files` overlay, preserves `nexa-diag` `schema_version: 1` fields verbatim, Stage C `affected_modules`, Stage D `build_state: COMPLETE|DEGRADED|FAILED`, canonical ADR-0034 `repair_tier` `T0..T3` and `auto_applicable`).
  - `diag/summary` → `nexa.agent.diagnostic_summary/v1` (aggregated counts by `(code, severity, stage)` with bounded `max_samples_per_code` defaulting to `2`).
- Implemented `compiler/nexa-agent/src/build_test_preview.rs`:
  - `build/incremental` → `nexa.agent.check_build/v1` (strictly disk-clean — NEVER calls `sync_lockfile(..., false)` and NEVER writes `target/` or `nexa.lock` inside workspace; `operation: "check"` runs in-memory/`System::check`, `operation: "build"` compiles into isolated temp mirror, `repair: "syntax"` fails closed with `AGT_WRITES_DISABLED` `-32003`, `release_eligible: true` ONLY when `build_state == "COMPLETE"` and `error_count == 0`).
  - `test/run` → `nexa.agent.test/v1` (compiles `#[test]` harness in isolated temp dir, bounded `timeout_ms` 1..600000 ms with kill-on-timeout, never executes tests on `DEGRADED` builds, structured per-case reporting).
  - `preview/request` → `nexa.agent.preview/v1` (deterministic read-only `PreviewSession::compile` + `svg::render_svg` + `web::sanitize_svg`; preserves `nexa.preview.provenance/v1`, mandatory `SIMULATED PREVIEW` / `STATIC ANALYSIS` badge, `nexa.preview.subset/v1`, read-only redacted `nexa.ui.state-inspector/v1`, and keeps `OQ-UI-22`, `OQ-UI-23`, `OQ-PRV-01..04` explicitly OPEN; zero disk writes, zero TCP bind).
- Wired all 5 handlers into `lib.rs` and `server.rs`; added integration suite `compiler/nexa-agent/tests/diag_build_test_preview.rs` (4 integration tests).
- **Verification (Rust 1.97.0):** `nexa-agent` lib 9/9, `protocol_security` 4/4, `query_operations` 3/3, `deps_changed_compat` 4/4, `diag_build_test_preview` 4/4, `agent_cli` 2/2, `cli_tests` 25/25 (50/50 total); clippy `-D warnings` 0 warnings; `cargo fmt -p nexa-agent -p nexa -- --check` clean; frozen-crate diff empty.

*(Step 5 verification, end-to-end tests, doc updates, and full Master Prompt Part V report will be completed next.)*
