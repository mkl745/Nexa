//! Semantic refactoring operations (`SEMANTIC_EDITING.md` §4.2, §4.3, §4.5):
//! - `rename_symbol`
//! - `change_type`
//! - `extract_function`
//!
//! Every operation performs real `nexa-sema` analysis, preserves 100% of comments and
//! literals, enforces Compact ↔ Pro parity, and enforces `ADR-0009` T0–T3 tiering and
//! `ADR-0034` Core ownership/safety write gates fail-closed.

use std::collections::{BTreeMap, BTreeSet};

use nexa_ast::{
    Block, ComponentBody, ComponentMember, ElseBranch, Expr, ExprKind, Function, FunctionBody,
    Item, ItemKind, ParamMode, Pattern, PatternKind, Stmt, StmtKind, Type, TypeKind, Visibility,
};
use nexa_sema::model::{CallTarget, NominalKind, Res, SemanticModel, SourceUnit};
use nexa_sema::symbols::{SymbolId, SymbolKind};
use nexa_sema::types::{DefId, Ty, TyId};
use nexa_sema::{AnalysisConfig, analyze_full_with_config};
use nexa_source::{FileId, SourceMap};
use nexa_token::TokenKind;

use crate::gates::{
    detect_core_fence_shapes_in_code, detect_tier3_in_code, inspect_fn_analysis_core_fence,
    is_core_fence_diag_code, is_tier3_security_identifier, scan_type_for_core_fence,
};
use crate::operations::localized::{
    build_single_file_plan, derive_module_path, diff_introduced_diagnostics,
};
use crate::patch::{BytePatch, EditError, apply_byte_patches};
use crate::schema::{Adr0034GateStatus, DiagnosticBrief, EditPlan, EditTier, SurfaceStyle};
use crate::source_index::{
    LosslessSourceIndex, item_declared_name, validate_identifier, verify_comment_conservation,
};
use crate::surface::{
    SurfaceTarget, ast_type_to_source, render_extracted_function, validate_type_syntax,
};

/// Optional in-memory sibling file `(rel_path, source)`.
pub type PeerFile = (String, String);

/// Parameters for `rename_symbol` (`SEMANTIC_EDITING.md` §4.2`).
#[derive(Clone, Debug)]
pub struct RenameSymbolParams {
    /// Target file workspace-relative path.
    pub path: String,
    /// Target file UTF-8 source text.
    pub source: String,
    /// Optional explicit symbol ID (e.g. `"sym:5"`).
    pub symbol_id: Option<String>,
    /// Target qualified name or bare symbol name (`"helper"`, `"math::helper"`, `"Point::x"`).
    pub qualified_name: String,
    /// Optional enclosing function/struct scope hint (e.g. `"Point::x"` for field `x` on `Point`, or `"foo::local_var"`).
    pub scope_hint: Option<String>,
    /// New identifier name (validated per `LANGUAGE_SPEC.md §2.4`).
    pub new_name: String,
    /// Optional sibling files for cross-file reference discovery (optional; defaults to single file).
    pub peer_files: Vec<PeerFile>,
    /// Optional explicit target surface.
    pub surface: Option<SurfaceTarget>,
}

/// Parameters for `change_type` (`SEMANTIC_EDITING.md` §4.3`).
#[derive(Clone, Debug)]
pub struct ChangeTypeParams {
    /// Target file workspace-relative path.
    pub path: String,
    /// Target file UTF-8 source text.
    pub source: String,
    /// Target symbol path/name:
    /// - function param: `"fn_name::param_name"` or `"param_name"`
    /// - function return type: `"fn_name->return"` or `"fn_name::return"`
    /// - struct field: `"StructName::field_name"`
    /// - const: `"CONST_NAME"`
    /// - type alias: `"AliasName"`
    /// - local let binding: `"fn_name::local_name"`
    pub target: String,
    /// New Nexa type expression (parsed & validated in Compact and Pro surfaces).
    pub new_type: String,
    /// Optional sibling files for cross-file type-compatibility check.
    pub peer_files: Vec<PeerFile>,
    /// Optional explicit target surface.
    pub surface: Option<SurfaceTarget>,
}

/// Parameters for `extract_function` (`SEMANTIC_EDITING.md` §4.5`).
#[derive(Clone, Debug)]
pub struct ExtractFunctionParams {
    /// Target file workspace-relative path.
    pub path: String,
    /// Target file UTF-8 source text.
    pub source: String,
    /// Inclusive UTF-8 byte offset start of slice to extract.
    pub start_byte: usize,
    /// Exclusive UTF-8 byte offset end of slice to extract.
    pub end_byte: usize,
    /// Name of the newly extracted function.
    pub new_fn_name: String,
    /// Whether the extracted function is `pub` (default `false`).
    pub is_public: bool,
    /// Optional explicit target surface (`compact` | `pro` | `mixed`).
    pub surface: Option<SurfaceTarget>,
}

/// Executes `rename_symbol` (`SEMANTIC_EDITING.md` §4.2).
///
/// Performs lexical-scope & symbol-table-aware renaming across declarations, resolved
/// references, calls, type annotations, struct field accesses, and shorthand struct
/// literals/patterns. NEVER mutates comments, string literals, or unrelated identifiers
/// sharing the same spelling in a different lexical scope.
pub fn rename_symbol(params: &RenameSymbolParams) -> Result<EditPlan, EditError> {
    let file_id = FileId(0);
    let target_surface = params
        .surface
        .map(SurfaceTarget::to_style)
        .unwrap_or(SurfaceStyle::Mixed);
    let before = LosslessSourceIndex::build(file_id, &params.source, Some(target_surface));
    if !before.is_clean_parse() {
        return Err(EditError::invalid_request(format!(
            "target file `{}` must parse cleanly before rename_symbol",
            params.path
        )));
    }

    // Validate new identifier per LANGUAGE_SPEC.md §2.4 (Unicode XID, NFC, no bidi, not keyword, not `_`).
    validate_identifier(&params.new_name)?;

    let effective_surface = params
        .surface
        .unwrap_or_else(|| SurfaceTarget::from_style(before.detected_surface));

    // Run real `nexa-sema` semantic analysis on the target file + optional peer files.
    let (model, target_fid, diags_before) = run_sema_single_file(
        &params.path,
        &params.source,
        effective_surface.to_style(),
        &params.peer_files,
    );
    if diags_before.iter().any(|d| d.severity == "error") {
        return Err(EditError::invalid_request(format!(
            "target file `{}` has semantic errors that must be resolved before rename_symbol",
            params.path
        )));
    }

    // Resolve the target symbol identity precisely in `SemanticModel`.
    let resolved = resolve_rename_target(&model, target_fid, &before, params)?;

    // Refuse builtin symbols (`SEMANTIC_EDITING.md` §4.2).
    if resolved.is_builtin {
        return Err(EditError::tier3_blocked(
            format!("cannot rename builtin symbol `{}`", resolved.old_name),
            None,
        ));
    }

    // Hard-block FFI / `extern "C"` / `#[repr(C)]` renames as Tier 3 (`SEMANTIC_EDITING.md §4.2, §6`).
    if resolved.is_ffi {
        let details = crate::schema::JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                crate::schema::JsonValue::Str(Adr0034GateStatus::BlockedT3.as_str().into()),
            ),
            (
                "tier3_reasons".into(),
                crate::schema::JsonValue::Array(vec![crate::schema::JsonValue::Str(
                    "t3_ffi_extern_symbol_rename".into(),
                )]),
            ),
        ])
        .to_canonical_string();
        return Err(EditError::tier3_blocked(
            format!(
                "renaming FFI/extern symbol `{}` is hard-blocked as Tier 3 (ABI break)",
                resolved.old_name
            ),
            Some(details),
        ));
    }

    // If old_name == new_name -> deterministic no-op plan (still T2).
    if resolved.old_name == params.new_name {
        return build_single_file_plan(
            "rename_symbol",
            &params.path,
            &before,
            &params.source,
            &[],
            Vec::new(),
            before.sha256.clone(),
            before.sha256.clone(),
            true,
            diags_before.clone(),
            diags_before,
            vec![resolved.canonical_id],
            EditTier::T2,
            Vec::new(),
            Vec::new(),
            effective_surface.to_style(),
            format!(
                "rename `{}` -> `{}` is a no-op",
                resolved.old_name, params.new_name
            ),
        );
    }

    // Collect exact identifier byte spans (and shorthand expansions!) using AST + SemanticModel + Lexer verification.
    let patches = collect_rename_patches(&before, &model, target_fid, &resolved, &params.new_name)?;
    if patches.is_empty() {
        return Err(EditError::symbol_not_found(format!(
            "no renameable identifier spans found for `{}` in `{}`",
            params.qualified_name, params.path
        )));
    }

    let patched = apply_byte_patches(&params.source, &patches, before.line_ending)?;

    // Verify 100% comment conservation (zero comments mutated!).
    let comment_report = verify_comment_conservation(&before, &patched.new_source, file_id, &[]);
    if !comment_report.preserved {
        return Err(EditError::invalid_proposal(format!(
            "rename_symbol violated comment conservation: {:?}",
            comment_report.missing_comments
        )));
    }

    // Verify post-edit parses cleanly AND re-runs `nexa-sema` with ZERO introduced errors (collision check!).
    let after_idx = LosslessSourceIndex::build(
        file_id,
        &patched.new_source,
        Some(effective_surface.to_style()),
    );
    if !after_idx.is_clean_parse() {
        let first = after_idx
            .parse_diagnostics
            .iter()
            .find(|d| d.severity == nexa_diag::Severity::Error)
            .map(|d| format!("{}: {}", d.code, d.message))
            .unwrap_or_else(|| "parse error".to_string());
        return Err(EditError::invalid_request(format!(
            "rename `{}` -> `{}` produces invalid syntax in `{}`: {first}",
            resolved.old_name, params.new_name, params.path
        )));
    }

    let (_after_model, _, diags_after) = run_sema_single_file(
        &params.path,
        &patched.new_source,
        effective_surface.to_style(),
        &params.peer_files,
    );
    let introduced = diff_introduced_diagnostics(&diags_before, &diags_after);
    if !introduced.is_empty() {
        return Err(EditError::invalid_request(format!(
            "rename `{}` -> `{}` rejected: symbol collision or new semantic error ({})",
            resolved.old_name,
            params.new_name,
            introduced
                .iter()
                .map(|d| format!("{}: {}", d.code, d.message))
                .collect::<Vec<_>>()
                .join("; ")
        )));
    }

    // Check ADR-0034 Core fence & ADR-0009 T3 security-sensitive gates on the renamed symbol!
    let mut core_flags = Vec::new();
    let mut tier3_reasons = Vec::new();
    if resolved.touches_core_state_or_handler {
        core_flags.push("core_fence:rename_ui_state_or_handler".to_string());
    }
    if is_tier3_security_identifier(&resolved.old_name)
        || is_tier3_security_identifier(&params.new_name)
    {
        tier3_reasons.push(format!(
            "t3_security_sensitive:{}:{}",
            resolved.old_name, params.new_name
        ));
    }

    let mut affected = vec![resolved.canonical_id.clone()];
    if let Some(owner) = &resolved.owner_name {
        affected.push(owner.clone());
    }
    affected.sort();
    affected.dedup();

    build_single_file_plan(
        "rename_symbol",
        &params.path,
        &before,
        &patched.new_source,
        &[],
        patched.applied_edits,
        patched.preimage_sha256,
        patched.postimage_sha256,
        patched.inverse_verified,
        diags_before,
        diags_after,
        affected,
        EditTier::T2,
        core_flags,
        tier3_reasons,
        effective_surface.to_style(),
        format!(
            "renamed `{}` -> `{}` across {} lexical reference site(s), preserving 100% of {} comment(s)",
            resolved.old_name,
            params.new_name,
            patches.len(),
            comment_report.comments_before
        ),
    )
}

