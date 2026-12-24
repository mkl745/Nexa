//! Nexa Adaptive Compilation and Recovery — **NACR** (Phase 11 — Workstream 4).
//!
//! Normative basis: `docs/compiler/RECOVERY_ENGINE.md`, `ADR-0005`, `ADR-0009`,
//! `ADR-0031`, `ADR-0034`, `ADR-0043`.
//!
//! This crate implements the bounded safe subset of NACR across all five stages
//! without editing frozen front-end crates (`nexa-parser`, `nexa-sema`, `nexa-hir`):
//!
//! - **Stage A:** Deterministic `T1` syntax recovery (`--repair=syntax`, default `--repair=off`)
//!   and lossless `T0` in-memory suggestions (`confidence >= 0.95`, comment-preserving UTF-8 spans).
//! - **Stage B:** Advisory `T2` type/semantic suggestions (never auto-applied; apply
//!   only with explicit approval) and hard-blocked `T3` (`blocked_t3`, `ADR-0009`).
//! - **Stage C:** Failure isolation across independent packages (`PackageGraph`),
//!   independent modules/files (`--keep-going`), and UI components (`--allow-partial`).
//! - **Stage D:** Closed 4-state partial build model (`COMPLETE | DEGRADED | PREVIEW_ONLY | FAILED`,
//!   `nexa.nacr.build_state/v1`, `release_eligible == (state == COMPLETE)`, CAS-isolated).
//! - **Stage E:** Atomic `.nexa/agent-tx/` store (`snapshots/<sha256>.snap`, append-only
//!   `audit.jsonl` implementing `nexa.nacr.audit/v1`, `index.json`) and pre-image SHA-256
//!   verified byte-exact rollback.

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod audit;
pub mod codes;
pub mod isolation;
pub mod json_util;
pub mod semantic;
pub mod syntax;
pub mod tx;

pub use audit::{
    AUDIT_SCHEMA_V1, AuditRecordV1, DiagBrief, FileChange, InverseOperation, RecoveryStage,
    RollbackState, TestOutcomeSummary, UserApprovalStatus, unified_diff,
};
pub use isolation::{
    ComponentCheckOutcome, ComponentIsolationReport, FileCheckOutcome, IsolationStatus,
    ModuleIsolationReport, PackageCheckOutcome, PackageIsolationReport, PackageUnitSpec,
    SourceFileSpec, UnitDiagnostic, extract_previewable_component_source, isolate_package_dag,
    isolate_source_files, isolate_ui_components,
};
pub use nexa_diag::RepairTier;
pub use semantic::{
    SemanticAnalysis, SemanticSuggestion, analyze_semantic_suggestions, apply_semantic_suggestion,
    bounded_levenshtein, classify_diagnostics_advisory, classify_semantic_edit_policy,
    is_t3_diagnostic_code, record_semantic_proposals, suggest_from_diagnostics,
};
pub use syntax::{
    AppliedSyntaxRepair, BatchSyntaxRepairResult, MIN_T1_CONFIDENCE, SyntaxAnalysis,
    SyntaxRepairProposal, SyntaxRule, analyze_syntax_recovery, apply_t1_in_memory,
    apply_t1_syntax_repair_file, apply_t1_syntax_repairs, is_security_sensitive_region,
};
pub use tx::{
    AppliedTx, ApplyRequest, CoreFenceCheck, EditOperation, IndexedTxSummary, ProposalRequest,
    RecoveryError, RollbackOutcome, StoredProposal, TxStatus, TxStore,
    check_edits_against_core_fence, current_epoch_secs, is_secret_rel_path, write_atomic_fsync,
    yyyymmdd_utc,
};
