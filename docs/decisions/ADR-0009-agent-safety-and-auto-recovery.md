# ADR-0009: Four-Tier Auto-Recovery Policy & Reversible Agent Edits

- **Status:** Accepted
- **Date:** 2026-12-16

## Context

Nexa aims to be uniquely friendly to AI coding agents and rapid iteration. However, naive "auto-fix" systems routinely corrupt program semantics — e.g., swallowing errors, inserting bogus defaults, altering return types, or overwriting concurrent user edits — just to make code compile.

## Decision

Enforce a hard-coded **4-tier repair policy** across `nexa-diag`, `nexa-lsp`, and `nexa-agent`:

- **T0 (Lossless Isolation):** In-memory parser error recovery (`Error` CST nodes) for partial builds & preview-only rendering. Never writes source files.
- **T1 (Mechanical Deterministic, conf ≥ 0.95):** Provably semantics-preserving edits (unused imports, inferred type annotations, style keyword normalization). Opt-in auto-apply (`nexa fix --tier=1`).
- **T2 (Heuristic Semantic, conf 0.50–0.94):** Likely fixes with potential perf/API impact (`.clone()`, `todo!()` match arm, trait stub). Never auto-applied; require explicit approval.
- **T3 (Behavior-Altering):** Changing types, deleting assertions, swallowing errors, removing `unsafe`/permission checks, replacing real code with mocks. **Hard-blocked from `auto_apply`.**

All agent edits run as **SHA-256 pre-image-checked atomic transactions** storing forward diff, inverse diff, actor, rationale, and diagnostic delta in `.nexa/agent-tx/audit.jsonl`, enabling guaranteed byte-exact rollback. Agent API runs over **stdio JSON-RPC** (no unauthenticated TCP).

## Alternatives Considered

- **Unrestricted LLM auto-repair loop until compile passes:** Rejected — silently breaks correctness and security invariants.
- **No structured repair metadata (plain compiler text only):** Rejected — forces brittle regex scraping by IDEs and agents.

## Consequences

- **Positive:** Safe partial previews; auditable, reversible agent edits; zero silent semantic corruption.
- **Negative:** Requires disciplined classification & tagging of every diagnostic fix suggestion and maintaining the transaction log schema.