/// Executes `change_type` (`SEMANTIC_EDITING.md` §4.3).
///
/// - Ordinary compatible primitive/struct type change -> `T2` (requires explicit approval).
/// - Ownership / `State` / partial-move / async / retained Core fence (`E0920`, `E0601`, `E0603`,
///   `E0801`, `E04xx`, `E05xx`) -> fails closed with `AGT_CORE_WRITE_GATED`.
/// - FFI / `extern "C"` / `#[repr(C)]` / raw pointer / `unsafe` -> fails hard with `AGT_TIER3_BLOCKED`.
pub fn change_type(params: &ChangeTypeParams) -> Result<EditPlan, EditError> {
    let file_id = FileId(0);
    let target_surface = params
        .surface
        .map(SurfaceTarget::to_style)
        .unwrap_or(SurfaceStyle::Mixed);
    let before = LosslessSourceIndex::build(file_id, &params.source, Some(target_surface));
    if !before.is_clean_parse() {
        return Err(EditError::invalid_request(format!(
            "target file `{}` must parse cleanly before change_type",
            params.path
        )));
    }
    let effective_surface = params
        .surface
        .unwrap_or_else(|| SurfaceTarget::from_style(before.detected_surface));

    // Validate new_type parses cleanly in target surface!
    let parsed_new_ty = validate_type_syntax(file_id, &params.new_type, effective_surface)?;
    let new_ty_str = params.new_type.trim().to_string();

    // Check T3 hard-block on `unsafe`/raw pointers/security-sensitive new type text.
    let mut tier3_reasons = detect_tier3_in_code(file_id, &new_ty_str);
    if matches!(parsed_new_ty.kind, TypeKind::Pointer { .. }) {
        tier3_reasons.push("t3_raw_pointer_type".to_string());
    }

    let (model, target_fid, diags_before) = run_sema_single_file(
        &params.path,
        &params.source,
        effective_surface.to_style(),
        &params.peer_files,
    );

    // Locate exact type annotation span & old type in AST + SemanticModel.
    let target_loc = locate_type_annotation(&before, &model, target_fid, &params.target)?;

    // Hard-block T3 on FFI / extern / `#[repr(C)]` / raw pointer / security-sensitive target!
    if target_loc.is_ffi_or_extern
        || is_tier3_security_identifier(&target_loc.symbol_name)
        || !tier3_reasons.is_empty()
    {
        let mut reasons = tier3_reasons;
        if target_loc.is_ffi_or_extern {
            reasons.push("t3_ffi_extern_or_repr_c_type".to_string());
        }
        if is_tier3_security_identifier(&target_loc.symbol_name) {
            reasons.push(format!("t3_security_sensitive:{}", target_loc.symbol_name));
        }
        reasons.sort();
        reasons.dedup();
        let details = crate::schema::JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                crate::schema::JsonValue::Str(Adr0034GateStatus::BlockedT3.as_str().into()),
            ),
            (
                "tier3_reasons".into(),
                crate::schema::JsonValue::Array(
                    reasons
                        .iter()
                        .cloned()
                        .map(crate::schema::JsonValue::Str)
                        .collect(),
                ),
            ),
        ])
        .to_canonical_string();
        return Err(EditError::tier3_blocked(
            format!(
                "change_type on `{}` is hard-blocked by ADR-0009 Tier 3 policy: {}",
                params.target,
                reasons.join(", ")
            ),
            Some(details),
        ));
    }

    // ADR-0034 Core ownership gate checks on old type, new type, and enclosing function!
    let mut core_flags = Vec::new();
    let mut old_ty_flags = Vec::new();
    let mut new_ty_flags = Vec::new();
    if let Some(old_ty_ast) = &target_loc.old_ty_ast {
        scan_type_for_core_fence(old_ty_ast, &mut old_ty_flags);
    } else {
        let probe_old = match effective_surface {
            SurfaceTarget::Pro => format!(
                "fn nexa_probe(borrow x: {}) -> I32 {{ return 0; }}",
                target_loc.old_ty_text
            ),
            SurfaceTarget::Compact | SurfaceTarget::Mixed => {
                format!(
                    "fn nexa_probe(x: {}) -> I32 {{ 0 }}",
                    target_loc.old_ty_text
                )
            }
        };
        let p = nexa_parser::parse(file_id, &probe_old, effective_surface.to_ast_surface());
        if let Some(Item {
            kind: ItemKind::Function(f),
            ..
        }) = p.program.items.first()
            && let Some(r) = &f.return_type
        {
            scan_type_for_core_fence(r, &mut old_ty_flags);
        }
    }
    scan_type_for_core_fence(&parsed_new_ty, &mut new_ty_flags);

    // Check semantic ownership/Core-fence properties on old & new types:
    // Non-Copy `State`, enum ownership, partial moves, `borrow`/`mut`/`take` ownership mode changes,
    // `Shared`/`Mutex`/`RefCell`/`LocalCell`/`Box` are ALL Core-gated fail-closed!
    for f in old_ty_flags.iter().chain(new_ty_flags.iter()) {
        core_flags.push(f.clone());
    }
    if target_loc.is_ffi_or_extern {
        core_flags.push("core_fence:extern_ffi".to_string());
    }
    if let Some(fn_sym) = target_loc.enclosing_fn_sym
        && let Some(fn_analysis) = model.functions.get(&fn_sym)
    {
        core_flags.extend(inspect_fn_analysis_core_fence(&model, fn_sym, fn_analysis));
    }
    if type_text_is_ownership_sensitive(&target_loc.old_ty_text)
        || type_text_is_ownership_sensitive(&new_ty_str)
    {
        core_flags.push(format!(
            "core_fence:ownership_sensitive_type_change:{}->{}",
            target_loc.old_ty_text, new_ty_str
        ));
    }
    if is_non_copy_or_enum_in_model(&model, &target_loc.old_ty_text)
        || is_non_copy_or_enum_in_model(&model, &new_ty_str)
    {
        core_flags.push("core_fence:non_copy_or_enum_ownership_change".to_string());
    }

    // If Core fence is ALREADY triggered on old/new type or target function, fail closed immediately!
    core_flags.sort();
    core_flags.dedup();
    if !core_flags.is_empty()
        || diags_before
            .iter()
            .any(|d| is_core_fence_diag_code(&d.code))
    {
        let details = crate::schema::JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                crate::schema::JsonValue::Str(Adr0034GateStatus::GatedByCoreFence.as_str().into()),
            ),
            (
                "core_gate_flags".into(),
                crate::schema::JsonValue::Array(
                    core_flags
                        .iter()
                        .cloned()
                        .map(crate::schema::JsonValue::Str)
                        .collect(),
                ),
            ),
        ])
        .to_canonical_string();
        return Err(EditError::core_write_gated(
            format!(
                "change_type `{}` -> `{}` refused fail-closed by ADR-0034 Core ownership fence: {}",
                params.target,
                new_ty_str,
                core_flags.join(", ")
            ),
            Some(details),
        ));
    }

    // Build localized byte patch replacing ONLY the type annotation span (never touching comments/formatting!).
    let patch = if let Some((start, end)) = target_loc.replace_span {
        BytePatch {
            start_byte: start,
            end_byte: end,
            expected_old_text: params.source[start..end].to_string(),
            new_text: new_ty_str.clone(),
            reason: format!("change type of `{}` to `{new_ty_str}`", params.target),
        }
    } else if let Some(insert_after) = target_loc.insert_colon_after {
        BytePatch::insert_at(
            insert_after,
            format!(": {new_ty_str}"),
            format!(
                "annotate Compact binding `{}` with `: {new_ty_str}`",
                params.target
            ),
        )
    } else {
        return Err(EditError::invalid_request(format!(
            "could not determine type span for `{}`",
            params.target
        )));
    };

    let patched = apply_byte_patches(&params.source, &[patch], before.line_ending)?;
    let comment_report = verify_comment_conservation(&before, &patched.new_source, file_id, &[]);
    if !comment_report.preserved {
        return Err(EditError::invalid_proposal(
            "change_type violated comment conservation",
        ));
    }

    // Re-parse & run full `nexa-sema` on modified source!
    let after_idx = LosslessSourceIndex::build(
        file_id,
        &patched.new_source,
        Some(effective_surface.to_style()),
    );
    if !after_idx.is_clean_parse() {
        let first = after_idx
            .parse_diagnostics
            .iter()
            .find(|d| d.severity == nexa_diag::Severity::Error)
            .map(|d| format!("{}: {}", d.code, d.message))
            .unwrap_or_else(|| "parse error".to_string());
        return Err(EditError::invalid_request(format!(
            "new type `{new_ty_str}` breaks syntax of `{}`: {first}",
            params.path
        )));
    }

    let (_after_model, _, diags_after) = run_sema_single_file(
        &params.path,
        &patched.new_source,
        effective_surface.to_style(),
        &params.peer_files,
    );
    let introduced = diff_introduced_diagnostics(&diags_before, &diags_after);

    // If sema re-check introduced ANY ADR-0034 Core ownership fence diagnostic, fail closed!
    let core_diags: Vec<String> = introduced
        .iter()
        .filter(|d| is_core_fence_diag_code(&d.code))
        .map(|d| format!("diag:{}", d.code))
        .collect();
    if !core_diags.is_empty() {
        let details = crate::schema::JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                crate::schema::JsonValue::Str(Adr0034GateStatus::GatedByCoreFence.as_str().into()),
            ),
            (
                "core_gate_flags".into(),
                crate::schema::JsonValue::Array(
                    core_diags
                        .iter()
                        .cloned()
                        .map(crate::schema::JsonValue::Str)
                        .collect(),
                ),
            ),
        ])
        .to_canonical_string();
        return Err(EditError::core_write_gated(
            format!(
                "change_type `{}` -> `{new_ty_str}` triggered ADR-0034 Core ownership fence diagnostics: {}",
                params.target,
                core_diags.join(", ")
            ),
            Some(details),
        ));
    }

    // If sema re-check introduced ANY type error (e.g. caller/callee incompatibility E0201), reject!
    if !introduced.is_empty() {
        return Err(EditError::invalid_request(format!(
            "change_type `{}` -> `{new_ty_str}` rejected by semantic re-check: {}",
            params.target,
            introduced
                .iter()
                .map(|d| format!("{}: {}", d.code, d.message))
                .collect::<Vec<_>>()
                .join("; ")
        )));
    }

    build_single_file_plan(
        "change_type",
        &params.path,
        &before,
        &patched.new_source,
        &[],
        patched.applied_edits,
        patched.preimage_sha256,
        patched.postimage_sha256,
        patched.inverse_verified,
        diags_before,
        diags_after,
        vec![params.target.clone()],
        EditTier::T2,
        Vec::new(),
        Vec::new(),
        effective_surface.to_style(),
        format!(
            "changed type of `{}` from `{}` to `{new_ty_str}` (T2, explicit approval required; 0 introduced diagnostics)",
            params.target, target_loc.old_ty_text
        ),
    )
}

/// Executes `extract_function` (`SEMANTIC_EDITING.md` §4.5).
///
/// Extracts a pure synchronous statement/tail-expression slice with Copy or explicit-borrow
/// inputs into a new helper function in the file's Compact or Pro surface.
/// Refuses fail-closed with `AGT_CORE_WRITE_GATED` on `defer`, `return`/`break`/`continue`/`?`,
/// `.await`/`async`, UI `state`/`view`, non-Copy `State`, partial moves, non-Copy owned moves,
/// or retained `E0920`/`E0601`/`E0603`/`E0801`/`E0411`; refuses `AGT_TIER3_BLOCKED` on `unsafe`/security-sensitive code.
pub fn extract_function(params: &ExtractFunctionParams) -> Result<EditPlan, EditError> {
    let file_id = FileId(0);
    let target_surface = params
        .surface
        .map(SurfaceTarget::to_style)
        .unwrap_or(SurfaceStyle::Mixed);
    let before = LosslessSourceIndex::build(file_id, &params.source, Some(target_surface));
    if !before.is_clean_parse() {
        return Err(EditError::invalid_request(format!(
            "target file `{}` must parse cleanly before extract_function",
            params.path
        )));
    }
    let effective_surface = params
        .surface
        .unwrap_or_else(|| SurfaceTarget::from_style(before.detected_surface));

    // Validate new function identifier per LANGUAGE_SPEC.md §2.4.
    validate_identifier(&params.new_fn_name)?;
    if before.find_item_by_name(&params.new_fn_name).is_some() {
        return Err(EditError::invalid_request(format!(
            "cannot extract function `{}`: symbol already exists in `{}`",
            params.new_fn_name, params.path
        )));
    }

    // Validate UTF-8 byte range.
    before.validate_utf8_range(params.start_byte, params.end_byte)?;
    if params.start_byte >= params.end_byte {
        return Err(EditError::invalid_request(
            "extract_function requires a non-empty byte range",
        ));
    }

    // Reject ranges splitting inside a comment or string/char literal.
    for c in &before.comments {
        let cs = c.span.start.0 as usize;
        let ce = c.span.end.0 as usize;
        if (params.start_byte > cs && params.start_byte < ce)
            || (params.end_byte > cs && params.end_byte < ce)
        {
            return Err(EditError::invalid_request(
                "extract_function range splits inside a comment",
            ));
        }
    }

    let (model, target_fid, diags_before) = run_sema_single_file(
        &params.path,
        &params.source,
        effective_surface.to_style(),
        &params.peer_files_empty(),
    );

    // Refuse UI `component` (state/view/handlers) and `extern` items fail-closed with `AGT_CORE_WRITE_GATED`!
    for item in &before.program.items {
        let is = item.span.start.0 as usize;
        let ie = item.span.end.0 as usize;
        if params.start_byte >= is && params.end_byte <= ie {
            if matches!(item.kind, ItemKind::Component(_)) {
                return Err(EditError::core_write_gated(
                    "extract_function refused fail-closed by ADR-0034 Core ownership fence: core_fence:ui_component_state_or_view",
                    Some("{\"adr0034_gate_status\":\"gated_by_core_fence\",\"core_gate_flags\":[\"core_fence:ui_component_state_or_view\"]}".to_string()),
                ));
            }
            if matches!(item.kind, ItemKind::Extern(_)) {
                return Err(EditError::core_write_gated(
                    "extract_function refused fail-closed by ADR-0034 Core ownership fence: core_fence:extern_ffi",
                    Some("{\"adr0034_gate_status\":\"gated_by_core_fence\",\"core_gate_flags\":[\"core_fence:extern_ffi\"]}".to_string()),
                ));
            }
        }
    }

    // Locate the enclosing top-level synchronous function containing [start_byte, end_byte).
    let enclosing_idx = find_enclosing_function(
        &before.program.items,
        params.start_byte,
        params.end_byte,
    )
    .ok_or_else(|| {
        EditError::invalid_request(format!(
            "extract_function range [{}..{}) does not lie inside a single function body in `{}`",
            params.start_byte, params.end_byte, params.path
        ))
    })?;

    let enclosing_item = &before.program.items[enclosing_idx];
    let ItemKind::Function(enclosing_fn) = &enclosing_item.kind else {
        return Err(EditError::core_write_gated(
            "extract_function is refused on non-function items (e.g., UI components/state/view)",
            None,
        ));
    };

    let enclosing_name = enclosing_fn.name.clone();
    let enclosing_fn_sym = find_fn_symbol_by_span(&model, target_fid, enclosing_item.span);

    // Tier 3 hard-block check on extracted slice AND enclosing function name/body!
    let slice_text = &params.source[params.start_byte..params.end_byte];
    let mut tier3_reasons = detect_tier3_in_code(file_id, slice_text);
    if is_tier3_security_identifier(&enclosing_name)
        || is_tier3_security_identifier(&params.new_fn_name)
    {
        tier3_reasons.push(format!("t3_security_sensitive:{enclosing_name}"));
    }
    if !tier3_reasons.is_empty() {
        tier3_reasons.sort();
        tier3_reasons.dedup();
        let details = crate::schema::JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                crate::schema::JsonValue::Str(Adr0034GateStatus::BlockedT3.as_str().into()),
            ),
            (
                "tier3_reasons".into(),
                crate::schema::JsonValue::Array(
                    tier3_reasons
                        .iter()
                        .cloned()
                        .map(crate::schema::JsonValue::Str)
                        .collect(),
                ),
            ),
        ])
        .to_canonical_string();
        return Err(EditError::tier3_blocked(
            format!(
                "extract_function `{new}` from `{enclosing_name}` is hard-blocked by ADR-0009 Tier 3 policy: {}",
                tier3_reasons.join(", "),
                new = params.new_fn_name
            ),
            Some(details),
        ));
    }

    // ADR-0034 Core ownership fence refusal checks!
    let mut core_flags = Vec::new();
    if enclosing_fn.is_async {
        core_flags.push("core_fence:enclosing_fn_async".to_string());
    }
    let Some(FunctionBody::Block(body_block)) = &enclosing_fn.body else {
        return Err(EditError::invalid_request(
            "extract_function currently requires a braced function body `{ ... }`",
        ));
    };

    // Scan the slice text, enclosing signature, & enclosing FnAnalysis for ADR-0034 Core fences!
    core_flags.extend(detect_core_fence_shapes_in_code(file_id, slice_text));
    for p in &enclosing_fn.params {
        scan_type_for_core_fence(&p.ty, &mut core_flags);
    }
    if let Some(ret) = &enclosing_fn.return_type {
        scan_type_for_core_fence(ret, &mut core_flags);
    }
    if let Some(fn_sym) = enclosing_fn_sym
        && let Some(fn_analysis) = model.functions.get(&fn_sym)
    {
        core_flags.extend(inspect_fn_analysis_core_fence(&model, fn_sym, fn_analysis));
    }
    if diags_before
        .iter()
        .any(|d| is_core_fence_diag_code(&d.code))
    {
        for d in &diags_before {
            if is_core_fence_diag_code(&d.code) {
                core_flags.push(format!("diag:{}", d.code));
            }
        }
    }

    // Check AST statements selected in the slice for `defer`, `return`/`break`/`continue`, `?`, `.await`, `unsafe`, `async`.
    let slice_check = analyze_extract_slice(
        &before,
        &model,
        target_fid,
        enclosing_fn,
        enclosing_fn_sym,
        body_block,
        params.start_byte,
        params.end_byte,
        effective_surface,
        &mut core_flags,
    )?;

    core_flags.extend(slice_check.core_flags);
    core_flags.sort();
    core_flags.dedup();
    if !core_flags.is_empty() {
        let details = crate::schema::JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                crate::schema::JsonValue::Str(Adr0034GateStatus::GatedByCoreFence.as_str().into()),
            ),
            (
                "core_gate_flags".into(),
                crate::schema::JsonValue::Array(
                    core_flags
                        .iter()
                        .cloned()
                        .map(crate::schema::JsonValue::Str)
                        .collect(),
                ),
            ),
        ])
        .to_canonical_string();
        return Err(EditError::core_write_gated(
            format!(
                "extract_function refused fail-closed by ADR-0034 Core ownership fence: {}",
                core_flags.join(", ")
            ),
            Some(details),
        ));
    }

    // Build extracted function body lines (normalizing CRLF and preserving comments INSIDE the slice!).
    let raw_body = slice_check.extracted_body_source.trim();
    let normalized_body = before.line_ending.normalize(raw_body);
    let mut body_lines: Vec<String> = normalized_body
        .split(before.line_ending.as_str())
        .map(|l| l.trim().to_string())
        .collect();
    if let Some((bind_name, _)) = &slice_check.returned_binding {
        let return_line = if effective_surface == SurfaceTarget::Pro {
            format!("return {bind_name};")
        } else {
            bind_name.clone()
        };
        body_lines.push(return_line);
    }

    let indent_unit = &before.indent_unit;
    let rendered_fn = render_extracted_function(
        &params.new_fn_name,
        params.is_public,
        &slice_check.params,
        slice_check.return_type.as_deref(),
        &body_lines,
        effective_surface,
        indent_unit,
    );

    // Build call expression replacing [replace_start..replace_end).
    let arg_names: Vec<String> = slice_check
        .params
        .iter()
        .map(|(n, _, _)| n.clone())
        .collect();
    let call_expr = format!("{}({})", params.new_fn_name, arg_names.join(", "));
    let replacement_call = if let Some((bind_name, bind_ty)) = &slice_check.returned_binding {
        if effective_surface == SurfaceTarget::Pro {
            format!("let {bind_name}: {bind_ty} = {call_expr};")
        } else {
            format!("let {bind_name} = {call_expr}")
        }
    } else if let Some(out_var) = &slice_check.assigned_outer_var {
        format!("{out_var} = {call_expr}")
    } else if slice_check.has_return_value {
        call_expr
    } else {
        format!(
            "{call_expr}{}",
            if effective_surface == SurfaceTarget::Pro {
                ";"
            } else {
                ""
            }
        )
    };

    // Preserve inline comments immediately before/after the replaced slice!
    let replace_start = slice_check.replace_start;
    let replace_end = slice_check.replace_end;

    // Find insertion point for the new extracted function right after `enclosing_item` (preserving comments!).
    let insert_at = before.insertion_offset_after_item(enclosing_idx);
    let eol = before.line_ending.as_str();
    let mut fn_insert_text = String::new();
    if !before.source[..insert_at].is_empty() && !before.source[..insert_at].ends_with(eol) {
        fn_insert_text.push_str(eol);
    }
    fn_insert_text.push_str(eol);
    fn_insert_text.push_str(&rendered_fn);
    fn_insert_text.push_str(eol);

    // Authorized comment relocation: comments strictly inside the extracted slice range move into `rendered_fn`;
    // ALL other comments (above/below/outside) MUST survive verbatim!
    let allowed_moved_comments = vec![(replace_start, replace_end)];

    let mut patches = vec![BytePatch {
        start_byte: replace_start,
        end_byte: replace_end,
        expected_old_text: before.source[replace_start..replace_end].to_string(),
        new_text: replacement_call,
        reason: format!(
            "replace extracted slice with call to `{}`",
            params.new_fn_name
        ),
    }];

    // Only insert the new function if insert_at doesn't collide with replace_end (it never does since enclosing_item ends >= replace_end).
    if insert_at >= replace_end {
        patches.push(BytePatch::insert_at(
            insert_at,
            fn_insert_text,
            format!("insert extracted function `{}`", params.new_fn_name),
        ));
    } else {
        // Edge case: if the slice IS the entire enclosing function, insert right before it instead.
        let ins_before = before.item_leading_comments_start(enclosing_idx);
        let (line_start, _, _) = before.line_bounds(ins_before);
        let mut pre = rendered_fn.clone();
        pre.push_str(eol);
        pre.push_str(eol);
        patches.push(BytePatch::insert_at(
            line_start,
            pre,
            format!("insert extracted function `{}`", params.new_fn_name),
        ));
    }

    let patched = apply_byte_patches(&params.source, &patches, before.line_ending)?;
    let comment_report = verify_comment_conservation(
        &before,
        &patched.new_source,
        file_id,
        &allowed_moved_comments,
    );
    if !comment_report.preserved {
        return Err(EditError::invalid_proposal(format!(
            "extract_function violated comment conservation outside extracted slice: {:?}",
            comment_report.missing_comments
        )));
    }

    // Mandatory `nexa-parser` + `nexa-sema` re-check in memory (MUST introduce ZERO errors!).
    let after_idx = LosslessSourceIndex::build(
        file_id,
        &patched.new_source,
        Some(effective_surface.to_style()),
    );
    if !after_idx.is_clean_parse() {
        let first = after_idx
            .parse_diagnostics
            .iter()
            .find(|d| d.severity == nexa_diag::Severity::Error)
            .map(|d| format!("{}: {}", d.code, d.message))
            .unwrap_or_else(|| "post-extract parse failure".to_string());
        return Err(EditError::invalid_request(format!(
            "extracted function `{}` failed to parse in {} surface: {first}",
            params.new_fn_name,
            effective_surface.to_style().as_str()
        )));
    }

    let (_after_model, _, diags_after) = run_sema_single_file(
        &params.path,
        &patched.new_source,
        effective_surface.to_style(),
        &[],
    );
    let introduced = diff_introduced_diagnostics(&diags_before, &diags_after);
    if !introduced.is_empty() {
        return Err(EditError::invalid_request(format!(
            "extract_function `{}` rejected by semantic re-check: {}",
            params.new_fn_name,
            introduced
                .iter()
                .map(|d| format!("{}: {}", d.code, d.message))
                .collect::<Vec<_>>()
                .join("; ")
        )));
    }

    let mut affected = vec![enclosing_name.clone(), params.new_fn_name.clone()];
    affected.sort();
    affected.dedup();

    build_single_file_plan(
        "extract_function",
        &params.path,
        &before,
        &patched.new_source,
        &allowed_moved_comments,
        patched.applied_edits,
        patched.preimage_sha256,
        patched.postimage_sha256,
        patched.inverse_verified,
        diags_before,
        diags_after,
        affected,
        EditTier::T2,
        Vec::new(),
        Vec::new(),
        effective_surface.to_style(),
        format!(
            "extracted synchronous function `{}` from `{}` with {} explicit Copy/borrow parameter(s) (T2, explicit approval required)",
            params.new_fn_name,
            enclosing_name,
            slice_check.params.len()
        ),
    )
}

