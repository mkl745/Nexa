# ADR-0045: Staged LSP 3.17/3.18, Honest Debug-Info Boundary, and Profiler Capability Honesty

- **Status:** Accepted (Phase 11A design)
- **Date:** 2026-12-24
- **Related:** ADR-0010 (incremental query engine), ADR-0031 (preview trust model & honesty table), ADR-0034 (Core ownership gate), ADR-0041 (Agent API), ADR-0042 (semantic editing)
- **Supersedes:** nothing. **Governs:** `docs/tooling/LSP_DEBUGGER_PROFILER.md`.

## Context

Phase 11 Workstream 7 requires staged delivery of LSP, debugger, and profiler capabilities while strictly forbidding exposing unsupported debugger capabilities as functional. Repository inspection in Phase 11A-design verified exact current ground truth:
- Source spans (`nexa-source`), recovery AST (`nexa-parser`), diagnostic JSON v1 (`nexa-diag`), and `SemanticModel` (`nexa-sema`) already exist, while `nexa-format` currently drops comments on whole-file printing.
- The C11 backend emits `#line` directives (`nexa-codegen-c/src/emit.rs:978`) and passes `-g` to host `cc` in Debug profile (`nexa-codegen/src/linker.rs:288`), but generates **no Nexa DAP adapter, no native Nexa DWARF variable/scope info, and no interactive Nexa debugger**.
- `nexa-bench`, `nexa-ui-perf`, `ArtifactMetadata::opt_stats`, and deterministic `nexa-preview::limits::LimitCounters` exist, but **no integrated CPU/memory profiler** exists, and simulated preview modes must never make timing claims (`ADR-0031`).

## Decision

1. **Staged stdio LSP 3.17/3.18 (`nexa lsp`, no TCP):**
   - **Stage L1 (read-only core, unblocked):** lifecycle, document sync, `publishDiagnostics`, `documentSymbol`, `workspaceSymbol`, `hover`, `definition`, `references`. `documentFormattingProvider` MUST be advertised `false` until comment-preserving formatting (`ADR-0042`) lands.
   - **Stage L2 (interactive, gated on 11D & ADR-0034):** `completion`, `signatureHelp`, `documentHighlight`, `codeAction` (`T1`/`T2` only, never `T3`), approval-gated `rename`, `inlayHint`.
   - **Stage L3 (Studio):** replaces `studio.rs`'s honest "Not available" editor/recovery panels once L1/L2 pass headless tests while preserving `127.0.0.1` token + strict CSP and keeping `OQ-UI-22`/`OQ-PRV-02` OPEN.
2. **Honest debug-information staging (NO fake debugger claims):**
   - Explicitly document C11 `#line` + host `-g` as **Limited (C-line mapping only)** — NOT a Nexa debugger.
   - **Stage D1 (Phase 11F):** deterministic `nexa.debug.map/v1` (mapping `.nx` lines/symbols to generated C lines/symbols with explicit `inspectable_in_host_debugger: false`) + `nexa debug --status` honestly reporting `dap_server: false`, `nexa_variable_inspection: false`.
   - **Stage D2 (DAP adapter):** Deferred beyond Phase 11 (`OQ-LSP-02`); any future DAP server MUST advertise `false` for unsupported capabilities, return `verified: false` on unmapped breakpoints, and refuse state mutation (`supportsSetVariable: false`).
3. **Honest profiler staging:**
   - **Stage P1 (Phase 11F):** `nexa build --timings` / `nexa profile --build` (`nexa.profile.build/v1`, host-specific wall-clock & RSS excluded from cache/reproducibility keys) + optional `nexa profile cpu` wrapper around Linux `perf` that probes availability first and fails cleanly (`E0847`) if `perf` is absent or restricted by `perf_event_paranoid` (NEVER fabricating flamegraphs!).
   - **Stage P2 (Deferred / Post-11):** runtime heap allocation profiler (`nxr-core` opt-in hook) and native UI frame profiler (`nexa.profile.ui/v1`). Simulated preview modes NEVER report timing or throughput benchmarks (`ADR-0031`).

## Alternatives Considered

- **Ship a mock DAP server that claims breakpoints/variable inspection work because `#line` + `-g` exist:** Explicitly rejected — violates Master Prompt Phase 11 W7 (*"Do not expose unsupported debugger capabilities as functional"*) and Contract §2/§3.
- **Advertise `documentFormattingProvider: true` immediately using existing `nexa-format::format_program`:** Rejected — verified in this audit to delete user comments on format!
- **Emit synthetic/mock profile output when `perf` is unavailable in containers:** Rejected — fabricated output violates Contract §2 and §12.

## Consequences

- **Positive:** 100% honest, verifiable, secure (stdio-only) editor and telemetry progress in Phase 11F; zero fake debugger or profiler claims; clear prerequisites for Phase 12 LLVM/DWARF debugging (`OQ-LSP-02`).
- **Negative:** Full interactive Nexa DAP debugger and runtime heap profiler are explicitly deferred past Phase 11; fine-grained Salsa incremental queries inside LSP depend on `OQ-LSP-01` if workspace scaling demands it.

## Revisit Criteria

- Phase 12 introduces a native LLVM/DWARF debug-info backend → design Stage D2 DAP adapter (`OQ-LSP-02`).
- `nexa-format` upgraded to preserve comments via trivia-aware formatting → flip LSP `documentFormattingProvider: true`.
