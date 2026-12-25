# ADR-0043: NACR Recovery Stages A–E, Closed Partial Build States, and Reversible Repair Audit

- **Status:** Accepted (Phase 11A design)
- **Date:** 2026-12-24
- **Related:** ADR-0005 (error handling), ADR-0009 (four-tier repair policy), ADR-0031 (preview provenance & incomplete flag), ADR-0034 (Core ownership gate), ADR-0042 (semantic editing)
- **Supersedes:** nothing. **Governs:** `docs/compiler/RECOVERY_ENGINE.md`.

## Context

Phase 11 Workstream 4 mandates designing and implementing **NACR (Nexa Adaptive Compilation and Recovery)** across Stages A–E (syntax recovery, type/semantic suggestions, failure isolation, partial build states `COMPLETE`/`DEGRADED`/`PREVIEW_ONLY`/`FAILED`, and repair audit with rollback and CLI flags). Meanwhile, Contract §13 and `ERROR_SEMANTICS.md §1, §5` prohibit silent mutation of user source, prohibit misrepresentation of partial previews as production builds, and require deterministic reversibility and auditability.

## Decision

1. **Default-off repair policy and explicit CLI contract:** `nexa build` and `nexa check` default to `--repair=off`. Supported modes are `--repair=off`, `--repair=syntax` (opt-in Stage A deterministic `T1` syntax fixes only, reversible and audited; still exits `1` if remaining errors exist), and `--repair=suggest` (advisory proposals only, zero disk writes). `nexa preview --allow-partial` explicitly enables `PREVIEW_ONLY` previewing of unaffected components. Subcommands `nexa repair status|diff|apply|rollback|audit` manage proposals and rollbacks (`docs/tooling/CLI.md` exit codes `0/1/2/126`).
2. **Closed 4-state partial build model (`nexa.nacr.build_state/v1`):**
   - `COMPLETE`: Zero errors across required targets; **ONLY state permitted to emit production artifacts or write to production `nexa-build::cas`**.
   - `DEGRADED`: Independent modules completed analysis while others failed (`--keep-going` / `--repair=suggest`); `release_eligible: false`; never writes production CAS; `nexa build` always exits `1`.
   - `PREVIEW_ONLY`: Unaffected UI component previewed under `nexa preview --allow-partial`; carries `provenance.incomplete = true` and mandatory `STATIC ANALYSIS` / `SIMULATED PREVIEW` labels (`ADR-0031`); never emits production artifacts.
   - `FAILED`: Fatal graph/manifest/codegen/root failure; emits zero artifacts.
3. **Strict Stage B semantic suggestion boundary:** Uncertain semantic fixes (type mismatches, missing imports when ambiguous, argument/trait hints) are strictly `T2` proposals and MUST NEVER be auto-applied. `T3` edits (auth, authz, crypto, payments, persistence, concurrency, `unsafe`/FFI, ownership semantics) are ALWAYS hard-blocked.
4. **Stage C failure isolation without hiding diagnostics:** Failure isolation isolates independent packages (`PackageGraph`) and independent modules/components (`--keep-going` / `--allow-partial`) while ALWAYS preserving diagnostics from failed units and explicitly listing `skipped_due_to` blast radii.
5. **Stage E atomic audit log and pre-image-verified rollback (`nexa.nacr.audit/v1`):** Every applied repair stores an immutable content-addressed pre-image `.snap` under `.nexa/agent-tx/snapshots/` before atomic replacement, records all 10 mandatory audit fields in append-only `.nexa/agent-tx/audit.jsonl`, and verifies `expected_current_sha256 == postimage_sha256` before `nexa repair rollback <tx_id>` restores original bytes (refusing to clobber newer manual user edits!).

## Alternatives Considered

- **Auto-repair enabled by default on `nexa build`:** Rejected — violates §13 source preservation, risks silently altering programmer intent, and violates Phase 11 acceptance criteria.
- **Allow `DEGRADED` builds to emit partial production binaries with a warning:** Rejected — violates Master Prompt Phase 11 W4 (*"Only a verified complete build may be published as a production artifact"*) and creates severe release-integrity hazards.
- **In-memory-only rollback without pre-image SHA-256 check:** Rejected — could silently overwrite subsequent user edits made between repair and rollback.

## Consequences

- **Positive:** 100% byte-reversible, auditable repair workflow; impossible to release or CAS-cache partial builds; clear CLI ergonomics aligned with `CLI.md`; respects frozen front-end crates.
- **Negative:** Stage C intra-package partial `SemanticModel` isolation is bounded without modifying frozen `nexa-sema` (`OQ-REC-02`); `.nexa/agent-tx/` adds local snapshot disk usage managed by retention policy (`OQ-REC-01`).

## Revisit Criteria

- Explicit freeze-lift ADR approved for `nexa-sema` module-level incremental/isolated analysis → expand Stage C intra-package partial semantic typing.
- Phase 11C usability feedback on `--repair=syntax` allowlist or `.nexa/agent-tx/` retention/GC policy (`OQ-REC-01`).
