# ADR-0041: Agent API Protocol, Versioned Schemas, and Context-Efficient Query Budgets

- **Status:** Accepted (Phase 11A design)
- **Date:** 2026-12-24
- **Related:** ADR-0009 (agent safety & auto-recovery), ADR-0010 (incremental query engine), ADR-0031–ADR-0033 (preview provenance/sandbox), ADR-0034 (Core ownership sequencing gate)
- **Supersedes:** nothing. **Refines:** transport, schema versioning, and context-budget rules of `docs/architecture/AGENT_ARCHITECTURE.md` for Phase 11.

## Context

Nexa must be efficient for AI coding agents, CI scripts, and Studio/LSP clients (Master Prompt §27, Phase 11 Workstreams 1 & 2) without scraping unstructured terminal text, dumping entire repositories into context windows, opening unauthenticated network sockets, or duplicating compiler semantics. Furthermore, Phase 10 and 10.5 established `nexa-diag` (`schema_version: 1`), `nexa.preview.provenance/v1`, `nexa.ui.state-inspector/v1`, and the ADR-0034 Core ownership sequencing gate, while preserving OPEN questions `OQ-UI-22` and `OQ-PRV-02`.

## Decision

1. **Stdio JSON-RPC 2.0 transport only in v1:** `nexa agent serve` communicates strictly over `stdio` (JSON Lines on stdin/stdout, logs on stderr). It MUST NOT bind `0.0.0.0` or any unauthenticated TCP listener (`SECURITY_MODEL.md §4`). An optional user-private `0600` Unix socket MAY be evaluated later (`OQ-AGT-01`).
2. **Versioned response envelopes (`nexa.agent.<kind>/v1`):** Every response carries a `nexa.agent.envelope/v1` wrapper with explicit `schema`, `compiler_version`, deterministic sorted JSON keys, snapshot SHA-256 fingerprint, and authoritative UTF-8 byte spans `[start_byte, end_byte)` plus 1-based line/column display projections. Additive optional fields are allowed within `v1`; breaking field/error changes require major bump `/v2` (`COMPATIBILITY_STRATEGY.md §1 Axis 6`).
3. **Context-efficient bounded queries by default:** Every query enforces explicit caller-controllable `budget: { max_bytes?, max_items? }` (hard cap `4 MiB`, default `256 KiB` for query methods), deterministic pre-truncation sorting, explicit `truncated: true` + `next_cursor` disclosure, and anti-dumping defaults (no implicit full-project listing, no implicit function bodies, mandatory focused `deps/slice`, `diag/summary`, `symbol/summary`, `symbols/changed`, and `source/range` operations).
4. **Read-only default and ADR-0034 Core write-gate enforcement:** Sessions default to `read_only` (`--allow-writes` omitted). Read-only operations (11B) consume existing public APIs of `nexa-source`, `nexa-parser`, `nexa-sema`, `nexa-diag`, `nexa-build`, `nexa-preview` without editing frozen parser/sema/HIR crates and are unblocked under ADR-0034. Mutating calls (`patch/apply`) require `--allow-writes`, enforce T0–T3 policy (`ADR-0009`), enforce ADR-0034 Core fences (`AGT_CORE_WRITE_GATED`), and never resolve `OQ-UI-22` or `OQ-PRV-02`.
5. **Strict input validation and secret redaction:** Reject requests > `1 MiB`, JSON depth > `64`, duplicate keys, non-UTF-8, symlink/path escapes, and redact secret files (`.env*`, `*.pem`, `*.key`, `.git/config`) and `Secret<T>` values as `"[REDACTED]"`.

## Alternatives Considered

- **Unauthenticated localhost TCP / HTTP server (JSON-RPC over HTTP):** Rejected — widens local attack surface (DNS rebinding, cross-origin browser access, port conflicts) and contradicts `SECURITY_MODEL.md §4` and ADR-0009.
- **Unversioned ad-hoc JSON / scraping `nexa` CLI stdout:** Rejected — brittle across releases, hard to evolve safely, violates Phase 11 acceptance criterion ("Agent operations use structured, versioned interfaces").
- **Return full AST / full file text on every query:** Rejected — wastes agent context budget, degrades latency, and violates Master Prompt Phase 11 Workstream 2.

## Consequences

- **Positive:** Deterministic, versioned, agent-friendly, context-efficient, offline-safe, zero unauthenticated network exposure, zero edits to frozen front-end crates.
- **Negative:** Sequential stdio v1 requires spawning a process (or managing a stdio child) per agent session until shared warm query caching (`OQ-AGT-01`) is justified by benchmarks.

## Revisit Criteria

- Cold query startup + reload exceeds `150 ms` on multi-thousand-LOC workspaces in Phase 11F benchmarks → revisit shared `0600` Unix socket query hosting (`OQ-AGT-01`).
- Breaking schema need discovered during 11B implementation → increment `nexa.agent.*/v2` rather than silently mutating `v1`.
- `OQ-UI-22` is separately resolved in a future Studio/authorization ADR → add authorized inspector transport capability without breaking `v1` envelope.
