# ADR-0010: Salsa-Style Incremental Query Engine & Sandboxed Build Policy

- **Status:** Accepted
- **Date:** 2026-12-16

## Context

Fast LSP hover, context-efficient Agent queries, and responsive incremental builds require avoiding full-project recompilation on every keystroke — while build systems must avoid npm/build.rs-style supply-chain arbitrary code execution and non-hermetic cache poisoning.

## Decision

1. **Pull-Based Memoized Query DB (`nexa-query`, Salsa-inspired):**
   - Separate build-system specifics (`nexa.toml`) from compiler core via abstract `PackageGraph` input.
   - Enforce the **Query Firewall Invariant** (as in `rust-analyzer`): editing inside a function body MUST NOT invalidate the file's `item_tree` signature hash or dependent callers' type checks.
   - Support cancellable read snapshots for LSP/Agent responsiveness.
2. **Hermetic Local Build Graph (`nexa-build`):**
   - `nexa.toml` manifest + `nexa.lock` (SHA-256 digests; **PubGrub** or MVS resolver evaluated in Phase 11).
   - **Zero code execution on fetch/install.**
   - **No unrestricted host `build.rs` by default.** Prefer declarative rules (`[[nidl]]`, `[[assets]]`); custom build tasks run as **sandboxed Wasm components** with declared inputs/outputs, stripped secret env vars, and zero network (aligned with SLSA v1.2 Build L3).
   - Enforce `SOURCE_DATE_EPOCH` and `-ffile-prefix-map` for reproducible builds.
3. **No Persistent Build Daemon in MVP 1:** Stateless CLI + disk CAS cache; interactive `nexa-lsp`/`nexa-agent` serve as the warm in-memory query host.

## Alternatives Considered

- **Batch-only compiler (no query DB):** Rejected — poor IDE/LSP/Agent latency on large projects.
- **Unrestricted build scripts (`build.rs` / `postinstall`):** Rejected — severe supply-chain secret-theft & cache-poisoning threat (Threat T5).
- **Mandatory persistent daemon from Day 1 (Gradle-style):** Rejected — stale-state bugs, CI cleanup burden, socket complexity before scale demands it.

## Consequences

- **Positive:** Sub-100 ms incremental checks, clean offline reproducibility, strong supply-chain defense.
- **Negative:** Requires strict purity/determinism discipline in every compiler query (no hidden global mutable state or nondeterministic hash maps).
