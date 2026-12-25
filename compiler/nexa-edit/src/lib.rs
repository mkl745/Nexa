//! Nexa Lossless Semantic Source Editing (`11D-edit`, W3 Semantic Editing).
//!
//! Implements `docs/tooling/SEMANTIC_EDITING.md`, `ADR-0009`, `ADR-0034`, `ADR-0041`, `ADR-0042`,
//! `ADR-0043`, `LANGUAGE_SPEC.md` §2.4–§2.5, and `COMPACT_PRO_EQUIVALENCE.md` without modifying
//! frozen `nexa-parser`, `nexa-sema`, `nexa-hir`, or comment-dropping `nexa-format`.

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod gates;
pub mod operations;
pub mod patch;
pub mod schema;
pub mod source_index;
pub mod surface;

pub use operations::localized::{
    AddDeclarationParams, DeclAnchor, FormatRegionParams, ImportAction, RemoveDeclarationParams,
    UpdateImportParams, add_declaration, format_affected_region, remove_declaration, update_import,
};
pub use patch::{BytePatch, EditError, PatchedBuffer, apply_byte_patches};
pub use schema::{
    AGENT_PATCH_SCHEMA_V1, Adr0034GateStatus, AppliedEdit, DiagnosticBrief, EDIT_OPERATIONS_V1,
    EditPlan, EditTier, FileChange, JsonValue, RollbackResult, SEMANTIC_EDIT_OP_SCHEMA_V1,
    SEMANTIC_EDIT_PLAN_SCHEMA_V1, SEMANTIC_EDIT_ROLLBACK_SCHEMA_V1, SurfaceStyle,
};
pub use source_index::{
    CommentConservationReport, CommentKind, CommentRecord, LineEnding, LosslessSourceIndex,
    block_comment_nesting_depth, validate_identifier, verify_comment_conservation,
};
pub use surface::{SurfaceTarget, ast_type_to_source, validate_import_path, validate_type_syntax};
