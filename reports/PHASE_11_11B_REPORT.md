# Nexa Phase 11 — 11B: Read-Only Agent API (`nexa agent serve` + Context-Efficient Operations)

## 1. Executive Summary & Status

- **Sub-milestone:** Phase 11 — 11B: Read-Only Agent API (`nexa agent serve` + Context-Efficient Operations, Workstreams W1 + W2)
- **Branch:** `arena/74fa198f-nexa` (branched from `main` commit `2e24431ef39651d2f42c7e2aa51943c7cecf9c02`, PR #46 `OPEN`/`CLEAN`)
- **Status:** In Progress — Step 1 completed (protocol framing, strict RFC 8259 JSON, structured errors, security containment/redaction, budgets, `agent/capabilities`, and `nexa agent serve` CLI wiring).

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

*(Sections for Steps 2–5 and full Master Prompt Part V report will be completed as Phase 11B progresses.)*