impl ExtractFunctionParams {
    fn peer_files_empty(&self) -> Vec<PeerFile> {
        Vec::new()
    }
}

// ---------------------------------------------------------------------------
// Internal helpers for `rename_symbol`, `change_type`, `extract_function`
// ---------------------------------------------------------------------------

fn run_sema_single_file(
    path: &str,
    source: &str,
    surface: SurfaceStyle,
    peer_files: &[PeerFile],
) -> (SemanticModel, FileId, Vec<DiagnosticBrief>) {
    let mut sm = SourceMap::new();
    let target_fid = sm.add_file(path, source);
    let mut units = Vec::with_capacity(1 + peer_files.len());

    for (idx, (p, s)) in peer_files.iter().enumerate() {
        if p == path {
            continue;
        }
        let fid = sm.add_file(p, s);
        let parsed = nexa_parser::parse(fid, s, surface.to_ast_surface());
        units.push(SourceUnit {
            file: fid,
            module_path: derive_module_path(p, idx),
            program: parsed.program,
        });
    }

    let parsed = nexa_parser::parse(target_fid, source, surface.to_ast_surface());
    units.insert(
        0,
        SourceUnit {
            file: target_fid,
            module_path: Vec::new(),
            program: parsed.program,
        },
    );

    let cfg = AnalysisConfig::default();
    let out = analyze_full_with_config(units, &mut sm, surface.to_ast_surface(), &cfg);
    let diags = out
        .diagnostics
        .iter()
        .filter(|d| d.primary_span.map(|s| s.file == target_fid).unwrap_or(true))
        .map(DiagnosticBrief::from_diag)
        .collect();
    (out.model, target_fid, diags)
}

#[derive(Clone, Debug)]
enum RenameTargetKind {
    Symbol(SymbolId),
    StructField {
        struct_def_span: nexa_source::Span,
    },
    LocalOrParamInFn {
        fn_span: nexa_source::Span,
        name: String,
    },
}

#[derive(Clone, Debug)]
struct ResolvedRenameTarget {
    kind: RenameTargetKind,
    old_name: String,
    canonical_id: String,
    owner_name: Option<String>,
    is_builtin: bool,
    is_ffi: bool,
    touches_core_state_or_handler: bool,
}

fn resolve_rename_target(
    model: &SemanticModel,
    target_fid: FileId,
    index: &LosslessSourceIndex,
    params: &RenameSymbolParams,
) -> Result<ResolvedRenameTarget, EditError> {
    let qn = params.qualified_name.trim();
    let parts: Vec<&str> = qn.split("::").map(str::trim).collect();

    // 1. Explicit `symbol_id` lookup (`"sym:N"`).
    if let Some(raw_id) = &params.symbol_id {
        if let Some(num_str) = raw_id.strip_prefix("sym:")
            && let Ok(num) = num_str.parse::<u32>()
        {
            let sid = SymbolId(num);
            if let Some(sym) = model.symbols.symbols().iter().find(|s| s.id == sid) {
                if sym.span.file != target_fid {
                    return Err(EditError::invalid_request(
                        "symbol_id is not defined in target file",
                    ));
                }
                return Ok(make_symbol_rename_target(
                    model, sym.id, &sym.name, &sym.kind, sym.span,
                ));
            }
        }
        return Err(EditError::symbol_not_found(format!(
            "symbol_id `{raw_id}` not found"
        )));
    }

    // 2. Check builtin names explicitly so callers get a clear refusal!
    let last_part = parts.last().copied().unwrap_or(qn);
    let builtin_names = [
        "String", "str", "Vec", "Option", "Result", "State", "Column", "Row", "Text", "Button",
        "List", "I8", "I16", "I32", "I64", "I128", "Isize", "U8", "U16", "U32", "U64", "U128",
        "Usize", "F32", "F64", "Bool", "Char", "print", "assert",
    ];
    if (parts.len() == 1 && builtin_names.contains(&last_part))
        && index.find_item_by_name(last_part).is_none()
    {
        // Could still be a local variable named e.g. `str` or `result` in a function body; check locals first!
        let local_exists = model.symbols.symbols().iter().any(|s| {
            s.span.file == target_fid
                && s.name == last_part
                && matches!(s.kind, SymbolKind::Local { .. } | SymbolKind::Param { .. })
        });
        if !local_exists {
            return Ok(ResolvedRenameTarget {
                kind: RenameTargetKind::Symbol(SymbolId(0)),
                old_name: last_part.to_string(),
                canonical_id: format!("builtin:{last_part}"),
                owner_name: None,
                is_builtin: true,
                is_ffi: false,
                touches_core_state_or_handler: false,
            });
        }
    }

    // 3. Struct field rename: `"Point::x"` (2 segments) or `scope_hint == Some("Point")` + `qualified_name == "x"`.
    let field_owner_and_name: Option<(&str, &str)> = if parts.len() == 2 {
        Some((parts[0], parts[1]))
    } else if let Some(scope) = &params.scope_hint {
        if let Some(struct_name) = scope.strip_prefix("struct:") {
            Some((struct_name.trim(), last_part))
        } else {
            None
        }
    } else {
        None
    };

    if let Some((owner, field_name)) = field_owner_and_name {
        // Check if `owner` is a struct in this file AND `field_name` is a field on it!
        for item in &index.program.items {
            if let ItemKind::Struct(s) = &item.kind
                && s.name == owner
                && let Some(field) = s.fields.iter().find(|f| f.name == field_name)
            {
                let touches_core = type_is_core_state_or_handler(&field.ty);
                let is_ffi = item
                    .attributes
                    .iter()
                    .any(|a| a.path.display_name() == "repr");
                return Ok(ResolvedRenameTarget {
                    kind: RenameTargetKind::StructField {
                        struct_def_span: item.span,
                    },
                    old_name: field_name.to_string(),
                    canonical_id: format!("field:{owner}::{field_name}"),
                    owner_name: Some(owner.to_string()),
                    is_builtin: false,
                    is_ffi,
                    touches_core_state_or_handler: touches_core,
                });
            }
        }
        // Check if `owner` is a function and `field_name` is a local/param inside that function!
        for item in &index.program.items {
            if let ItemKind::Function(f) = &item.kind
                && f.name == owner
            {
                if let Some(sym) = model.symbols.symbols().iter().find(|s| {
                    s.span.file == target_fid
                        && s.name == field_name
                        && s.span.start.0 >= item.span.start.0
                        && s.span.end.0 <= item.span.end.0
                }) {
                    return Ok(make_symbol_rename_target(
                        model, sym.id, &sym.name, &sym.kind, sym.span,
                    ));
                }
                if body_has_local_named(f, field_name) {
                    return Ok(ResolvedRenameTarget {
                        kind: RenameTargetKind::LocalOrParamInFn {
                            fn_span: item.span,
                            name: field_name.to_string(),
                        },
                        old_name: field_name.to_string(),
                        canonical_id: format!("local:{owner}::{field_name}"),
                        owner_name: Some(owner.to_string()),
                        is_builtin: false,
                        is_ffi: false,
                        touches_core_state_or_handler: false,
                    });
                }
            }
        }
    }

    // 4. Top-level symbol in target file (function, struct, enum, trait, const, type alias, component).
    for sym in model.symbols.symbols() {
        if sym.span.file == target_fid
            && sym.name == last_part
            && matches!(
                sym.kind,
                SymbolKind::Function
                    | SymbolKind::Struct
                    | SymbolKind::Enum
                    | SymbolKind::Trait
                    | SymbolKind::TypeAlias
                    | SymbolKind::Const
                    | SymbolKind::ExternFunction
            )
        {
            return Ok(make_symbol_rename_target(
                model, sym.id, &sym.name, &sym.kind, sym.span,
            ));
        }
    }

    // 5. Local variable / parameter by exact scope or unique match in target file.
    let matching_locals: Vec<&nexa_sema::symbols::Symbol> = model
        .symbols
        .symbols()
        .iter()
        .filter(|s| {
            s.span.file == target_fid
                && s.name == last_part
                && matches!(s.kind, SymbolKind::Local { .. } | SymbolKind::Param { .. })
        })
        .collect();
    if matching_locals.len() == 1 {
        let sym = matching_locals[0];
        return Ok(make_symbol_rename_target(
            model, sym.id, &sym.name, &sym.kind, sym.span,
        ));
    }
    if matching_locals.len() > 1
        && let Some(scope) = &params.scope_hint
    {
        for item in &index.program.items {
            if let ItemKind::Function(f) = &item.kind
                && f.name == *scope
            {
                for sym in &matching_locals {
                    if sym.span.start.0 >= item.span.start.0 && sym.span.end.0 <= item.span.end.0 {
                        return Ok(make_symbol_rename_target(
                            model, sym.id, &sym.name, &sym.kind, sym.span,
                        ));
                    }
                }
            }
        }
    }

    // 6. Check if target is an `extern "C"` function inside an `extern "C" { ... }` block!
    for item in &index.program.items {
        if let ItemKind::Extern(ext) = &item.kind
            && ext.functions.iter().any(|ef| ef.name == last_part)
        {
            return Ok(ResolvedRenameTarget {
                kind: RenameTargetKind::LocalOrParamInFn {
                    fn_span: item.span,
                    name: last_part.to_string(),
                },
                old_name: last_part.to_string(),
                canonical_id: format!("extern:{last_part}"),
                owner_name: None,
                is_builtin: false,
                is_ffi: true,
                touches_core_state_or_handler: false,
            });
        }
        if let ItemKind::Component(comp) = &item.kind
            && comp.name == last_part
        {
            return Ok(ResolvedRenameTarget {
                kind: RenameTargetKind::LocalOrParamInFn {
                    fn_span: item.span,
                    name: last_part.to_string(),
                },
                old_name: last_part.to_string(),
                canonical_id: format!("component:{last_part}"),
                owner_name: None,
                is_builtin: false,
                is_ffi: false,
                touches_core_state_or_handler: true,
            });
        }
    }

    Err(EditError::symbol_not_found(format!(
        "symbol `{qn}` not found in `{}`",
        params.path
    )))
}

fn make_symbol_rename_target(
    model: &SemanticModel,
    sid: SymbolId,
    name: &str,
    kind: &SymbolKind,
    span: nexa_source::Span,
) -> ResolvedRenameTarget {
    let is_extern = matches!(kind, SymbolKind::ExternFunction);
    let mut is_ffi = is_extern;
    let mut touches_core = false;

    if let Some(def) = model
        .defs
        .values()
        .find(|d| d.span == span && d.name == name)
    {
        if def.repr_c {
            is_ffi = true;
        }
        for f in &def.fields {
            let ty_s = model.types.display(f.ty);
            if ty_s.contains("State<") || ty_s.contains("Handler<") || ty_s.contains("Shared<") {
                touches_core = true;
            }
        }
    }
    if let Some(sig) = model.signatures.get(&sid) {
        if sig.is_async {
            touches_core = true;
        }
        for p in &sig.params {
            let ty_s = model.types.display(p.ty);
            if ty_s.contains("State<") || ty_s.contains("Handler<") || ty_s.contains("Shared<") {
                touches_core = true;
            }
        }
        if let Some(r) = sig.ret {
            let ty_s = model.types.display(r);
            if ty_s.contains("State<") || ty_s.contains("Handler<") || ty_s.contains("Shared<") {
                touches_core = true;
            }
        }
    }
    if let Some(fn_a) = model.functions.get(&sid) {
        for &ty_id in fn_a.local_types.values() {
            let ty_s = model.types.display(ty_id);
            if ty_s.contains("State<") || ty_s.contains("Handler<") || ty_s.contains("Shared<") {
                touches_core = true;
            }
        }
    }

    ResolvedRenameTarget {
        kind: RenameTargetKind::Symbol(sid),
        old_name: name.to_string(),
        canonical_id: format!("sym:{sid:?}:{name}"),
        owner_name: None,
        is_builtin: false,
        is_ffi,
        touches_core_state_or_handler: touches_core,
    }
}

