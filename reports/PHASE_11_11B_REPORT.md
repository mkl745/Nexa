# Nexa Phase 11 — 11B: Read-Only Agent API (`nexa agent serve` + Context-Efficient Operations)

## 1. Executive Summary & Status

- **Sub-milestone:** Phase 11 — 11B: Read-Only Agent API (`nexa agent serve` + Context-Efficient Operations, Workstreams W1 + W2)
- **Branch:** `arena/74fa198f-nexa` (branched from `main` commit `2e24431ef39651d2f42c7e2aa51943c7cecf9c02`, PR #46 `OPEN`/`CLEAN`)
- **Status:** In Progress — Steps 1–2 completed (protocol framing, strict RFC 8259 JSON, structured errors, security containment/redaction, budgets, `agent/capabilities`, `nexa agent serve`, workspace loader/in-memory overlay, and all 6 read-only frontend query methods).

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

*(Sections for Steps 3–5 and full Master Prompt Part V report will be completed as Phase 11B progresses.)*