/// Collects all verified identifier token spans (and shorthand struct literal/pattern expansions!)
/// for `rename_symbol`. Every single edit is verified against `index.tokens` so comments and
/// string literals can NEVER be mutated.
fn collect_rename_patches(
    index: &LosslessSourceIndex,
    model: &SemanticModel,
    target_fid: FileId,
    target: &ResolvedRenameTarget,
    new_name: &str,
) -> Result<Vec<BytePatch>, EditError> {
    let mut patches: Vec<BytePatch> = Vec::new();
    let mut seen_spans: BTreeSet<(usize, usize)> = BTreeSet::new();

    #[allow(clippy::too_many_arguments)]
    fn push_verified_ident(
        index: &LosslessSourceIndex,
        seen_spans: &mut BTreeSet<(usize, usize)>,
        patches: &mut Vec<BytePatch>,
        start: usize,
        end: usize,
        expected: &str,
        replacement: String,
        reason: &str,
    ) {
        if !seen_spans.insert((start, end)) {
            return;
        }
        if verify_identifier_token_at(index, start, end, expected) {
            patches.push(BytePatch {
                start_byte: start,
                end_byte: end,
                expected_old_text: expected.to_string(),
                new_text: replacement,
                reason: reason.to_string(),
            });
        }
    }

    match &target.kind {
        // Case A: Renaming a specific lexical `SymbolId` (function, local variable, parameter, struct, enum, type alias, const).
        RenameTargetKind::Symbol(target_sid) => {
            // 1. Declaration span recorded in SymbolTable (for functions, structs, enums, consts, params, locals).
            if let Some(sym) = model.symbols.symbols().iter().find(|s| s.id == *target_sid) {
                let s = sym.span.start.0 as usize;
                let e = sym.span.end.0 as usize;
                if s < e && index.source.get(s..e) == Some(target.old_name.as_str()) {
                    push_verified_ident(
                        index,
                        &mut seen_spans,
                        &mut patches,
                        s,
                        e,
                        &target.old_name,
                        new_name.to_string(),
                        "rename symbol declaration",
                    );
                } else {
                    // SymbolTable span may be full item/param span; locate exact identifier token inside span.
                    if let Some((id_s, id_e)) =
                        find_first_ident_in_span(index, s, e, &target.old_name)
                    {
                        push_verified_ident(
                            index,
                            &mut seen_spans,
                            &mut patches,
                            id_s,
                            id_e,
                            &target.old_name,
                            new_name.to_string(),
                            "rename symbol declaration",
                        );
                    }
                }
            }

            // 2. If this is a StructDef or EnumDef, locate its AST declaration name & all type/constructor/pattern paths!
            let matched_def: Option<(DefId, NominalKind)> = model
                .defs
                .values()
                .find(|d| d.name == target.old_name && d.span.file == target_fid)
                .map(|d| (d.def, d.kind));

            // Also record all resolved expression `NodeId`s referencing `target_sid` or `matched_def`.
            let mut matched_expr_nodes: BTreeSet<nexa_ast::NodeId> = BTreeSet::new();
            for (&(fid, nid), res) in &model.resolutions {
                if fid != target_fid {
                    continue;
                }
                let is_match = match (res, matched_def) {
                    (Res::Function(s), _)
                    | (Res::ExternFunction(s), _)
                    | (Res::Const(s), _)
                    | (Res::Local(s), _)
                    | (Res::TypeAlias(s), _) => s == target_sid,
                    (Res::Struct(d), Some((md, NominalKind::Struct))) => d == &md,
                    (Res::Enum(d), Some((md, NominalKind::Enum))) => d == &md,
                    _ => false,
                };
                if is_match {
                    matched_expr_nodes.insert(nid);
                }
            }

            for (&(fid, nid), call_target) in &model.call_resolutions {
                if fid != target_fid {
                    continue;
                }
                let is_match = match (call_target, matched_def) {
                    (CallTarget::Function { symbol, .. }, _) => symbol == target_sid,
                    (CallTarget::ExternFunction { symbol }, _) => symbol == target_sid,
                    (CallTarget::Variant { def, .. }, Some((md, NominalKind::Enum))) => *def == md,
                    _ => false,
                };
                if is_match {
                    matched_expr_nodes.insert(nid);
                }
            }

            // 3. Determine whether `target_sid` is a scoped local/param or a top-level item symbol.
            let target_sym_info = model
                .symbols
                .symbols()
                .iter()
                .find(|s| s.id == *target_sid)
                .map(|s| (s.kind.clone(), s.span));
            let target_decl_span: Option<nexa_source::Span> =
                target_sym_info.as_ref().map(|(_, sp)| *sp);
            let is_local_or_param = matches!(
                target_sym_info,
                Some((SymbolKind::Local { .. } | SymbolKind::Param { .. }, _))
            );

            // 4. Walk AST items to find exact spans of matched expressions, type paths, and scoped declarations!
            for item in &index.program.items {
                if is_local_or_param
                    && let Some(sym_span) = target_decl_span
                    && !(item.span.start.0 <= sym_span.start.0 && sym_span.end.0 <= item.span.end.0)
                {
                    continue;
                }
                rename_in_item_for_symbol(
                    index,
                    item,
                    *target_sid,
                    matched_def.map(|(d, _)| d),
                    is_local_or_param,
                    target_decl_span,
                    &target.old_name,
                    new_name,
                    &matched_expr_nodes,
                    &mut seen_spans,
                    &mut patches,
                );
            }

            // 5. If renaming a local/param `x -> new_x`, also handle shorthand struct literals `S { x }` -> `S { x: new_x }`
            //    and shorthand struct patterns `S { x }` -> `S { x: new_x }` inside the owning function!
            if let Some((SymbolKind::Local { .. } | SymbolKind::Param { .. }, sym_span)) =
                target_sym_info
            {
                for item in &index.program.items {
                    if item.span.start.0 <= sym_span.start.0
                        && sym_span.end.0 <= item.span.end.0
                        && let ItemKind::Function(f) = &item.kind
                    {
                        expand_shorthands_for_local_in_fn(
                            index,
                            f,
                            &target.old_name,
                            *target_sid,
                            model,
                            target_fid,
                            new_name,
                            &mut seen_spans,
                            &mut patches,
                        );
                    }
                }
            }
        }

        // Case B: Renaming a struct field (`Point::x` -> `new_x`), including shorthand struct literal & pattern expansion!
        RenameTargetKind::StructField { struct_def_span } => {
            for item in &index.program.items {
                if item.span == *struct_def_span
                    && let ItemKind::Struct(s) = &item.kind
                {
                    if let Some((id_s, id_e)) = find_decl_ident_span_after_keyword(
                        index,
                        item.span.start.0 as usize,
                        item.span.end.0 as usize,
                        &target.old_name,
                    ) {
                        push_verified_ident(
                            index,
                            &mut seen_spans,
                            &mut patches,
                            id_s,
                            id_e,
                            &target.old_name,
                            new_name.to_string(),
                            "rename struct field declaration",
                        );
                    }
                    let _ = s;
                    // Also find exact field declaration token inside struct body `{ ... }`!
                    for tok in &index.tokens {
                        if tok.kind == TokenKind::Identifier
                            && tok.text == target.old_name
                            && tok.span.start.0 > item.span.start.0
                            && tok.span.end.0 <= item.span.end.0
                        {
                            let next_non_ws = next_code_token_after(index, tok.span.end.0 as usize);
                            if matches!(
                                next_non_ws,
                                Some(TokenKind::Colon | TokenKind::Comma | TokenKind::RBrace)
                            ) {
                                push_verified_ident(
                                    index,
                                    &mut seen_spans,
                                    &mut patches,
                                    tok.span.start.0 as usize,
                                    tok.span.end.0 as usize,
                                    &target.old_name,
                                    new_name.to_string(),
                                    "rename struct field declaration",
                                );
                            }
                        }
                    }
                }

                // Walk all expressions & patterns in all items to rename field accesses `p.x`,
                // struct literals `Point { x }` (expanding shorthand -> `Point { new_x: x }`!),
                // and struct patterns `Point { x }` (expanding shorthand -> `Point { new_x: x }`!)!
                rename_struct_field_in_item(
                    index,
                    item,
                    &target.old_name,
                    new_name,
                    &mut seen_spans,
                    &mut patches,
                );
            }
        }

        // Case C: Local/param symbol inside a specific function scope (when SymbolTable didn't attach it).
        RenameTargetKind::LocalOrParamInFn { fn_span, name } => {
            for item in &index.program.items {
                if item.span == *fn_span {
                    if let ItemKind::Component(comp) = &item.kind
                        && comp.name == *name
                    {
                        if let Some((id_s, id_e)) = find_first_ident_in_span(
                            index,
                            item.span.start.0 as usize,
                            item.span.end.0 as usize,
                            name,
                        ) {
                            push_verified_ident(
                                index,
                                &mut seen_spans,
                                &mut patches,
                                id_s,
                                id_e,
                                name,
                                new_name.to_string(),
                                "rename component",
                            );
                        }
                    } else {
                        // Walk tokens strictly inside `item.span` for identifier `name` (never touching comments/strings!).
                        for tok in &index.tokens {
                            if tok.kind == TokenKind::Identifier
                                && tok.text == *name
                                && tok.span.start.0 >= item.span.start.0
                                && tok.span.end.0 <= item.span.end.0
                            {
                                push_verified_ident(
                                    index,
                                    &mut seen_spans,
                                    &mut patches,
                                    tok.span.start.0 as usize,
                                    tok.span.end.0 as usize,
                                    name,
                                    new_name.to_string(),
                                    "rename scoped identifier",
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(patches)
}

#[allow(clippy::too_many_arguments)]
fn rename_in_item_for_symbol(
    index: &LosslessSourceIndex,
    item: &Item,
    target_sid: SymbolId,
    matched_def: Option<DefId>,
    is_local_or_param: bool,
    target_decl_span: Option<nexa_source::Span>,
    old_name: &str,
    new_name: &str,
    matched_expr_nodes: &BTreeSet<nexa_ast::NodeId>,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    // 1. Top-level item declaration header (only when NOT renaming a local/param!).
    if !is_local_or_param
        && let Some(decl_name) = item_declared_name(item)
        && decl_name == old_name
    {
        let matches_kind = match &item.kind {
            ItemKind::Function(_) | ItemKind::Const(_) | ItemKind::TypeAlias(_) => {
                matched_def.is_none()
            }
            ItemKind::Struct(_) => matched_def.is_some(),
            ItemKind::Enum(_) => matched_def.is_some(),
            _ => false,
        };
        if matches_kind
            && let Some((s, e)) = find_first_ident_in_span(
                index,
                item.span.start.0 as usize,
                item.span.end.0 as usize,
                old_name,
            )
            && verify_identifier_token_at(index, s, e, old_name)
            && seen_spans.insert((s, e))
        {
            patches.push(BytePatch {
                start_byte: s,
                end_byte: e,
                expected_old_text: old_name.to_string(),
                new_text: new_name.to_string(),
                reason: format!("rename declaration `{old_name}` -> `{new_name}`"),
            });
        }
    }

    match &item.kind {
        ItemKind::Function(f) => {
            rename_in_function(
                index,
                f,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        ItemKind::Impl(imp) => {
            rename_in_type(
                index,
                &imp.self_type,
                old_name,
                new_name,
                seen_spans,
                patches,
            );
            if let Some(tt) = &imp.trait_type {
                rename_in_type(index, tt, old_name, new_name, seen_spans, patches);
            }
            for m in &imp.items {
                if let nexa_ast::ImplItem::Function(f) = m {
                    rename_in_function(
                        index,
                        f,
                        old_name,
                        new_name,
                        is_local_or_param,
                        target_decl_span,
                        matched_expr_nodes,
                        seen_spans,
                        patches,
                    );
                }
            }
        }
        ItemKind::Struct(s) => {
            for field in &s.fields {
                rename_in_type(index, &field.ty, old_name, new_name, seen_spans, patches);
            }
        }
        ItemKind::Enum(e) => {
            for v in &e.variants {
                for fty in &v.tuple_fields {
                    rename_in_type(index, fty, old_name, new_name, seen_spans, patches);
                }
                for rf in &v.record_fields {
                    rename_in_type(index, &rf.ty, old_name, new_name, seen_spans, patches);
                }
            }
        }
        ItemKind::TypeAlias(ta) => {
            rename_in_type(index, &ta.target, old_name, new_name, seen_spans, patches);
        }
        ItemKind::Const(c) => {
            if let Some(ty) = &c.ty {
                rename_in_type(index, ty, old_name, new_name, seen_spans, patches);
            }
            if let Some(val) = &c.value {
                rename_in_expr(
                    index,
                    val,
                    old_name,
                    new_name,
                    false,
                    None,
                    matched_expr_nodes,
                    seen_spans,
                    patches,
                );
            }
        }
        ItemKind::Component(comp) => {
            for prop in &comp.properties {
                rename_in_type(index, &prop.ty, old_name, new_name, seen_spans, patches);
            }
            if let ComponentBody::Full(full) = &comp.body {
                for m in &full.members {
                    match m {
                        ComponentMember::State(st) => {
                            if let Some(ty) = &st.ty {
                                rename_in_type(index, ty, old_name, new_name, seen_spans, patches);
                            }
                            rename_in_expr(
                                index,
                                &st.initializer,
                                old_name,
                                new_name,
                                false,
                                None,
                                matched_expr_nodes,
                                seen_spans,
                                patches,
                            );
                        }
                        ComponentMember::Let(stmt) => {
                            rename_in_stmt(
                                index,
                                stmt,
                                old_name,
                                new_name,
                                is_local_or_param,
                                target_decl_span,
                                matched_expr_nodes,
                                seen_spans,
                                patches,
                            );
                        }
                        ComponentMember::Hook(h) => {
                            rename_in_block(
                                index,
                                &h.body,
                                old_name,
                                new_name,
                                is_local_or_param,
                                target_decl_span,
                                matched_expr_nodes,
                                seen_spans,
                                patches,
                            );
                        }
                    }
                }
            }
        }
        _ => {}
    }

    let _ = target_sid;
}

#[allow(clippy::too_many_arguments)]
fn rename_in_function(
    index: &LosslessSourceIndex,
    f: &Function,
    old_name: &str,
    new_name: &str,
    is_local_or_param: bool,
    target_decl_span: Option<nexa_source::Span>,
    matched_expr_nodes: &BTreeSet<nexa_ast::NodeId>,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    for p in &f.params {
        rename_in_type(index, &p.ty, old_name, new_name, seen_spans, patches);
        if is_local_or_param {
            rename_in_pattern_decl(
                index,
                &p.pattern,
                old_name,
                new_name,
                target_decl_span,
                seen_spans,
                patches,
            );
        }
    }
    if let Some(ret) = &f.return_type {
        rename_in_type(index, ret, old_name, new_name, seen_spans, patches);
    }
    if let Some(body) = &f.body {
        match body {
            FunctionBody::Block(b) => {
                rename_in_block(
                    index,
                    b,
                    old_name,
                    new_name,
                    is_local_or_param,
                    target_decl_span,
                    matched_expr_nodes,
                    seen_spans,
                    patches,
                );
            }
            FunctionBody::Expression(e) => {
                rename_in_expr(
                    index,
                    e,
                    old_name,
                    new_name,
                    is_local_or_param,
                    target_decl_span,
                    matched_expr_nodes,
                    seen_spans,
                    patches,
                );
            }
        }
    }
}

fn span_overlaps_target_decl(
    pat_span: nexa_source::Span,
    target_decl_span: Option<nexa_source::Span>,
) -> bool {
    let Some(ts) = target_decl_span else {
        return true;
    };
    pat_span.start.0 <= ts.end.0 + 1 && ts.start.0 <= pat_span.end.0 + 1
}

fn rename_in_pattern_decl(
    index: &LosslessSourceIndex,
    pat: &Pattern,
    old_name: &str,
    new_name: &str,
    target_decl_span: Option<nexa_source::Span>,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    if !span_overlaps_target_decl(pat.span, target_decl_span) {
        return;
    }
    match &pat.kind {
        PatternKind::Binding { name, .. } if name == old_name => {
            if let Some((s, e)) = find_first_ident_in_span(
                index,
                pat.span.start.0 as usize,
                pat.span.end.0 as usize,
                old_name,
            ) && verify_identifier_token_at(index, s, e, old_name)
                && seen_spans.insert((s, e))
            {
                patches.push(BytePatch {
                    start_byte: s,
                    end_byte: e,
                    expected_old_text: old_name.to_string(),
                    new_text: new_name.to_string(),
                    reason: format!("rename binding `{old_name}` -> `{new_name}`"),
                });
            }
        }
        PatternKind::Tuple(ps) | PatternKind::Or(ps) => {
            for p in ps {
                rename_in_pattern_decl(
                    index,
                    p,
                    old_name,
                    new_name,
                    target_decl_span,
                    seen_spans,
                    patches,
                );
            }
        }
        PatternKind::Path { payload, .. } => {
            for p in payload {
                rename_in_pattern_decl(
                    index,
                    p,
                    old_name,
                    new_name,
                    target_decl_span,
                    seen_spans,
                    patches,
                );
            }
        }
        PatternKind::Struct { fields, .. } => {
            for f in fields {
                if let Some(p) = &f.pattern {
                    rename_in_pattern_decl(
                        index,
                        p,
                        old_name,
                        new_name,
                        target_decl_span,
                        seen_spans,
                        patches,
                    );
                }
            }
        }
        _ => {}
    }
}

fn rename_in_type(
    index: &LosslessSourceIndex,
    ty: &Type,
    old_name: &str,
    new_name: &str,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    match &ty.kind {
        TypeKind::Path(p) => {
            // Rename matching segment in type path (e.g., `Point` or `geom::Point` -> renames final `Point`).
            if let Some(pos) = p.segments.iter().rposition(|s| s == old_name) {
                let overall_s = p.span.start.0 as usize;
                let overall_e = p.span.end.0 as usize;
                let occurrence = p.segments[..=pos]
                    .iter()
                    .filter(|s| s.as_str() == old_name)
                    .count();
                if let Some((s, e)) =
                    find_nth_ident_in_span(index, overall_s, overall_e, old_name, occurrence)
                    && verify_identifier_token_at(index, s, e, old_name)
                    && seen_spans.insert((s, e))
                {
                    patches.push(BytePatch {
                        start_byte: s,
                        end_byte: e,
                        expected_old_text: old_name.to_string(),
                        new_text: new_name.to_string(),
                        reason: format!("rename type reference `{old_name}` -> `{new_name}`"),
                    });
                }
            }
            for a in &p.generic_args {
                rename_in_type(index, a, old_name, new_name, seen_spans, patches);
            }
        }
        TypeKind::Reference { inner, .. }
        | TypeKind::Pointer { inner, .. }
        | TypeKind::Slice(inner) => {
            rename_in_type(index, inner, old_name, new_name, seen_spans, patches);
        }
        TypeKind::Function {
            params,
            return_type,
        } => {
            for p in params {
                rename_in_type(index, p, old_name, new_name, seen_spans, patches);
            }
            rename_in_type(index, return_type, old_name, new_name, seen_spans, patches);
        }
        TypeKind::Tuple(elems) => {
            for e in elems {
                rename_in_type(index, e, old_name, new_name, seen_spans, patches);
            }
        }
        TypeKind::Array { element, .. } => {
            rename_in_type(index, element, old_name, new_name, seen_spans, patches);
        }
        TypeKind::Never | TypeKind::Error => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn rename_in_block(
    index: &LosslessSourceIndex,
    block: &Block,
    old_name: &str,
    new_name: &str,
    is_local_or_param: bool,
    target_decl_span: Option<nexa_source::Span>,
    matched_expr_nodes: &BTreeSet<nexa_ast::NodeId>,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    for stmt in &block.statements {
        rename_in_stmt(
            index,
            stmt,
            old_name,
            new_name,
            is_local_or_param,
            target_decl_span,
            matched_expr_nodes,
            seen_spans,
            patches,
        );
    }
    if let Some(tail) = &block.tail {
        rename_in_expr(
            index,
            tail,
            old_name,
            new_name,
            is_local_or_param,
            target_decl_span,
            matched_expr_nodes,
            seen_spans,
            patches,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn rename_in_stmt(
    index: &LosslessSourceIndex,
    stmt: &Stmt,
    old_name: &str,
    new_name: &str,
    is_local_or_param: bool,
    target_decl_span: Option<nexa_source::Span>,
    matched_expr_nodes: &BTreeSet<nexa_ast::NodeId>,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    match &stmt.kind {
        StmtKind::Let {
            pattern,
            ty,
            initializer,
            ..
        } => {
            if is_local_or_param {
                rename_in_pattern_decl(
                    index,
                    pattern,
                    old_name,
                    new_name,
                    target_decl_span,
                    seen_spans,
                    patches,
                );
            }
            if let Some(t) = ty {
                rename_in_type(index, t, old_name, new_name, seen_spans, patches);
            }
            rename_in_expr(
                index,
                initializer,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        StmtKind::Const(c) => {
            if !is_local_or_param
                && c.name == old_name
                && let Some((s, e)) = find_first_ident_in_span(
                    index,
                    stmt.span.start.0 as usize,
                    stmt.span.end.0 as usize,
                    old_name,
                )
                && verify_identifier_token_at(index, s, e, old_name)
                && seen_spans.insert((s, e))
            {
                patches.push(BytePatch {
                    start_byte: s,
                    end_byte: e,
                    expected_old_text: old_name.to_string(),
                    new_text: new_name.to_string(),
                    reason: format!("rename local const `{old_name}` -> `{new_name}`"),
                });
            }
            if let Some(t) = &c.ty {
                rename_in_type(index, t, old_name, new_name, seen_spans, patches);
            }
            if let Some(v) = &c.value {
                rename_in_expr(
                    index,
                    v,
                    old_name,
                    new_name,
                    false,
                    None,
                    matched_expr_nodes,
                    seen_spans,
                    patches,
                );
            }
        }
        StmtKind::Expr { expr, .. } | StmtKind::Defer(expr) => {
            rename_in_expr(
                index,
                expr,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        StmtKind::Error => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn rename_in_expr(
    index: &LosslessSourceIndex,
    expr: &Expr,
    old_name: &str,
    new_name: &str,
    is_local_or_param: bool,
    target_decl_span: Option<nexa_source::Span>,
    matched_expr_nodes: &BTreeSet<nexa_ast::NodeId>,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    match &expr.kind {
        ExprKind::Path(p) => {
            if matched_expr_nodes.contains(&expr.id)
                && let Some(last) = p.segments.last()
                && last == old_name
            {
                // Find LAST occurrence of `old_name` inside `p.span` so `math::foo` -> `math::bar`!
                let ps = p.span.start.0 as usize;
                let pe = p.span.end.0 as usize;
                let count = count_idents_in_span(index, ps, pe, old_name);
                if let Some((s, e)) = find_nth_ident_in_span(index, ps, pe, old_name, count)
                    && verify_identifier_token_at(index, s, e, old_name)
                    && seen_spans.insert((s, e))
                {
                    patches.push(BytePatch {
                        start_byte: s,
                        end_byte: e,
                        expected_old_text: old_name.to_string(),
                        new_text: new_name.to_string(),
                        reason: format!("rename resolved path `{old_name}` -> `{new_name}`"),
                    });
                }
            }
        }
        ExprKind::Call { callee, args } => {
            rename_in_expr(
                index,
                callee,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
            for a in args {
                rename_in_expr(
                    index,
                    a,
                    old_name,
                    new_name,
                    is_local_or_param,
                    target_decl_span,
                    matched_expr_nodes,
                    seen_spans,
                    patches,
                );
            }
        }
        ExprKind::Tuple(es) | ExprKind::Array(es) => {
            for e in es {
                rename_in_expr(
                    index,
                    e,
                    old_name,
                    new_name,
                    is_local_or_param,
                    target_decl_span,
                    matched_expr_nodes,
                    seen_spans,
                    patches,
                );
            }
        }
        ExprKind::Struct { path, fields } => {
            // If `Point { ... }` is a struct literal whose path resolves to renamed struct `Point -> Vec2D`,
            // rename `Point` (last segment of `path`) without touching field names!
            if let Some(last) = path.segments.last()
                && last == old_name
                && matched_expr_nodes.contains(&expr.id)
            {
                let ps = path.span.start.0 as usize;
                let pe = path.span.end.0 as usize;
                let count = count_idents_in_span(index, ps, pe, old_name);
                if let Some((s, e)) = find_nth_ident_in_span(index, ps, pe, old_name, count)
                    && verify_identifier_token_at(index, s, e, old_name)
                    && seen_spans.insert((s, e))
                {
                    patches.push(BytePatch {
                        start_byte: s,
                        end_byte: e,
                        expected_old_text: old_name.to_string(),
                        new_text: new_name.to_string(),
                        reason: format!(
                            "rename struct constructor path `{old_name}` -> `{new_name}`"
                        ),
                    });
                }
            }
            for f in fields {
                if f.shorthand {
                    // Shorthand `Point { x }` in Compact surface: if `x` resolves to the renamed symbol,
                    // expand safely to `Point { x: new_name }` OR `Point { new_name }`!
                    if let ExprKind::Path(p) = &f.value.kind
                        && matched_expr_nodes.contains(&f.value.id)
                        && p.segments.last().map(String::as_str) == Some(old_name)
                    {
                        let vs = f.value.span.start.0 as usize;
                        let ve = f.value.span.end.0 as usize;
                        if verify_identifier_token_at(index, vs, ve, old_name)
                            && seen_spans.insert((vs, ve))
                        {
                            if f.name == old_name {
                                // Local var `x` renamed to `new_name` inside `Point { x }` where field is ALSO `x` -> `Point { x: new_name }`!
                                patches.push(BytePatch {
                                    start_byte: vs,
                                    end_byte: ve,
                                    expected_old_text: old_name.to_string(),
                                    new_text: format!("{old_name}: {new_name}"),
                                    reason: format!("expand struct literal shorthand `{old_name}` -> `{old_name}: {new_name}`"),
                                });
                            } else {
                                patches.push(BytePatch {
                                    start_byte: vs,
                                    end_byte: ve,
                                    expected_old_text: old_name.to_string(),
                                    new_text: new_name.to_string(),
                                    reason: format!(
                                        "rename shorthand value `{old_name}` -> `{new_name}`"
                                    ),
                                });
                            }
                        }
                    }
                } else {
                    rename_in_expr(
                        index,
                        &f.value,
                        old_name,
                        new_name,
                        is_local_or_param,
                        target_decl_span,
                        matched_expr_nodes,
                        seen_spans,
                        patches,
                    );
                }
            }
        }
        ExprKind::Field { target, .. }
        | ExprKind::Unary { expr: target, .. }
        | ExprKind::Await(target)
        | ExprKind::Try(target) => {
            rename_in_expr(
                index,
                target,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        ExprKind::Index { target, index: idx } => {
            rename_in_expr(
                index,
                target,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
            rename_in_expr(
                index,
                idx,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        ExprKind::Cast { expr: inner, ty } => {
            rename_in_expr(
                index,
                inner,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
            rename_in_type(index, ty, old_name, new_name, seen_spans, patches);
        }
        ExprKind::Binary { left, right, .. }
        | ExprKind::Assign {
            target: left,
            value: right,
            ..
        }
        | ExprKind::Range {
            start: left,
            end: right,
            ..
        } => {
            rename_in_expr(
                index,
                left,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
            rename_in_expr(
                index,
                right,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        ExprKind::Block(b) | ExprKind::Unsafe(b) => {
            rename_in_block(
                index,
                b,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        ExprKind::Async { block, .. } => {
            rename_in_block(
                index,
                block,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            rename_in_expr(
                index,
                condition,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
            rename_in_block(
                index,
                then_branch,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => rename_in_block(
                        index,
                        b,
                        old_name,
                        new_name,
                        is_local_or_param,
                        target_decl_span,
                        matched_expr_nodes,
                        seen_spans,
                        patches,
                    ),
                    ElseBranch::If(e) => rename_in_expr(
                        index,
                        e,
                        old_name,
                        new_name,
                        is_local_or_param,
                        target_decl_span,
                        matched_expr_nodes,
                        seen_spans,
                        patches,
                    ),
                }
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            rename_in_expr(
                index,
                scrutinee,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
            for arm in arms {
                if is_local_or_param {
                    rename_in_pattern_decl(
                        index,
                        &arm.pattern,
                        old_name,
                        new_name,
                        target_decl_span,
                        seen_spans,
                        patches,
                    );
                }
                if let Some(g) = &arm.guard {
                    rename_in_expr(
                        index,
                        g,
                        old_name,
                        new_name,
                        is_local_or_param,
                        target_decl_span,
                        matched_expr_nodes,
                        seen_spans,
                        patches,
                    );
                }
                rename_in_expr(
                    index,
                    &arm.body,
                    old_name,
                    new_name,
                    is_local_or_param,
                    target_decl_span,
                    matched_expr_nodes,
                    seen_spans,
                    patches,
                );
            }
        }
        ExprKind::While { condition, body } => {
            rename_in_expr(
                index,
                condition,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
            rename_in_block(
                index,
                body,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        ExprKind::Loop { body } => {
            rename_in_block(
                index,
                body,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        ExprKind::For {
            pattern,
            iterator,
            body,
        } => {
            if is_local_or_param {
                rename_in_pattern_decl(
                    index,
                    pattern,
                    old_name,
                    new_name,
                    target_decl_span,
                    seen_spans,
                    patches,
                );
            }
            rename_in_expr(
                index,
                iterator,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
            rename_in_block(
                index,
                body,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        ExprKind::Return(Some(e)) | ExprKind::Break(Some(e)) => {
            rename_in_expr(
                index,
                e,
                old_name,
                new_name,
                is_local_or_param,
                target_decl_span,
                matched_expr_nodes,
                seen_spans,
                patches,
            );
        }
        ExprKind::Closure { params, body, .. } => {
            for p in params {
                if is_local_or_param {
                    rename_in_pattern_decl(
                        index,
                        &p.pattern,
                        old_name,
                        new_name,
                        target_decl_span,
                        seen_spans,
                        patches,
                    );
                }
                if let Some(t) = &p.ty {
                    rename_in_type(index, t, old_name, new_name, seen_spans, patches);
                }
            }
            match body {
                nexa_ast::ClosureBody::Expression(e) => {
                    rename_in_expr(
                        index,
                        e,
                        old_name,
                        new_name,
                        is_local_or_param,
                        target_decl_span,
                        matched_expr_nodes,
                        seen_spans,
                        patches,
                    );
                }
                nexa_ast::ClosureBody::Block(b) => {
                    rename_in_block(
                        index,
                        b,
                        old_name,
                        new_name,
                        is_local_or_param,
                        target_decl_span,
                        matched_expr_nodes,
                        seen_spans,
                        patches,
                    );
                }
            }
        }
        _ => {}
    }
}

/// Expands any Compact shorthand struct literal `Point { x }` or pattern `Point { x }`
/// that binds/uses renamed local/param `old_name` -> `Point { x: new_name }`!
#[allow(clippy::too_many_arguments)]
fn expand_shorthands_for_local_in_fn(
    index: &LosslessSourceIndex,
    f: &Function,
    old_name: &str,
    target_sid: SymbolId,
    model: &SemanticModel,
    target_fid: FileId,
    new_name: &str,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    if let Some(FunctionBody::Block(b)) = &f.body {
        expand_shorthands_in_block(
            index, b, old_name, target_sid, model, target_fid, new_name, seen_spans, patches,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn expand_shorthands_in_block(
    index: &LosslessSourceIndex,
    b: &Block,
    old_name: &str,
    target_sid: SymbolId,
    model: &SemanticModel,
    target_fid: FileId,
    new_name: &str,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    for stmt in &b.statements {
        match &stmt.kind {
            StmtKind::Let {
                pattern,
                initializer,
                ..
            } => {
                expand_shorthands_in_pattern(
                    index, pattern, old_name, target_sid, model, target_fid, new_name, seen_spans,
                    patches,
                );
                expand_shorthands_in_expr(
                    index,
                    initializer,
                    old_name,
                    target_sid,
                    model,
                    target_fid,
                    new_name,
                    seen_spans,
                    patches,
                );
            }
            StmtKind::Expr { expr, .. } | StmtKind::Defer(expr) => {
                expand_shorthands_in_expr(
                    index, expr, old_name, target_sid, model, target_fid, new_name, seen_spans,
                    patches,
                );
            }
            _ => {}
        }
    }
    if let Some(tail) = &b.tail {
        expand_shorthands_in_expr(
            index, tail, old_name, target_sid, model, target_fid, new_name, seen_spans, patches,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn expand_shorthands_in_pattern(
    index: &LosslessSourceIndex,
    pat: &Pattern,
    old_name: &str,
    target_sid: SymbolId,
    model: &SemanticModel,
    target_fid: FileId,
    new_name: &str,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    if let PatternKind::Struct { fields, .. } = &pat.kind {
        for field in fields {
            if field.name == old_name && field.pattern.is_none() {
                let ps = pat.span.start.0 as usize;
                let pe = pat.span.end.0 as usize;
                if let Some((fs, fe)) = find_first_ident_in_span(index, ps, pe, old_name) {
                    let bound_sym = model.pattern_field_bindings.iter().find_map(
                        |((fid, s, e, fname), sid)| {
                            if *fid == target_fid
                                && fname == old_name
                                && (s.saturating_sub(2) as usize) <= fs
                                && fe <= (e.saturating_add(2) as usize)
                            {
                                Some(*sid)
                            } else {
                                None
                            }
                        },
                    );
                    if bound_sym == Some(target_sid)
                        && verify_identifier_token_at(index, fs, fe, old_name)
                        && seen_spans.insert((fs, fe))
                    {
                        patches.push(BytePatch {
                            start_byte: fs,
                            end_byte: fe,
                            expected_old_text: old_name.to_string(),
                            new_text: format!("{old_name}: {new_name}"),
                            reason: format!("expand struct pattern shorthand `{old_name}` -> `{old_name}: {new_name}`"),
                        });
                    }
                }
            } else if let Some(sub) = &field.pattern {
                expand_shorthands_in_pattern(
                    index, sub, old_name, target_sid, model, target_fid, new_name, seen_spans,
                    patches,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn expand_shorthands_in_expr(
    index: &LosslessSourceIndex,
    expr: &Expr,
    old_name: &str,
    target_sid: SymbolId,
    model: &SemanticModel,
    target_fid: FileId,
    new_name: &str,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    match &expr.kind {
        ExprKind::Struct { fields, .. } => {
            for f in fields {
                if f.shorthand && f.name == old_name {
                    if matches!(model.resolutions.get(&(target_fid, f.value.id)), Some(Res::Local(s)) if *s == target_sid)
                    {
                        let vs = f.value.span.start.0 as usize;
                        let ve = f.value.span.end.0 as usize;
                        if verify_identifier_token_at(index, vs, ve, old_name)
                            && seen_spans.insert((vs, ve))
                        {
                            patches.push(BytePatch {
                                start_byte: vs,
                                end_byte: ve,
                                expected_old_text: old_name.to_string(),
                                new_text: format!("{old_name}: {new_name}"),
                                reason: format!("expand struct literal shorthand `{old_name}` -> `{old_name}: {new_name}`"),
                            });
                        }
                    }
                } else {
                    expand_shorthands_in_expr(
                        index, &f.value, old_name, target_sid, model, target_fid, new_name,
                        seen_spans, patches,
                    );
                }
            }
        }
        ExprKind::Block(b) => {
            expand_shorthands_in_block(
                index, b, old_name, target_sid, model, target_fid, new_name, seen_spans, patches,
            );
        }
        ExprKind::Call { callee, args } => {
            expand_shorthands_in_expr(
                index, callee, old_name, target_sid, model, target_fid, new_name, seen_spans,
                patches,
            );
            for a in args {
                expand_shorthands_in_expr(
                    index, a, old_name, target_sid, model, target_fid, new_name, seen_spans,
                    patches,
                );
            }
        }
        _ => {}
    }
}

/// Renames a struct field across struct declarations, `.field` accesses, struct literals (with
/// shorthand expansion `Point { x }` -> `Point { new_x: x }`!), and struct patterns
/// (with shorthand expansion `Point { x }` -> `Point { new_x: x }`!).
fn rename_struct_field_in_item(
    index: &LosslessSourceIndex,
    item: &Item,
    old_field: &str,
    new_field: &str,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    let verify_and_push = |s: usize,
                           e: usize,
                           replacement: String,
                           reason: &str,
                           seen: &mut BTreeSet<(usize, usize)>,
                           out: &mut Vec<BytePatch>| {
        if verify_identifier_token_at(index, s, e, old_field) && seen.insert((s, e)) {
            out.push(BytePatch {
                start_byte: s,
                end_byte: e,
                expected_old_text: old_field.to_string(),
                new_text: replacement,
                reason: reason.to_string(),
            });
        }
    };

    if let ItemKind::Function(f) = &item.kind {
        if let Some(FunctionBody::Block(b)) = &f.body {
            rename_struct_field_in_block(index, b, old_field, new_field, seen_spans, patches);
        } else if let Some(FunctionBody::Expression(e)) = &f.body {
            rename_struct_field_in_expr(index, e, old_field, new_field, seen_spans, patches);
        }
    } else if let ItemKind::Impl(imp) = &item.kind {
        for m in &imp.items {
            if let nexa_ast::ImplItem::Function(f) = m
                && let Some(FunctionBody::Block(b)) = &f.body
            {
                rename_struct_field_in_block(index, b, old_field, new_field, seen_spans, patches);
            }
        }
    } else if let ItemKind::Const(c) = &item.kind
        && let Some(val) = &c.value
    {
        rename_struct_field_in_expr(index, val, old_field, new_field, seen_spans, patches);
    }
    let _ = verify_and_push;
}

fn rename_struct_field_in_block(
    index: &LosslessSourceIndex,
    b: &Block,
    old_field: &str,
    new_field: &str,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    for stmt in &b.statements {
        match &stmt.kind {
            StmtKind::Let {
                pattern,
                initializer,
                ..
            } => {
                rename_struct_field_in_pattern(
                    index, pattern, old_field, new_field, seen_spans, patches,
                );
                rename_struct_field_in_expr(
                    index,
                    initializer,
                    old_field,
                    new_field,
                    seen_spans,
                    patches,
                );
            }
            StmtKind::Expr { expr, .. } | StmtKind::Defer(expr) => {
                rename_struct_field_in_expr(index, expr, old_field, new_field, seen_spans, patches);
            }
            _ => {}
        }
    }
    if let Some(tail) = &b.tail {
        rename_struct_field_in_expr(index, tail, old_field, new_field, seen_spans, patches);
    }
}

fn rename_struct_field_in_pattern(
    index: &LosslessSourceIndex,
    pat: &Pattern,
    old_field: &str,
    new_field: &str,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    if let PatternKind::Struct { fields, .. } = &pat.kind {
        for field in fields {
            if field.name == old_field {
                if let Some(sub) = &field.pattern {
                    // Explicit `Point { x: px }` -> rename field name `x` -> `new_x: px`!
                    let ps = pat.span.start.0 as usize;
                    if let Some((s, e)) =
                        find_first_ident_in_span(index, ps, sub.span.start.0 as usize, old_field)
                        && verify_identifier_token_at(index, s, e, old_field)
                        && seen_spans.insert((s, e))
                    {
                        patches.push(BytePatch {
                            start_byte: s,
                            end_byte: e,
                            expected_old_text: old_field.to_string(),
                            new_text: new_field.to_string(),
                            reason: format!(
                                "rename struct pattern field `{old_field}` -> `{new_field}`"
                            ),
                        });
                    }
                    rename_struct_field_in_pattern(
                        index, sub, old_field, new_field, seen_spans, patches,
                    );
                } else {
                    // Shorthand `Point { x }` -> expand safely to `Point { new_x: x }`!
                    let ps = pat.span.start.0 as usize;
                    let pe = pat.span.end.0 as usize;
                    if let Some((fs, fe)) = find_first_ident_in_span(index, ps, pe, old_field)
                        && verify_identifier_token_at(index, fs, fe, old_field)
                        && seen_spans.insert((fs, fe))
                    {
                        patches.push(BytePatch {
                            start_byte: fs,
                            end_byte: fe,
                            expected_old_text: old_field.to_string(),
                            new_text: format!("{new_field}: {old_field}"),
                            reason: format!("expand struct pattern shorthand `{old_field}` -> `{new_field}: {old_field}`"),
                        });
                    }
                }
            }
        }
    }
}

fn rename_struct_field_in_expr(
    index: &LosslessSourceIndex,
    expr: &Expr,
    old_field: &str,
    new_field: &str,
    seen_spans: &mut BTreeSet<(usize, usize)>,
    patches: &mut Vec<BytePatch>,
) {
    match &expr.kind {
        ExprKind::Field { target, field } => {
            rename_struct_field_in_expr(index, target, old_field, new_field, seen_spans, patches);
            if field == old_field {
                // Locate the identifier token right after `.` inside `expr.span`!
                let es = expr.span.start.0 as usize;
                let ee = expr.span.end.0 as usize;
                if let Some((s, e)) = find_last_ident_in_span(index, es, ee, old_field)
                    && verify_identifier_token_at(index, s, e, old_field)
                    && seen_spans.insert((s, e))
                {
                    patches.push(BytePatch {
                        start_byte: s,
                        end_byte: e,
                        expected_old_text: old_field.to_string(),
                        new_text: new_field.to_string(),
                        reason: format!("rename field access `.{old_field}` -> `.{new_field}`"),
                    });
                }
            }
        }
        ExprKind::Struct { fields, .. } => {
            for f in fields {
                if f.name == old_field {
                    if f.shorthand {
                        // Shorthand `Point { x }` -> expand safely to `Point { new_x: x }`!
                        let vs = f.value.span.start.0 as usize;
                        let ve = f.value.span.end.0 as usize;
                        if verify_identifier_token_at(index, vs, ve, old_field)
                            && seen_spans.insert((vs, ve))
                        {
                            patches.push(BytePatch {
                                start_byte: vs,
                                end_byte: ve,
                                expected_old_text: old_field.to_string(),
                                new_text: format!("{new_field}: {old_field}"),
                                reason: format!("expand struct literal shorthand `{old_field}` -> `{new_field}: {old_field}`"),
                            });
                        }
                    } else {
                        // Explicit `Point { x: expr }` -> rename ONLY field name `x` before `:`!
                        let fs = f.value.span.start.0 as usize;
                        let scan_start = fs.saturating_sub(old_field.len() + 16);
                        let scan_end = (fs + 2).min(index.source.len());
                        if let Some((s, e)) =
                            find_last_ident_in_span(index, scan_start, scan_end, old_field)
                            && verify_identifier_token_at(index, s, e, old_field)
                            && seen_spans.insert((s, e))
                        {
                            patches.push(BytePatch {
                                start_byte: s,
                                end_byte: e,
                                expected_old_text: old_field.to_string(),
                                new_text: new_field.to_string(),
                                reason: format!(
                                    "rename struct literal field `{old_field}` -> `{new_field}`"
                                ),
                            });
                        }
                        rename_struct_field_in_expr(
                            index, &f.value, old_field, new_field, seen_spans, patches,
                        );
                    }
                } else {
                    rename_struct_field_in_expr(
                        index, &f.value, old_field, new_field, seen_spans, patches,
                    );
                }
            }
        }
        ExprKind::Call { callee, args } => {
            rename_struct_field_in_expr(index, callee, old_field, new_field, seen_spans, patches);
            for a in args {
                rename_struct_field_in_expr(index, a, old_field, new_field, seen_spans, patches);
            }
        }
        ExprKind::Tuple(es) | ExprKind::Array(es) => {
            for e in es {
                rename_struct_field_in_expr(index, e, old_field, new_field, seen_spans, patches);
            }
        }
        ExprKind::Block(b) | ExprKind::Unsafe(b) => {
            rename_struct_field_in_block(index, b, old_field, new_field, seen_spans, patches);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            rename_struct_field_in_expr(
                index, condition, old_field, new_field, seen_spans, patches,
            );
            rename_struct_field_in_block(
                index,
                then_branch,
                old_field,
                new_field,
                seen_spans,
                patches,
            );
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => rename_struct_field_in_block(
                        index, b, old_field, new_field, seen_spans, patches,
                    ),
                    ElseBranch::If(e) => rename_struct_field_in_expr(
                        index, e, old_field, new_field, seen_spans, patches,
                    ),
                }
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            rename_struct_field_in_expr(
                index, scrutinee, old_field, new_field, seen_spans, patches,
            );
            for arm in arms {
                rename_struct_field_in_pattern(
                    index,
                    &arm.pattern,
                    old_field,
                    new_field,
                    seen_spans,
                    patches,
                );
                rename_struct_field_in_expr(
                    index, &arm.body, old_field, new_field, seen_spans, patches,
                );
            }
        }
        ExprKind::Binary { left, right, .. }
        | ExprKind::Assign {
            target: left,
            value: right,
            ..
        } => {
            rename_struct_field_in_expr(index, left, old_field, new_field, seen_spans, patches);
            rename_struct_field_in_expr(index, right, old_field, new_field, seen_spans, patches);
        }
        ExprKind::Return(Some(e)) => {
            rename_struct_field_in_expr(index, e, old_field, new_field, seen_spans, patches);
        }
        _ => {}
    }
}

// --- Helpers for `change_type` ---

struct TypeAnnotationLocation {
    symbol_name: String,
    old_ty_text: String,
    old_ty_ast: Option<Type>,
    replace_span: Option<(usize, usize)>,
    insert_colon_after: Option<usize>,
    enclosing_fn_sym: Option<SymbolId>,
    is_ffi_or_extern: bool,
}

fn locate_type_annotation(
    index: &LosslessSourceIndex,
    model: &SemanticModel,
    target_fid: FileId,
    target: &str,
) -> Result<TypeAnnotationLocation, EditError> {
    let trimmed = target.trim();

    // Case 1: `"fn_name->return"` or `"fn_name::return"`.
    if let Some(fn_name) = trimmed
        .strip_suffix("->return")
        .or_else(|| trimmed.strip_suffix("::return"))
        .map(str::trim)
    {
        for item in &index.program.items {
            if let ItemKind::Function(f) = &item.kind
                && f.name == fn_name
            {
                let fn_sym = find_fn_symbol_by_span(model, target_fid, item.span);
                if let Some(ret) = &f.return_type {
                    let s = ret.span.start.0 as usize;
                    let e = ret.span.end.0 as usize;
                    return Ok(TypeAnnotationLocation {
                        symbol_name: format!("{fn_name}::return"),
                        old_ty_text: index.source[s..e].to_string(),
                        old_ty_ast: Some(ret.clone()),
                        replace_span: Some((s, e)),
                        insert_colon_after: None,
                        enclosing_fn_sym: fn_sym,
                        is_ffi_or_extern: false,
                    });
                }
            }
        }
        // Check `extern "C"` function return type (hard-blocked T3 FFI!).
        for item in &index.program.items {
            if let ItemKind::Extern(ext) = &item.kind
                && let Some(ef) = ext.functions.iter().find(|ef| ef.name == fn_name)
            {
                let s = ef.return_type.span.start.0 as usize;
                let e = ef.return_type.span.end.0 as usize;
                return Ok(TypeAnnotationLocation {
                    symbol_name: format!("extern::{fn_name}::return"),
                    old_ty_text: index.source[s..e].to_string(),
                    old_ty_ast: Some(ef.return_type.clone()),
                    replace_span: Some((s, e)),
                    insert_colon_after: None,
                    enclosing_fn_sym: None,
                    is_ffi_or_extern: true,
                });
            }
        }
        return Err(EditError::symbol_not_found(format!(
            "return type of `{fn_name}` not found"
        )));
    }

    // Case 2: `"Owner::member"` — could be struct field, fn param, or local let binding inside `Owner`!
    if let Some((owner, member)) = trimmed.split_once("::") {
        let owner = owner.trim();
        let member = member.trim();

        // 2a. Struct field `Point::x`.
        for item in &index.program.items {
            if let ItemKind::Struct(s) = &item.kind
                && s.name == owner
                && let Some(field) = s.fields.iter().find(|f| f.name == member)
            {
                let is_ffi = item
                    .attributes
                    .iter()
                    .any(|a| a.path.display_name() == "repr");
                let fs = field.ty.span.start.0 as usize;
                let fe = field.ty.span.end.0 as usize;
                return Ok(TypeAnnotationLocation {
                    symbol_name: format!("{owner}::{member}"),
                    old_ty_text: index.source[fs..fe].to_string(),
                    old_ty_ast: Some(field.ty.clone()),
                    replace_span: Some((fs, fe)),
                    insert_colon_after: None,
                    enclosing_fn_sym: None,
                    is_ffi_or_extern: is_ffi,
                });
            }
        }

        // 2b. Function param `compute::x` OR local `let x` inside `compute`!
        for item in &index.program.items {
            if let ItemKind::Function(f) = &item.kind
                && f.name == owner
            {
                let fn_sym = find_fn_symbol_by_span(model, target_fid, item.span);
                for p in &f.params {
                    if pattern_binds_name(&p.pattern, member) {
                        let ps = p.ty.span.start.0 as usize;
                        let pe = p.ty.span.end.0 as usize;
                        return Ok(TypeAnnotationLocation {
                            symbol_name: format!("{owner}::{member}"),
                            old_ty_text: index.source[ps..pe].to_string(),
                            old_ty_ast: Some(p.ty.clone()),
                            replace_span: Some((ps, pe)),
                            insert_colon_after: None,
                            enclosing_fn_sym: fn_sym,
                            is_ffi_or_extern: false,
                        });
                    }
                }
                if let Some(FunctionBody::Block(b)) = &f.body {
                    for stmt in &b.statements {
                        if let StmtKind::Let { pattern, ty, .. } = &stmt.kind
                            && pattern_binds_name(pattern, member)
                        {
                            if let Some(t) = ty {
                                let ts = t.span.start.0 as usize;
                                let te = t.span.end.0 as usize;
                                return Ok(TypeAnnotationLocation {
                                    symbol_name: format!("{owner}::{member}"),
                                    old_ty_text: index.source[ts..te].to_string(),
                                    old_ty_ast: Some(t.clone()),
                                    replace_span: Some((ts, te)),
                                    insert_colon_after: None,
                                    enclosing_fn_sym: fn_sym,
                                    is_ffi_or_extern: false,
                                });
                            }
                            // Compact inferred `let x = ...` -> insert `: <new_type>` right after pattern!
                            return Ok(TypeAnnotationLocation {
                                symbol_name: format!("{owner}::{member}"),
                                old_ty_text: "<inferred>".to_string(),
                                old_ty_ast: None,
                                replace_span: None,
                                insert_colon_after: Some(pattern.span.end.0 as usize),
                                enclosing_fn_sym: fn_sym,
                                is_ffi_or_extern: false,
                            });
                        }
                    }
                }
            }
        }
    }

    // Case 3: Bare symbol name — const, type alias, function param, or struct field!
    for item in &index.program.items {
        match &item.kind {
            ItemKind::Const(c) if c.name == trimmed => {
                let is_ffi = item
                    .attributes
                    .iter()
                    .any(|a| a.path.display_name() == "repr");
                if let Some(ty) = &c.ty {
                    let ts = ty.span.start.0 as usize;
                    let te = ty.span.end.0 as usize;
                    return Ok(TypeAnnotationLocation {
                        symbol_name: c.name.clone(),
                        old_ty_text: index.source[ts..te].to_string(),
                        old_ty_ast: Some(ty.clone()),
                        replace_span: Some((ts, te)),
                        insert_colon_after: None,
                        enclosing_fn_sym: None,
                        is_ffi_or_extern: is_ffi,
                    });
                }
                return Ok(TypeAnnotationLocation {
                    symbol_name: c.name.clone(),
                    old_ty_text: "<inferred>".to_string(),
                    old_ty_ast: None,
                    replace_span: None,
                    insert_colon_after: Some(
                        item.span.start.0 as usize + "const ".len() + c.name.len(),
                    ),
                    enclosing_fn_sym: None,
                    is_ffi_or_extern: is_ffi,
                });
            }
            ItemKind::TypeAlias(ta) if ta.name == trimmed => {
                let ts = ta.target.span.start.0 as usize;
                let te = ta.target.span.end.0 as usize;
                return Ok(TypeAnnotationLocation {
                    symbol_name: ta.name.clone(),
                    old_ty_text: index.source[ts..te].to_string(),
                    old_ty_ast: Some(ta.target.clone()),
                    replace_span: Some((ts, te)),
                    insert_colon_after: None,
                    enclosing_fn_sym: None,
                    is_ffi_or_extern: false,
                });
            }
            ItemKind::Function(f) => {
                for p in &f.params {
                    if pattern_binds_name(&p.pattern, trimmed) {
                        let fn_sym = find_fn_symbol_by_span(model, target_fid, item.span);
                        let ps = p.ty.span.start.0 as usize;
                        let pe = p.ty.span.end.0 as usize;
                        return Ok(TypeAnnotationLocation {
                            symbol_name: trimmed.to_string(),
                            old_ty_text: index.source[ps..pe].to_string(),
                            old_ty_ast: Some(p.ty.clone()),
                            replace_span: Some((ps, pe)),
                            insert_colon_after: None,
                            enclosing_fn_sym: fn_sym,
                            is_ffi_or_extern: false,
                        });
                    }
                }
            }
            ItemKind::Extern(ext) => {
                for ef in &ext.functions {
                    if ef.name == trimmed {
                        let ts = ef.return_type.span.start.0 as usize;
                        let te = ef.return_type.span.end.0 as usize;
                        return Ok(TypeAnnotationLocation {
                            symbol_name: format!("extern::{}", ef.name),
                            old_ty_text: index.source[ts..te].to_string(),
                            old_ty_ast: Some(ef.return_type.clone()),
                            replace_span: Some((ts, te)),
                            insert_colon_after: None,
                            enclosing_fn_sym: None,
                            is_ffi_or_extern: true,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    Err(EditError::symbol_not_found(format!(
        "type target `{trimmed}` not found in target file (use `fn::param`, `fn->return`, `Struct::field`, `fn::local`, `const`, or `alias`)"
    )))
}

fn type_text_is_ownership_sensitive(ty_text: &str) -> bool {
    let t = ty_text.trim();
    t.starts_with("borrow ")
        || t.starts_with("mut ")
        || t.starts_with("take ")
        || t.contains("State<")
        || t.contains("Shared<")
        || t.contains("Mutex<")
        || t.contains("RefCell<")
        || t.contains("LocalCell<")
        || t.contains("Box<")
        || t.contains("Handler<")
        || t.contains("Secret<")
        || t.starts_with('*')
        || t == "String"
        || t.starts_with("Vec<")
}

fn is_non_copy_or_enum_in_model(model: &SemanticModel, ty_text: &str) -> bool {
    let t = ty_text.trim();
    if t == "String" || t.starts_with("Vec<") || t.starts_with("Box<") {
        return true;
    }
    for def in model.defs.values() {
        if def.name == t && !def.opaque {
            if matches!(def.kind, NominalKind::Enum) && !def.derive_copy {
                return true;
            }
            if matches!(def.kind, NominalKind::Struct) && !def.derive_copy {
                return true;
            }
        }
    }
    false
}

fn type_is_core_state_or_handler(ty: &Type) -> bool {
    let mut flags = Vec::new();
    scan_type_for_core_fence(ty, &mut flags);
    !flags.is_empty()
}

fn pattern_binds_name(pat: &Pattern, name: &str) -> bool {
    match &pat.kind {
        PatternKind::Binding { name: n, .. } => n == name,
        _ => false,
    }
}

fn body_has_local_named(f: &Function, name: &str) -> bool {
    if let Some(FunctionBody::Block(b)) = &f.body {
        for stmt in &b.statements {
            if let StmtKind::Let { pattern, .. } = &stmt.kind
                && pattern_binds_name(pattern, name)
            {
                return true;
            }
        }
    }
    false
}

fn find_fn_symbol_by_span(
    model: &SemanticModel,
    target_fid: FileId,
    fn_span: nexa_source::Span,
) -> Option<SymbolId> {
    model
        .symbols
        .symbols()
        .iter()
        .find(|s| s.span.file == target_fid && s.span == fn_span && s.kind == SymbolKind::Function)
        .map(|s| s.id)
        .or_else(|| {
            model
                .symbols
                .symbols()
                .iter()
                .find(|s| {
                    s.span.file == target_fid
                        && s.kind == SymbolKind::Function
                        && s.span.start.0 >= fn_span.start.0
                        && s.span.end.0 <= fn_span.end.0
                })
                .map(|s| s.id)
        })
}

// --- Helpers for `extract_function` ---

fn find_enclosing_function(items: &[Item], start_byte: usize, end_byte: usize) -> Option<usize> {
    for (idx, item) in items.iter().enumerate() {
        if let ItemKind::Function(f) = &item.kind
            && let Some(FunctionBody::Block(b)) = &f.body
        {
            let bs = b.span.start.0 as usize;
            let be = b.span.end.0 as usize;
            if start_byte >= bs && end_byte <= be {
                return Some(idx);
            }
        }
    }
    None
}

struct ExtractSliceAnalysis {
    extracted_body_source: String,
    replace_start: usize,
    replace_end: usize,
    params: Vec<(String, ParamMode, String)>,
    return_type: Option<String>,
    has_return_value: bool,
    assigned_outer_var: Option<String>,
    returned_binding: Option<(String, String)>,
    core_flags: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
fn analyze_extract_slice(
    index: &LosslessSourceIndex,
    model: &SemanticModel,
    target_fid: FileId,
    enclosing_fn: &Function,
    enclosing_fn_sym: Option<SymbolId>,
    body_block: &Block,
    start_byte: usize,
    end_byte: usize,
    target_surface: SurfaceTarget,
    core_flags: &mut Vec<String>,
) -> Result<ExtractSliceAnalysis, EditError> {
    // 1. Check each top-level statement in `body_block` to see if [start_byte, end_byte) selects
    //    a contiguous slice of statements and/or the block's tail expression.
    let mut selected_stmt_indices: Vec<usize> = Vec::new();
    let mut selected_tail = false;

    for (i, stmt) in body_block.statements.iter().enumerate() {
        let ss = stmt.span.start.0 as usize;
        let se = stmt.span.end.0 as usize;
        // Overlaps the requested byte range?
        if se > start_byte && ss < end_byte {
            if ss >= start_byte && se <= end_byte {
                selected_stmt_indices.push(i);
            } else {
                return Err(EditError::invalid_request(format!(
                    "extract_function range [{start_byte}..{end_byte}) partially cuts through a statement at [{ss}..{se})"
                )));
            }
        }
    }

    if let Some(tail) = &body_block.tail {
        let ts = tail.span.start.0 as usize;
        let te = tail.span.end.0 as usize;
        if te > start_byte && ts < end_byte {
            if ts >= start_byte && te <= end_byte {
                selected_tail = true;
            } else {
                return Err(EditError::invalid_request(format!(
                    "extract_function range [{start_byte}..{end_byte}) partially cuts through tail expression at [{ts}..{te})"
                )));
            }
        }
    }

    if selected_stmt_indices.is_empty() && !selected_tail {
        return Err(EditError::invalid_request(
            "extract_function range does not contain any complete statement or tail expression",
        ));
    }

    // Must be contiguous statements (no gap).
    for pair in selected_stmt_indices.windows(2) {
        if pair[1] != pair[0] + 1 {
            return Err(EditError::invalid_request(
                "extract_function statements must be contiguous",
            ));
        }
    }
    let first_selected_stmt_idx = selected_stmt_indices
        .first()
        .copied()
        .unwrap_or(body_block.statements.len());
    let selected_stmts: Vec<&Stmt> = selected_stmt_indices
        .iter()
        .map(|&i| &body_block.statements[i])
        .collect();

    // 2. Scan selected statements & tail for ADR-0034 Core-fenced control flow (`defer`, `return`, `break`, `continue`, `?`, `.await`, `unsafe`, `async`).
    for stmt in &selected_stmts {
        check_stmt_for_extract_core_fences(stmt, core_flags);
    }
    if selected_tail && let Some(tail) = &body_block.tail {
        check_expr_for_extract_core_fences(tail, core_flags);
    }

    // 3. Collect local names declared BEFORE the slice (enclosing params + prior `let` bindings).
    let mut outer_declared: BTreeMap<String, Option<Type>> = BTreeMap::new();
    let mut param_syms: BTreeMap<String, SymbolId> = BTreeMap::new();
    for p in &enclosing_fn.params {
        if let PatternKind::Binding { name, .. } = &p.pattern.kind {
            outer_declared.insert(name.clone(), Some(p.ty.clone()));
            if let Some(pd) = enclosing_fn_sym
                .and_then(|fs| model.signatures.get(&fs))
                .and_then(|sig| sig.params.iter().find(|pd| pd.name == *name))
            {
                param_syms.insert(name.clone(), pd.symbol);
            }
        }
    }
    for stmt in &body_block.statements[..first_selected_stmt_idx] {
        if let StmtKind::Let { pattern, ty, .. } = &stmt.kind {
            collect_pattern_bindings_with_type(pattern, ty.as_ref(), &mut outer_declared);
        }
    }

    // 4. Collect locals declared INSIDE the slice (so they are NOT treated as inputs!).
    let mut declared_inside: BTreeSet<String> = BTreeSet::new();
    for stmt in &selected_stmts {
        if let StmtKind::Let { pattern, ty, .. } = &stmt.kind {
            collect_pattern_bindings_with_type(pattern, ty.as_ref(), &mut outer_declared);
            for k in collect_pattern_names(pattern) {
                declared_inside.insert(k);
            }
        }
    }

    // 5. Collect free variable reads & assignments inside the slice (in deterministic order!).
    let mut used_vars: Vec<String> = Vec::new();
    let mut used_set: BTreeSet<String> = BTreeSet::new();
    let mut mutated_vars: BTreeSet<String> = BTreeSet::new();

    for stmt in &selected_stmts {
        collect_var_uses_in_stmt(stmt, &mut used_vars, &mut used_set, &mut mutated_vars);
    }
    if selected_tail && let Some(tail) = &body_block.tail {
        collect_var_uses_in_expr(tail, &mut used_vars, &mut used_set, &mut mutated_vars);
    }

    // Check if the slice assigns to an outer local (if so, fail closed unless single simple assignment or Copy mut!).
    let mut assigned_outer_var = None;
    let outer_mutated: Vec<String> = mutated_vars
        .iter()
        .filter(|v| outer_declared.contains_key(*v) && !declared_inside.contains(*v))
        .cloned()
        .collect();
    if outer_mutated.len() == 1 && selected_stmts.len() == 1 && !selected_tail {
        if let StmtKind::Expr { expr, .. } = &selected_stmts[0].kind
            && let ExprKind::Assign { target, .. } = &expr.kind
            && let ExprKind::Path(p) = &target.kind
            && p.segments.len() == 1
        {
            // Mutating an outer local via assignment inside extraction would require a `mut` borrow
            // or returning a value; if outer local is non-Copy -> Core-gated; if Copy, refuse cleanly
            // unless we support returning it directly! Even simpler: returning the assigned value `x = helper(...)`
            // works cleanly in BOTH Compact and Pro!
            assigned_outer_var = Some(outer_mutated[0].clone());
            // Remove `x` from input params if `x` is assigned (not read)!
            used_vars.retain(|v| v != &outer_mutated[0]);
        } else {
            core_flags.push("core_fence:extract_mutates_outer_local".to_string());
        }
    } else if !outer_mutated.is_empty() {
        core_flags.push("core_fence:extract_mutates_multiple_outer_locals".to_string());
    }

    // 6. Resolve exact Copy / explicit-borrow types for EVERY captured outer input!
    let fn_analysis = enclosing_fn_sym.and_then(|s| model.functions.get(&s));
    let mut params: Vec<(String, ParamMode, String)> = Vec::new();

    for var in &used_vars {
        if declared_inside.contains(var) || !outer_declared.contains_key(var) {
            continue;
        }
        let param_mode = if mutated_vars.contains(var) {
            ParamMode::Mut
        } else {
            ParamMode::Borrow
        };

        // Determine exact type text for `var` from AST annotation OR `SemanticModel::functions[fn_sym].local_types`.
        let ast_ty_opt = outer_declared.get(var).and_then(|t| t.as_ref());
        let ty_id_opt: Option<TyId> = param_syms
            .get(var)
            .and_then(|sid| fn_analysis.and_then(|fa| fa.local_types.get(sid).copied()))
            .or_else(|| {
                fn_analysis.and_then(|fa| {
                    fa.local_types.iter().find_map(|(&sym_id, &ty_id)| {
                        let sym = model.symbols.symbols().iter().find(|s| s.id == sym_id)?;
                        if sym.span.file == target_fid
                            && sym.name == *var
                            && sym.span.end.0 <= start_byte as u32
                        {
                            Some(ty_id)
                        } else {
                            None
                        }
                    })
                })
            });

        let (ty_str, is_copy_or_borrow) = if let Some(ast_ty) = ast_ty_opt {
            let s = ast_type_to_source(ast_ty, &index.source, target_surface);
            let is_safe = is_ast_type_copy_or_explicit_borrow(ast_ty);
            (s, is_safe)
        } else if let Some(ty_id) = ty_id_opt {
            let ty = model.types.deep_resolved(ty_id);
            let s = render_sema_ty_for_param(model, ty_id);
            let is_safe = is_sema_ty_copy_or_explicit_borrow(model, &ty);
            (s, is_safe)
        } else {
            core_flags.push(format!("core_fence:unresolved_input_type:{var}"));
            continue;
        };

        if !is_copy_or_borrow || type_text_is_ownership_sensitive(&ty_str) {
            core_flags.push(format!("core_fence:non_copy_or_state_input:{var}:{ty_str}"));
        } else {
            params.push((var.clone(), param_mode, ty_str));
        }
    }

    // 7. Check if code AFTER the selected slice (subsequent statements or `body_block.tail`)
    //    reads any local declared INSIDE the selected slice!
    let mut used_after_slice: BTreeSet<String> = BTreeSet::new();
    if !selected_tail {
        if let Some(&last_idx) = selected_stmt_indices.last() {
            let mut dummy_order = Vec::new();
            let mut dummy_mut = BTreeSet::new();
            for stmt in &body_block.statements[last_idx + 1..] {
                collect_var_uses_in_stmt(
                    stmt,
                    &mut dummy_order,
                    &mut used_after_slice,
                    &mut dummy_mut,
                );
            }
            if let Some(tail) = &body_block.tail {
                collect_var_uses_in_expr(
                    tail,
                    &mut dummy_order,
                    &mut used_after_slice,
                    &mut dummy_mut,
                );
            }
        } else if let Some(tail) = &body_block.tail {
            let mut dummy_order = Vec::new();
            let mut dummy_mut = BTreeSet::new();
            collect_var_uses_in_expr(
                tail,
                &mut dummy_order,
                &mut used_after_slice,
                &mut dummy_mut,
            );
        }
    }

    let live_after_inside: Vec<String> = declared_inside
        .iter()
        .filter(|v| used_after_slice.contains(*v))
        .cloned()
        .collect();

    // If the last selected statement is a simple `let <name> = ...` binding AND `<name>` is used
    // after the slice, we can cleanly return `<name>` from the extracted function and re-bind it at the call site!
    let last_let_binding: Option<(String, Option<Type>)> = if !selected_tail {
        selected_stmts.last().and_then(|s| match &s.kind {
            StmtKind::Let {
                pattern:
                    Pattern {
                        kind: PatternKind::Binding { name, .. },
                        ..
                    },
                ty,
                ..
            } => Some((name.clone(), ty.clone())),
            _ => None,
        })
    } else {
        None
    };

    let mut returned_binding: Option<(String, String)> = None;
    if !live_after_inside.is_empty() {
        if let Some((bind_name, bind_ast_ty)) = &last_let_binding
            && live_after_inside.len() == 1
            && live_after_inside[0] == *bind_name
        {
            let fn_analysis = enclosing_fn_sym.and_then(|s| model.functions.get(&s));
            let ty_id_opt: Option<TyId> = fn_analysis.and_then(|fa| {
                fa.local_types.iter().find_map(|(&sym_id, &ty_id)| {
                    let sym = model.symbols.symbols().iter().find(|s| s.id == sym_id)?;
                    if sym.span.file == target_fid && sym.name == *bind_name {
                        Some(ty_id)
                    } else {
                        None
                    }
                })
            });
            let ty_resolved = if let Some(ast_ty) = bind_ast_ty {
                let s = ast_type_to_source(ast_ty, &index.source, target_surface);
                let safe = is_ast_type_copy_or_explicit_borrow(ast_ty);
                Some((s, safe))
            } else if let Some(ty_id) = ty_id_opt {
                let ty = model.types.deep_resolved(ty_id);
                let s = render_sema_ty_for_return(model, ty_id);
                let safe = is_sema_ty_copy_or_explicit_borrow(model, &ty);
                Some((s, safe))
            } else {
                None
            };
            if let Some((ty_str, safe)) = ty_resolved {
                if !safe || type_text_is_ownership_sensitive(&ty_str) {
                    core_flags.push(format!("core_fence:non_copy_live_out:{bind_name}:{ty_str}"));
                } else {
                    returned_binding = Some((bind_name.clone(), ty_str));
                }
            } else {
                core_flags.push(format!("core_fence:unresolved_live_out_type:{bind_name}"));
            }
        } else {
            for v in &live_after_inside {
                core_flags.push(format!("core_fence:extract_omits_live_binding:{v}"));
            }
        }
    }

    // 8. Determine return type if the extracted slice evaluates to a value!
    let (return_type, has_return_value) = if let Some((_, ref bind_ty)) = returned_binding {
        (Some(bind_ty.clone()), true)
    } else if selected_tail {
        if let Some(tail) = &body_block.tail {
            if let Some(&ty_id) = model.expr_types.get(&(target_fid, tail.id)) {
                let ty = model.types.deep_resolved(ty_id);
                let rendered = render_sema_ty_for_return(model, ty_id);
                if rendered == "()" || matches!(ty, Ty::Unit) {
                    (None, false)
                } else if !is_sema_ty_copy_or_explicit_borrow(model, &ty) {
                    core_flags.push(format!("core_fence:non_copy_return_type:{rendered}"));
                    (Some(rendered), true)
                } else {
                    (Some(rendered), true)
                }
            } else {
                core_flags.push("core_fence:unresolved_extracted_return_type".to_string());
                (None, false)
            }
        } else {
            (None, false)
        }
    } else if assigned_outer_var.is_some() {
        // Infer Copy type of the assigned outer variable!
        let out_name = assigned_outer_var.as_deref().unwrap_or("");
        let out_ty = outer_declared
            .get(out_name)
            .and_then(|t| t.as_ref())
            .map(|t| ast_type_to_source(t, &index.source, target_surface));
        if let Some(t) = out_ty {
            (Some(t), true)
        } else {
            core_flags.push("core_fence:unresolved_assigned_outer_var_type".to_string());
            (None, false)
        }
    } else {
        // Check if last selected statement is a non-semicolon expression statement returning a value!
        let last_is_expr_val = selected_stmts.last().is_some_and(|s| {
            matches!(
                s.kind,
                StmtKind::Expr {
                    has_semicolon: false,
                    ..
                }
            )
        });
        if last_is_expr_val {
            if let Some(last_stmt) = selected_stmts.last()
                && let StmtKind::Expr { expr, .. } = &last_stmt.kind
                && let Some(&ty_id) = model.expr_types.get(&(target_fid, expr.id))
            {
                let ty = model.types.deep_resolved(ty_id);
                let rendered = render_sema_ty_for_return(model, ty_id);
                if !matches!(ty, Ty::Unit) && rendered != "()" {
                    if !is_sema_ty_copy_or_explicit_borrow(model, &ty) {
                        core_flags.push(format!("core_fence:non_copy_expr_return:{rendered}"));
                    }
                    (Some(rendered), true)
                } else {
                    (None, false)
                }
            } else {
                (None, false)
            }
        } else {
            (None, false)
        }
    };

    // 9. Compute exact statement span range `[replace_start..replace_end)` and body source!
    let (replace_start, replace_end, extracted_body_source) = if !selected_stmts.is_empty() {
        let first_span = selected_stmts.first().unwrap().span;
        let last_end = if selected_tail {
            body_block.tail.as_ref().unwrap().span.end.0 as usize
        } else {
            let last_span = selected_stmts.last().unwrap().span;
            let mut le = last_span.end.0 as usize;
            // Include trailing `;` of the last statement if present right after `le`!
            if !selected_tail
                && index.source[le..]
                    .trim_start_matches([' ', '\t'])
                    .starts_with(';')
                && let Some(semi_rel) = index.source[le..].find(';')
            {
                le += semi_rel + 1;
            }
            le
        };
        let rs = first_span.start.0 as usize;
        let re = last_end;
        (rs, re, index.source[rs..re].to_string())
    } else if selected_tail && let Some(tail) = &body_block.tail {
        let ts = tail.span.start.0 as usize;
        let te = tail.span.end.0 as usize;
        (ts, te, index.source[ts..te].to_string())
    } else {
        return Err(EditError::invalid_request(
            "no statements selected for extraction",
        ));
    };

    Ok(ExtractSliceAnalysis {
        extracted_body_source,
        replace_start,
        replace_end,
        params,
        return_type,
        has_return_value,
        assigned_outer_var,
        returned_binding,
        core_flags: Vec::new(),
    })
}

fn check_stmt_for_extract_core_fences(stmt: &Stmt, flags: &mut Vec<String>) {
    match &stmt.kind {
        StmtKind::Defer(_) => flags.push("core_fence:extract_contains_defer".to_string()),
        StmtKind::Expr { expr, .. } => check_expr_for_extract_core_fences(expr, flags),
        StmtKind::Let { initializer, .. } => check_expr_for_extract_core_fences(initializer, flags),
        StmtKind::Const(c) => {
            if let Some(v) = &c.value {
                check_expr_for_extract_core_fences(v, flags);
            }
        }
        StmtKind::Error => {}
    }
}

fn check_expr_for_extract_core_fences(expr: &Expr, flags: &mut Vec<String>) {
    match &expr.kind {
        ExprKind::Return(_) => flags.push("core_fence:extract_contains_return".to_string()),
        ExprKind::Break(_) => flags.push("core_fence:extract_contains_break".to_string()),
        ExprKind::Continue => flags.push("core_fence:extract_contains_continue".to_string()),
        ExprKind::Try(_) => flags.push("core_fence:extract_contains_try_operator".to_string()),
        ExprKind::Await(_) => flags.push("core_fence:extract_contains_await".to_string()),
        ExprKind::Async { .. } => flags.push("core_fence:extract_contains_async_block".to_string()),
        ExprKind::Unsafe(_) => flags.push("core_fence:extract_contains_unsafe".to_string()),
        ExprKind::Block(b) => {
            for s in &b.statements {
                check_stmt_for_extract_core_fences(s, flags);
            }
            if let Some(t) = &b.tail {
                check_expr_for_extract_core_fences(t, flags);
            }
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            check_expr_for_extract_core_fences(condition, flags);
            for s in &then_branch.statements {
                check_stmt_for_extract_core_fences(s, flags);
            }
            if let Some(t) = &then_branch.tail {
                check_expr_for_extract_core_fences(t, flags);
            }
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => {
                        for s in &b.statements {
                            check_stmt_for_extract_core_fences(s, flags);
                        }
                        if let Some(t) = &b.tail {
                            check_expr_for_extract_core_fences(t, flags);
                        }
                    }
                    ElseBranch::If(e) => check_expr_for_extract_core_fences(e, flags),
                }
            }
        }
        ExprKind::While { condition, body } => {
            check_expr_for_extract_core_fences(condition, flags);
            for s in &body.statements {
                check_stmt_for_extract_core_fences(s, flags);
            }
        }
        ExprKind::Loop { body } => {
            for s in &body.statements {
                check_stmt_for_extract_core_fences(s, flags);
            }
        }
        ExprKind::For { iterator, body, .. } => {
            check_expr_for_extract_core_fences(iterator, flags);
            for s in &body.statements {
                check_stmt_for_extract_core_fences(s, flags);
            }
        }
        ExprKind::Call { callee, args } => {
            check_expr_for_extract_core_fences(callee, flags);
            for a in args {
                check_expr_for_extract_core_fences(a, flags);
            }
        }
        ExprKind::Field { target, .. } | ExprKind::Unary { expr: target, .. } => {
            check_expr_for_extract_core_fences(target, flags);
        }
        ExprKind::Binary { left, right, .. }
        | ExprKind::Assign {
            target: left,
            value: right,
            ..
        } => {
            check_expr_for_extract_core_fences(left, flags);
            check_expr_for_extract_core_fences(right, flags);
        }
        _ => {}
    }
}

fn collect_pattern_names(pat: &Pattern) -> Vec<String> {
    let mut out = Vec::new();
    match &pat.kind {
        PatternKind::Binding { name, .. } => out.push(name.clone()),
        PatternKind::Tuple(ps) | PatternKind::Or(ps) => {
            for p in ps {
                out.extend(collect_pattern_names(p));
            }
        }
        PatternKind::Struct { fields, .. } => {
            for f in fields {
                if let Some(p) = &f.pattern {
                    out.extend(collect_pattern_names(p));
                } else {
                    out.push(f.name.clone());
                }
            }
        }
        _ => {}
    }
    out
}

fn collect_pattern_bindings_with_type(
    pat: &Pattern,
    ty: Option<&Type>,
    map: &mut BTreeMap<String, Option<Type>>,
) {
    match &pat.kind {
        PatternKind::Binding { name, .. } => {
            map.insert(name.clone(), ty.cloned());
        }
        _ => {
            for n in collect_pattern_names(pat) {
                map.insert(n, None);
            }
        }
    }
}

fn collect_var_uses_in_stmt(
    stmt: &Stmt,
    order: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
    mutated: &mut BTreeSet<String>,
) {
    match &stmt.kind {
        StmtKind::Let { initializer, .. } => {
            collect_var_uses_in_expr(initializer, order, seen, mutated);
        }
        StmtKind::Expr { expr, .. } | StmtKind::Defer(expr) => {
            collect_var_uses_in_expr(expr, order, seen, mutated);
        }
        StmtKind::Const(c) => {
            if let Some(v) = &c.value {
                collect_var_uses_in_expr(v, order, seen, mutated);
            }
        }
        StmtKind::Error => {}
    }
}

fn collect_var_uses_in_expr(
    expr: &Expr,
    order: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
    mutated: &mut BTreeSet<String>,
) {
    match &expr.kind {
        ExprKind::Path(p) => {
            if p.segments.len() == 1 && p.generic_args.is_empty() && !p.absolute {
                let name = p.segments[0].clone();
                if seen.insert(name.clone()) {
                    order.push(name);
                }
            }
        }
        ExprKind::Assign { target, value, .. } => {
            if let ExprKind::Path(p) = &target.kind
                && p.segments.len() == 1
            {
                mutated.insert(p.segments[0].clone());
            }
            collect_var_uses_in_expr(target, order, seen, mutated);
            collect_var_uses_in_expr(value, order, seen, mutated);
        }
        ExprKind::Call { callee, args } => {
            collect_var_uses_in_expr(callee, order, seen, mutated);
            for a in args {
                collect_var_uses_in_expr(a, order, seen, mutated);
            }
        }
        ExprKind::Field { target, .. }
        | ExprKind::Unary { expr: target, .. }
        | ExprKind::Await(target)
        | ExprKind::Try(target) => {
            collect_var_uses_in_expr(target, order, seen, mutated);
        }
        ExprKind::Index { target, index } => {
            collect_var_uses_in_expr(target, order, seen, mutated);
            collect_var_uses_in_expr(index, order, seen, mutated);
        }
        ExprKind::Cast { expr: inner, .. } => collect_var_uses_in_expr(inner, order, seen, mutated),
        ExprKind::Binary { left, right, .. }
        | ExprKind::Range {
            start: left,
            end: right,
            ..
        } => {
            collect_var_uses_in_expr(left, order, seen, mutated);
            collect_var_uses_in_expr(right, order, seen, mutated);
        }
        ExprKind::Tuple(es) | ExprKind::Array(es) => {
            for e in es {
                collect_var_uses_in_expr(e, order, seen, mutated);
            }
        }
        ExprKind::Struct { fields, .. } => {
            for f in fields {
                collect_var_uses_in_expr(&f.value, order, seen, mutated);
            }
        }
        ExprKind::Block(b) => {
            for s in &b.statements {
                collect_var_uses_in_stmt(s, order, seen, mutated);
            }
            if let Some(t) = &b.tail {
                collect_var_uses_in_expr(t, order, seen, mutated);
            }
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_var_uses_in_expr(condition, order, seen, mutated);
            for s in &then_branch.statements {
                collect_var_uses_in_stmt(s, order, seen, mutated);
            }
            if let Some(t) = &then_branch.tail {
                collect_var_uses_in_expr(t, order, seen, mutated);
            }
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => {
                        for s in &b.statements {
                            collect_var_uses_in_stmt(s, order, seen, mutated);
                        }
                    }
                    ElseBranch::If(e) => collect_var_uses_in_expr(e, order, seen, mutated),
                }
            }
        }
        ExprKind::Return(Some(e)) | ExprKind::Break(Some(e)) => {
            collect_var_uses_in_expr(e, order, seen, mutated);
        }
        _ => {}
    }
}

fn is_ast_type_copy_or_explicit_borrow(ty: &Type) -> bool {
    match &ty.kind {
        TypeKind::Reference { .. } => true,
        TypeKind::Pointer { .. } => false,
        TypeKind::Never => true,
        TypeKind::Tuple(es) => es.iter().all(is_ast_type_copy_or_explicit_borrow),
        TypeKind::Path(p) => {
            let Some(last) = p.segments.last() else {
                return false;
            };
            matches!(
                last.as_str(),
                "Bool"
                    | "I8"
                    | "I16"
                    | "I32"
                    | "I64"
                    | "I128"
                    | "Isize"
                    | "U8"
                    | "U16"
                    | "U32"
                    | "U64"
                    | "U128"
                    | "Usize"
                    | "F32"
                    | "F64"
                    | "Char"
            )
        }
        _ => false,
    }
}

fn is_sema_ty_copy_or_explicit_borrow(model: &SemanticModel, ty: &Ty) -> bool {
    match ty {
        Ty::Bool
        | Ty::I8
        | Ty::I16
        | Ty::I32
        | Ty::I64
        | Ty::I128
        | Ty::Isize
        | Ty::U8
        | Ty::U16
        | Ty::U32
        | Ty::U64
        | Ty::U128
        | Ty::Usize
        | Ty::F32
        | Ty::F64
        | Ty::Char
        | Ty::Unit
        | Ty::Never
        | Ty::Str
        | Ty::Reference(_, _) => true,
        Ty::Pointer(_, _) => false,
        Ty::Tuple(elems) => elems
            .iter()
            .all(|e| is_sema_ty_copy_or_explicit_borrow(model, &model.types.deep_resolved(*e))),
        Ty::Struct(def_id, _) => model.defs.get(def_id).is_some_and(|d| d.derive_copy),
        Ty::Enum(def_id, _) => model.defs.get(def_id).is_some_and(|d| d.derive_copy),
        _ => false,
    }
}

fn render_sema_ty_for_param(model: &SemanticModel, ty_id: TyId) -> String {
    model.types.display(ty_id)
}

fn render_sema_ty_for_return(model: &SemanticModel, ty_id: TyId) -> String {
    model.types.display(ty_id)
}

// --- Low-level token verification helpers ---

fn verify_identifier_token_at(
    index: &LosslessSourceIndex,
    start: usize,
    end: usize,
    expected: &str,
) -> bool {
    if start >= end || end > index.source.len() {
        return false;
    }
    if !index.source.is_char_boundary(start) || !index.source.is_char_boundary(end) {
        return false;
    }
    if &index.source[start..end] != expected {
        return false;
    }
    // Mathematically guarantees we NEVER touch a comment or string/char literal!
    index.tokens.iter().any(|tok| {
        tok.kind == TokenKind::Identifier
            && tok.span.start.0 as usize == start
            && tok.span.end.0 as usize == end
            && tok.text == expected
    })
}

fn find_first_ident_in_span(
    index: &LosslessSourceIndex,
    start: usize,
    end: usize,
    name: &str,
) -> Option<(usize, usize)> {
    index.tokens.iter().find_map(|tok| {
        let ts = tok.span.start.0 as usize;
        let te = tok.span.end.0 as usize;
        if tok.kind == TokenKind::Identifier && tok.text == name && ts >= start && te <= end {
            Some((ts, te))
        } else {
            None
        }
    })
}

fn find_last_ident_in_span(
    index: &LosslessSourceIndex,
    start: usize,
    end: usize,
    name: &str,
) -> Option<(usize, usize)> {
    index.tokens.iter().rev().find_map(|tok| {
        let ts = tok.span.start.0 as usize;
        let te = tok.span.end.0 as usize;
        if tok.kind == TokenKind::Identifier && tok.text == name && ts >= start && te <= end {
            Some((ts, te))
        } else {
            None
        }
    })
}

fn count_idents_in_span(
    index: &LosslessSourceIndex,
    start: usize,
    end: usize,
    name: &str,
) -> usize {
    index
        .tokens
        .iter()
        .filter(|tok| {
            let ts = tok.span.start.0 as usize;
            let te = tok.span.end.0 as usize;
            tok.kind == TokenKind::Identifier && tok.text == name && ts >= start && te <= end
        })
        .count()
}

fn find_nth_ident_in_span(
    index: &LosslessSourceIndex,
    start: usize,
    end: usize,
    name: &str,
    nth_one_based: usize,
) -> Option<(usize, usize)> {
    if nth_one_based == 0 {
        return None;
    }
    index
        .tokens
        .iter()
        .filter(|tok| {
            let ts = tok.span.start.0 as usize;
            let te = tok.span.end.0 as usize;
            tok.kind == TokenKind::Identifier && tok.text == name && ts >= start && te <= end
        })
        .nth(nth_one_based - 1)
        .map(|tok| (tok.span.start.0 as usize, tok.span.end.0 as usize))
}

fn find_decl_ident_span_after_keyword(
    index: &LosslessSourceIndex,
    start: usize,
    end: usize,
    name: &str,
) -> Option<(usize, usize)> {
    find_first_ident_in_span(index, start, end, name)
}

fn next_code_token_after(index: &LosslessSourceIndex, offset: usize) -> Option<TokenKind> {
    index
        .tokens
        .iter()
        .find(|t| {
            !matches!(t.kind, TokenKind::Newline | TokenKind::Eof)
                && t.span.start.0 as usize >= offset
        })
        .map(|t| t.kind)
}

// Keep unused import suppression clean.
#[allow(dead_code)]
fn _unused_imports_anchor(_: Visibility, _: ComponentBody, _: Adr0034GateStatus) {}
