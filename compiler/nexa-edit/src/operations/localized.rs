//! Localized T1/T2 source editing operations (`SEMANTIC_EDITING.md` §4.1, §4.4, §4.7):
//! - `add_declaration`
//! - `remove_declaration`
//! - `update_import`
//! - `format_affected_region`

use nexa_ast::{Item, ItemKind};
use nexa_sema::model::SourceUnit;
use nexa_sema::{AnalysisConfig, analyze_full_with_config};
use nexa_source::{FileId, SourceMap};

use crate::gates::{detect_tier3_in_code, evaluate_gates, scan_program_for_core_fence};
use crate::patch::{BytePatch, EditError, apply_byte_patches};
use crate::schema::{
    Adr0034GateStatus, DiagnosticBrief, EditPlan, EditTier, FileChange,
    SEMANTIC_EDIT_PLAN_SCHEMA_V1, SurfaceStyle,
};
use crate::source_index::{
    LosslessSourceIndex, item_declared_name, item_is_public, validate_identifier,
    verify_comment_conservation,
};
use crate::surface::{
    SurfaceTarget, format_use_import, validate_declarations_syntax, validate_import_path,
};

/// Supported anchor placement for `add_declaration` (`SEMANTIC_EDITING.md` §4.1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeclAnchor {
    /// After any leading file-header comments (before first item's own attached doc comment).
    StartOfFile,
    /// Immediately after the last `use` declaration (or after file-header comments if no imports).
    AfterImports,
    /// Immediately after the named top-level symbol's declaration.
    AfterSymbol(String),
    /// At the end of the file.
    EndOfFile,
}

impl DeclAnchor {
    /// Parses a normative anchor string (`"start_of_file"`, `"after_imports"`, `"after_symbol:<name>"`, `"end_of_file"`).
    pub fn parse(s: &str) -> Result<Self, EditError> {
        let trimmed = s.trim();
        match trimmed {
            "start_of_file" => Ok(Self::StartOfFile),
            "after_imports" => Ok(Self::AfterImports),
            "end_of_file" => Ok(Self::EndOfFile),
            other if other.starts_with("after_symbol:") => {
                let target = other.trim_start_matches("after_symbol:").trim();
                if target.is_empty() {
                    return Err(EditError::invalid_request(
                        "anchor `after_symbol:` requires a target symbol name",
                    ));
                }
                Ok(Self::AfterSymbol(target.to_string()))
            }
            other => Err(EditError::invalid_request(format!(
                "unsupported anchor `{other}` (expected `start_of_file`, `after_imports`, `after_symbol:<name>`, or `end_of_file`)"
            ))),
        }
    }
}

/// Parameters for `add_declaration` (`SEMANTIC_EDITING.md` §4.1`).
#[derive(Clone, Debug)]
pub struct AddDeclarationParams {
    /// Workspace-relative path (used in `FileChange` & unified diff).
    pub path: String,
    /// Target file source text (UTF-8).
    pub source: String,
    /// Placement anchor.
    pub anchor: DeclAnchor,
    /// Complete declaration source text to insert.
    pub source_text: String,
    /// Optional explicit target surface (`compact` | `pro` | `mixed`).
    pub surface: Option<SurfaceTarget>,
}

/// Parameters for `remove_declaration` (`SEMANTIC_EDITING.md` §4.1`).
#[derive(Clone, Debug)]
pub struct RemoveDeclarationParams {
    /// Workspace-relative path of the file containing the declaration.
    pub path: String,
    /// Target file source text (UTF-8).
    pub source: String,
    /// Target symbol ID or qualified name (e.g. `"helper"` or `"math::helper"`).
    pub target: String,
    /// Optional in-memory sibling files `(rel_path, source)` for cross-file reference analysis.
    pub peer_files: Vec<(String, String)>,
    /// Optional explicit target surface.
    pub surface: Option<SurfaceTarget>,
}

/// Import update action for `update_import` (`SEMANTIC_EDITING.md` §4.4`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportAction {
    /// Add an import (or item in an existing grouped import).
    Add,
    /// Remove an import (or item in an existing grouped import).
    Remove,
    /// Replace an existing import path/alias.
    Replace,
}

impl ImportAction {
    /// Parses `"add"`, `"remove"`, or `"replace"`.
    pub fn parse(s: &str) -> Result<Self, EditError> {
        match s {
            "add" => Ok(Self::Add),
            "remove" => Ok(Self::Remove),
            "replace" => Ok(Self::Replace),
            other => Err(EditError::invalid_request(format!(
                "unsupported import action `{other}` (expected `add`, `remove`, or `replace`)"
            ))),
        }
    }
}

/// Parameters for `update_import` (`SEMANTIC_EDITING.md` §4.4`).
#[derive(Clone, Debug)]
pub struct UpdateImportParams {
    /// Workspace-relative path.
    pub path: String,
    /// Target file source text (UTF-8).
    pub source: String,
    /// Add, remove, or replace.
    pub action: ImportAction,
    /// Canonical import path (e.g. `"std::console"` or `"math::add_points"`).
    pub import_path: String,
    /// Optional alias (`use path as alias;`).
    pub alias: Option<String>,
    /// Optional item within a grouped import (`use prefix::{a, b};`).
    pub group_item: Option<String>,
    /// Replacement path for `action == Replace`.
    pub replace_with: Option<String>,
    /// Optional explicit target surface.
    pub surface: Option<SurfaceTarget>,
}

/// Parameters for `format_affected_region` (`SEMANTIC_EDITING.md` §4.7`).
#[derive(Clone, Debug)]
pub struct FormatRegionParams {
    /// Workspace-relative path.
    pub path: String,
    /// Target file source text (UTF-8).
    pub source: String,
    /// Inclusive UTF-8 byte start of affected region.
    pub start_byte: usize,
    /// Exclusive UTF-8 byte end of affected region.
    pub end_byte: usize,
    /// Optional explicit target surface.
    pub surface: Option<SurfaceTarget>,
}

/// Analyzes a single file (plus optional in-memory peer files) with `nexa-sema` and
/// returns `(diagnostics_briefs, new_file_id)`.
pub(crate) fn analyze_single_file_diagnostics(
    path: &str,
    source: &str,
    surface: SurfaceStyle,
    peer_files: &[(String, String)],
) -> (Vec<DiagnosticBrief>, FileId) {
    let mut sm = SourceMap::new();
    let target_file = sm.add_file(path, source);
    let mut units = Vec::with_capacity(1 + peer_files.len());
    for (idx, (p, s)) in peer_files.iter().enumerate() {
        if p == path {
            continue;
        }
        let fid = sm.add_file(p, s);
        let parsed = nexa_parser::parse(fid, s, surface.to_ast_surface());
        let mod_path = derive_module_path(p, idx);
        units.push(SourceUnit {
            file: fid,
            module_path: mod_path,
            program: parsed.program,
        });
    }
    let parsed = nexa_parser::parse(target_file, source, surface.to_ast_surface());
    units.insert(
        0,
        SourceUnit {
            file: target_file,
            module_path: Vec::new(),
            program: parsed.program,
        },
    );
    let cfg = AnalysisConfig::default();
    let out = analyze_full_with_config(units, &mut sm, surface.to_ast_surface(), &cfg);
    let diags = out
        .diagnostics
        .iter()
        .filter(|d| {
            d.primary_span
                .map(|s| s.file == target_file)
                .unwrap_or(true)
        })
        .map(DiagnosticBrief::from_diag)
        .collect();
    (diags, target_file)
}

pub(crate) fn derive_module_path(rel_path: &str, fallback_idx: usize) -> Vec<String> {
    let trimmed = rel_path.strip_prefix("src/").unwrap_or(rel_path);
    let no_ext = trimmed.strip_suffix(".nx").unwrap_or(trimmed);
    if no_ext == "main" || no_ext == "lib" {
        return Vec::new();
    }
    let segs: Vec<String> = no_ext
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect();
    if segs.is_empty() {
        vec![format!("mod_{fallback_idx}")]
    } else {
        segs
    }
}

/// Computes newly introduced diagnostics by comparing `(code, message)` multisets before vs after.
pub(crate) fn diff_introduced_diagnostics(
    before: &[DiagnosticBrief],
    after: &[DiagnosticBrief],
) -> Vec<DiagnosticBrief> {
    let mut before_counts: std::collections::BTreeMap<(String, String), usize> =
        std::collections::BTreeMap::new();
    for d in before {
        if d.severity == "error" {
            *before_counts
                .entry((d.code.clone(), d.message.clone()))
                .or_insert(0) += 1;
        }
    }
    let mut introduced = Vec::new();
    for d in after {
        if d.severity != "error" {
            continue;
        }
        let key = (d.code.clone(), d.message.clone());
        match before_counts.get_mut(&key) {
            Some(cnt) if *cnt > 0 => {
                *cnt -= 1;
            }
            _ => introduced.push(d.clone()),
        }
    }
    introduced
}

/// Creates a structured `EditPlan` from a single-file byte patch application and gate verdict.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_single_file_plan(
    operation: &str,
    path: &str,
    before_index: &LosslessSourceIndex,
    new_source: &str,
    allowed_removed_ranges: &[(usize, usize)],
    edits: Vec<crate::schema::AppliedEdit>,
    preimage_sha256: String,
    postimage_sha256: String,
    inverse_verified: bool,
    diagnostics_before: Vec<DiagnosticBrief>,
    diagnostics_after: Vec<DiagnosticBrief>,
    affected_symbols: Vec<String>,
    base_tier: EditTier,
    extra_core_flags: Vec<String>,
    tier3_reasons: Vec<String>,
    surface: SurfaceStyle,
    reason: String,
) -> Result<EditPlan, EditError> {
    let introduced = diff_introduced_diagnostics(&diagnostics_before, &diagnostics_after);
    let gate = evaluate_gates(
        base_tier,
        &diagnostics_before,
        &introduced,
        &extra_core_flags,
        &tier3_reasons,
    );

    // Tier 3 is ALWAYS hard-blocked (`AGT_TIER3_BLOCKED`).
    if gate.gate_status == Adr0034GateStatus::BlockedT3 {
        let details = crate::schema::JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                crate::schema::JsonValue::Str(gate.gate_status.as_str().into()),
            ),
            (
                "tier3_reasons".into(),
                crate::schema::JsonValue::Array(
                    gate.tier3_reasons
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
                "edit blocked by ADR-0009 Tier 3 safety policy: {}",
                gate.tier3_reasons.join(", ")
            ),
            Some(details),
        ));
    }

    // ADR-0034 Core ownership fence ALWAYS fails closed (`AGT_CORE_WRITE_GATED`) on T2 semantic edits
    // or whenever retained Core fence diagnostics (`E0920`, `E0601`, `E0603`, `E0801`, etc.) are present.
    if gate.gate_status == Adr0034GateStatus::GatedByCoreFence {
        let details = crate::schema::JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                crate::schema::JsonValue::Str(gate.gate_status.as_str().into()),
            ),
            (
                "core_gate_flags".into(),
                crate::schema::JsonValue::Array(
                    gate.core_flags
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
                "edit refused fail-closed by ADR-0034 Core ownership/safety fence: {}",
                gate.core_flags.join(", ")
            ),
            Some(details),
        ));
    }

    // Verify comment conservation (`SEMANTIC_EDITING.md` §3 & §8).
    let comment_report = verify_comment_conservation(
        before_index,
        new_source,
        before_index.file_id,
        allowed_removed_ranges,
    );
    if !comment_report.preserved {
        return Err(EditError::invalid_proposal(format!(
            "comment-conservation violation: localized edit would drop or alter comments: {:?}",
            comment_report.missing_comments
        )));
    }

    let unified_diff = nexa_recovery::unified_diff(path, &before_index.source, new_source);
    let file_change = FileChange {
        path: path.to_string(),
        preimage_sha256,
        postimage_sha256,
        comment_count_before: comment_report.comments_before,
        comment_count_after: comment_report.comments_after,
        comments_preserved: comment_report.preserved,
        edits,
    };
    let plan_id = EditPlan::derive_plan_id(operation, std::slice::from_ref(&file_change));

    let auto_applicable = gate.tier == EditTier::T1
        && gate.gate_status == Adr0034GateStatus::Allowed
        && introduced.is_empty();
    let approval_required =
        gate.tier == EditTier::T2 || gate.gate_status == Adr0034GateStatus::ApprovalRequired;

    Ok(EditPlan {
        schema: SEMANTIC_EDIT_PLAN_SCHEMA_V1.to_string(),
        plan_id,
        operation: operation.to_string(),
        highest_tier: gate.tier,
        auto_applicable,
        approval_required,
        adr0034_gate_status: gate.gate_status,
        affected_symbols,
        file_changes: vec![file_change],
        unified_diff,
        inverse_patch_available: inverse_verified,
        diagnostics_before,
        diagnostics_after,
        diagnostics_introduced: introduced,
        core_gate_flags: gate.core_flags,
        surface,
        reason,
        draft_preview_only: false,
    })
}

/// Executes `add_declaration` (`SEMANTIC_EDITING.md` §4.1).
pub fn add_declaration(params: &AddDeclarationParams) -> Result<EditPlan, EditError> {
    let file_id = FileId(0);
    let before = LosslessSourceIndex::build(
        file_id,
        &params.source,
        params.surface.map(SurfaceTarget::to_style),
    );
    if !before.is_clean_parse() {
        return Err(EditError::invalid_request(format!(
            "target file `{}` must parse cleanly before add_declaration",
            params.path
        )));
    }

    let target_surface = SurfaceTarget::resolve(params.surface, before.detected_surface);
    let decl_text = params.source_text.trim();
    let item_count = validate_declarations_syntax(file_id, decl_text, target_surface)?;

    // Inspect inserted items for visibility, Core fence, and Tier 3 gates.
    let decl_parsed = nexa_parser::parse(file_id, decl_text, target_surface.to_ast_surface());
    let mut is_public_added = false;
    let mut is_ffi_added = false;
    let mut is_ui_state_added = false;
    let mut added_names = Vec::new();
    let mut core_flags = Vec::new();

    for item in &decl_parsed.program.items {
        if item_is_public(item) {
            is_public_added = true;
        }
        if let Some(name) = item_declared_name(item) {
            added_names.push(name);
        }
        match &item.kind {
            ItemKind::Extern(_) => is_ffi_added = true,
            ItemKind::Component(c) => {
                if let nexa_ast::ComponentBody::Full(full) = &c.body
                    && full
                        .members
                        .iter()
                        .any(|m| matches!(m, nexa_ast::ComponentMember::State(_)))
                {
                    is_ui_state_added = true;
                }
            }
            _ => {}
        }
    }
    scan_program_for_core_fence(&decl_parsed.program, &mut core_flags);
    let tier3_reasons = detect_tier3_in_code(file_id, decl_text);

    let file_ends_with_eol = params.source.ends_with('\n');
    let (offset, needs_leading_blank, needs_trailing_newline) = match &params.anchor {
        DeclAnchor::StartOfFile => {
            let off = before.insertion_offset_after_file_header();
            let has_before_code = !params.source[..off].trim().is_empty();
            (off, has_before_code, true)
        }
        DeclAnchor::AfterImports => {
            let off = before.insertion_offset_after_imports();
            let has_before_code = !params.source[..off].trim().is_empty();
            let has_after_code = !params.source[off..].trim().is_empty();
            (
                off,
                has_before_code,
                has_after_code || !params.source.is_empty(),
            )
        }
        DeclAnchor::AfterSymbol(sym) => {
            let idx = before.find_item_by_name(sym).ok_or_else(|| {
                EditError::symbol_not_found(format!(
                    "anchor symbol `{sym}` not found in `{}`",
                    params.path
                ))
            })?;
            let off = before.insertion_offset_after_item(idx);
            let has_after_code = !params.source[off..].trim().is_empty();
            (off, true, has_after_code || file_ends_with_eol)
        }
        DeclAnchor::EndOfFile => {
            let off = params.source.len();
            let has_before_code = !params.source.is_empty();
            (off, has_before_code, true)
        }
    };

    let eol = before.line_ending.as_str();
    let normalized_decl = before.line_ending.normalize(decl_text);
    let mut insertion = String::new();
    if needs_leading_blank {
        let prefix = &params.source[..offset];
        if !prefix.is_empty() && !prefix.ends_with(eol) {
            insertion.push_str(eol);
        }
        if !prefix.is_empty() && !ends_with_blank_line(prefix) {
            insertion.push_str(eol);
        }
    } else if offset > 0 && !params.source[..offset].ends_with(eol) {
        insertion.push_str(eol);
    }
    insertion.push_str(&normalized_decl);
    if needs_trailing_newline {
        insertion.push_str(eol);
    }

    let patch = BytePatch::insert_at(
        offset,
        insertion,
        format!("add {item_count} declaration(s) at {:?}", params.anchor),
    );
    let patched = apply_byte_patches(&params.source, &[patch], before.line_ending)?;

    // Verify comment conservation before sema checks.
    let comment_report = verify_comment_conservation(&before, &patched.new_source, file_id, &[]);
    if !comment_report.preserved {
        return Err(EditError::invalid_proposal(
            "add_declaration violated comment conservation",
        ));
    }

    // Re-parse and re-analyze before & after.
    let after_idx = LosslessSourceIndex::build(
        file_id,
        &patched.new_source,
        Some(target_surface.to_style()),
    );
    if !after_idx.is_clean_parse() {
        let first = after_idx
            .parse_diagnostics
            .iter()
            .find(|d| d.severity == nexa_diag::Severity::Error)
            .map(|d| format!("{}: {}", d.code, d.message))
            .unwrap_or_else(|| "post-edit parse failure".to_string());
        return Err(EditError::invalid_request(format!(
            "inserted declaration breaks syntax of `{}`: {first}",
            params.path
        )));
    }

    let (diags_before, _) = analyze_single_file_diagnostics(
        &params.path,
        &params.source,
        target_surface.to_style(),
        &[],
    );
    let (diags_after, _) = analyze_single_file_diagnostics(
        &params.path,
        &patched.new_source,
        target_surface.to_style(),
        &[],
    );
    let introduced = diff_introduced_diagnostics(&diags_before, &diags_after);
    if introduced.iter().any(|d| d.code == "E0102") {
        return Err(EditError::invalid_request(format!(
            "add_declaration rejected: symbol collision detected ({})",
            introduced
                .iter()
                .map(|d| format!("{}: {}", d.code, d.message))
                .collect::<Vec<_>>()
                .join("; ")
        )));
    }

    let base_tier = if is_ffi_added || !tier3_reasons.is_empty() {
        EditTier::T3
    } else if is_public_added
        || is_ui_state_added
        || !introduced.is_empty()
        || !core_flags.is_empty()
    {
        EditTier::T2
    } else {
        EditTier::T1
    };

    added_names.sort();
    added_names.dedup();

    build_single_file_plan(
        "add_declaration",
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
        added_names,
        base_tier,
        core_flags,
        tier3_reasons,
        target_surface.to_style(),
        format!(
            "added {item_count} declaration(s) at {:?} preserving {} comment(s)",
            params.anchor, comment_report.comments_before
        ),
    )
}

/// Executes `remove_declaration` (`SEMANTIC_EDITING.md` §4.1).
pub fn remove_declaration(params: &RemoveDeclarationParams) -> Result<EditPlan, EditError> {
    let file_id = FileId(0);
    let before = LosslessSourceIndex::build(
        file_id,
        &params.source,
        params.surface.map(SurfaceTarget::to_style),
    );
    if !before.is_clean_parse() {
        return Err(EditError::invalid_request(format!(
            "target file `{}` must parse cleanly before remove_declaration",
            params.path
        )));
    }

    let target_surface = SurfaceTarget::resolve(params.surface, before.detected_surface);
    let bare_name = params
        .target
        .rsplit("::")
        .next()
        .unwrap_or(params.target.as_str())
        .trim();

    let item_idx = before.find_item_by_name(bare_name).ok_or_else(|| {
        EditError::symbol_not_found(format!(
            "declaration `{}` not found in `{}`",
            params.target, params.path
        ))
    })?;

    let item = &before.program.items[item_idx];
    let item_start = item.span.start.0 as usize;
    let item_code_end = before.item_code_end_with_inline_comment(item_idx);
    let (_, _, next_line_start) = before.line_bounds(item_code_end);

    // Determine exact byte range to delete:
    // - Include leading attached doc/declaration comments ONLY when directly attached (no blank line gap)
    //   and NEVER comments belonging to the previous item or orphan comments separated by a blank line!
    // - If there IS a blank line between an orphan comment and the removed declaration, preserve the orphan comment!
    let attached_comments: Vec<(usize, usize)> = before.attached_leading_comment_ranges(item_idx);
    let mut allowed_removed_ranges: Vec<(usize, usize)> = attached_comments.clone();
    allowed_removed_ranges.push((item_start, item_code_end.min(params.source.len())));

    let (mut del_start, _) = if let Some(&(first_c_start, _)) = attached_comments.first() {
        let (line_start, _, _) = before.line_bounds(first_c_start);
        (line_start, attached_comments.clone())
    } else {
        let (line_start, _, _) = before.line_bounds(item_start);
        // If the declaration shares its starting line with a preceding block comment (`/* keep */ fn old() {}`),
        // start deletion at item_start so the inline block comment is 100% preserved!
        let start = if params.source[line_start..item_start].trim().is_empty() {
            line_start
        } else {
            item_start
        };
        (start, Vec::new())
    };

    let mut del_end = if next_line_start > item_code_end {
        next_line_start.min(params.source.len())
    } else {
        item_code_end
    };

    // If removing this declaration leaves consecutive blank lines before/after, trim at most one
    // adjacent blank line without touching any comments!
    if del_end < params.source.len() && params.source[del_start..del_end].ends_with('\n') {
        let next_is_blank = line_is_blank_at(&params.source, del_end);
        let prev_is_blank = del_start > 0 && ends_with_blank_line(&params.source[..del_start]);
        if next_is_blank && prev_is_blank {
            let (_, _, after_blank) = before.line_bounds(del_end);
            // Ensure that blank line contains no comments.
            let (_, excl, _) = before.line_bounds(del_end);
            if params.source[del_end..excl].trim().is_empty() {
                del_end = after_blank.min(params.source.len());
            }
        } else if prev_is_blank
            && del_end == params.source.len()
            && allowed_removed_ranges.is_empty()
        {
            let prev_blank_start = find_last_blank_line_start(&params.source[..del_start]);
            if params.source[prev_blank_start..del_start].trim().is_empty() {
                del_start = prev_blank_start;
            }
        }
    }

    let expected_old_text = params.source[del_start..del_end].to_string();
    let patch = BytePatch {
        start_byte: del_start,
        end_byte: del_end,
        expected_old_text,
        new_text: String::new(),
        reason: format!("remove declaration `{}`", params.target),
    };
    let patched = apply_byte_patches(&params.source, &[patch], before.line_ending)?;

    let after_idx = LosslessSourceIndex::build(
        file_id,
        &patched.new_source,
        Some(target_surface.to_style()),
    );
    if !after_idx.is_clean_parse() {
        return Err(EditError::invalid_request(format!(
            "removing declaration `{}` leaves syntax errors in `{}`",
            params.target, params.path
        )));
    }

    // Analyze references/dependents and ADR-0009 / ADR-0034 gates.
    let is_pub = item_is_public(item);
    let is_ffi = matches!(item.kind, ItemKind::Extern(_))
        || item
            .attributes
            .iter()
            .any(|a| a.path.display_name() == "repr");
    let mut core_flags = Vec::new();
    scan_program_for_core_fence(&before.program, &mut core_flags);
    let mut item_core_flags = Vec::new();
    if let ItemKind::Function(f) = &item.kind
        && f.is_async
    {
        item_core_flags.push("core_fence:async_fn".to_string());
    }
    if let ItemKind::Component(c) = &item.kind
        && let nexa_ast::ComponentBody::Full(full) = &c.body
        && full
            .members
            .iter()
            .any(|m| matches!(m, nexa_ast::ComponentMember::State(_)))
    {
        item_core_flags.push("core_fence:ui_component_state".to_string());
    }
    let item_slice = &params.source[item_start..item_code_end.min(params.source.len())];
    let tier3_reasons = detect_tier3_in_code(file_id, item_slice);

    let mut peers = params.peer_files.clone();
    peers.retain(|(p, _)| p != &params.path);
    let (diags_before, _) = analyze_single_file_diagnostics(
        &params.path,
        &params.source,
        target_surface.to_style(),
        &peers,
    );
    let (diags_after, _) = analyze_single_file_diagnostics(
        &params.path,
        &patched.new_source,
        target_surface.to_style(),
        &peers,
    );
    let introduced = diff_introduced_diagnostics(&diags_before, &diags_after);
    let has_dependents = !introduced.is_empty();

    // Note: removing an unrelated non-Core-fenced T1 private helper from a file is safe T1
    // even if some unrelated function elsewhere in the file has a Core shape, EXCEPT if the removed
    // declaration itself touches Core ownership/FFI/UI state or introduces diagnostics.
    let base_tier = if is_ffi || !tier3_reasons.is_empty() {
        EditTier::T3
    } else if is_pub || has_dependents || !item_core_flags.is_empty() {
        EditTier::T2
    } else {
        EditTier::T1
    };

    let mut affected = vec![bare_name.to_string()];
    if has_dependents {
        affected.push(format!("dependents:{}", introduced.len()));
    }

    let _ = core_flags;
    build_single_file_plan(
        "remove_declaration",
        &params.path,
        &before,
        &patched.new_source,
        &allowed_removed_ranges,
        patched.applied_edits,
        patched.preimage_sha256,
        patched.postimage_sha256,
        patched.inverse_verified,
        diags_before,
        diags_after,
        affected,
        base_tier,
        item_core_flags,
        tier3_reasons,
        target_surface.to_style(),
        format!(
            "removed declaration `{}` (removed {} attached comment(s), preserved all unrelated and orphan comments)",
            params.target,
            allowed_removed_ranges.len()
        ),
    )
}

/// Executes `update_import` (`SEMANTIC_EDITING.md` §4.4).
pub fn update_import(params: &UpdateImportParams) -> Result<EditPlan, EditError> {
    let file_id = FileId(0);
    let before = LosslessSourceIndex::build(
        file_id,
        &params.source,
        params.surface.map(SurfaceTarget::to_style),
    );
    if !before.is_clean_parse() {
        return Err(EditError::invalid_request(format!(
            "target file `{}` must parse cleanly before update_import",
            params.path
        )));
    }

    let target_surface = SurfaceTarget::resolve(params.surface, before.detected_surface);
    let clean_path = params
        .import_path
        .trim()
        .trim_end_matches(';')
        .trim()
        .to_string();
    let _segs = validate_import_path(&clean_path)?;

    if let Some(alias) = &params.alias {
        validate_identifier(alias)?;
    }
    if let Some(gi) = &params.group_item {
        validate_identifier(gi)?;
    }
    if let Some(rw) = &params.replace_with {
        let rw_clean = rw.trim().trim_end_matches(';').trim();
        let _ = validate_import_path(rw_clean)?;
    }

    let existing_use = find_use_item(&before.program.items, &clean_path, params.alias.as_deref());

    let (patches, affected_desc, is_ffi_import) = match params.action {
        ImportAction::Add => plan_add_import(
            &before,
            &clean_path,
            params.alias.as_deref(),
            params.group_item.as_deref(),
        )?,
        ImportAction::Remove => plan_remove_import(
            &before,
            &clean_path,
            params.alias.as_deref(),
            params.group_item.as_deref(),
            target_surface,
        )?,
        ImportAction::Replace => {
            let replacement = params.replace_with.as_deref().ok_or_else(|| {
                EditError::invalid_request(
                    "update_import with action=`replace` requires `replace_with`",
                )
            })?;
            plan_replace_import(
                &before,
                &clean_path,
                params.alias.as_deref(),
                params.group_item.as_deref(),
                replacement.trim().trim_end_matches(';').trim(),
            )?
        }
    };

    // Only inline comments strictly ON the removed import line itself are authorized to be removed;
    // every standalone comment (file header, adjacent import comments) MUST survive verbatim!
    let allowed_removed_ranges: Vec<(usize, usize)> = if params.action == ImportAction::Remove {
        patches
            .iter()
            .flat_map(|p| {
                before
                    .comments
                    .iter()
                    .filter(move |c| {
                        c.is_inline
                            && (c.span.start.0 as usize) >= p.start_byte
                            && (c.span.end.0 as usize) <= p.end_byte
                    })
                    .map(|c| (c.span.start.0 as usize, c.span.end.0 as usize))
            })
            .collect()
    } else {
        Vec::new()
    };

    // Preserve pre-existing `use` check hint (already reflected inside plan_* helpers).
    let _ = existing_use;

    let patched = apply_byte_patches(&params.source, &patches, before.line_ending)?;
    let after_idx = LosslessSourceIndex::build(
        file_id,
        &patched.new_source,
        Some(target_surface.to_style()),
    );
    if !after_idx.is_clean_parse() {
        let first = after_idx
            .parse_diagnostics
            .iter()
            .find(|d| d.severity == nexa_diag::Severity::Error)
            .map(|d| format!("{}: {}", d.code, d.message))
            .unwrap_or_else(|| "post-edit import parse failure".to_string());
        return Err(EditError::invalid_request(format!(
            "update_import produces invalid syntax in `{}`: {first}",
            params.path
        )));
    }

    let (diags_before, _) = analyze_single_file_diagnostics(
        &params.path,
        &params.source,
        target_surface.to_style(),
        &[],
    );
    let (diags_after, _) = analyze_single_file_diagnostics(
        &params.path,
        &patched.new_source,
        target_surface.to_style(),
        &[],
    );
    let introduced = diff_introduced_diagnostics(&diags_before, &diags_after);

    let new_import_text = patches
        .iter()
        .map(|p| p.new_text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let tier3_reasons = detect_tier3_in_code(file_id, &new_import_text);

    let base_tier = if is_ffi_import || !tier3_reasons.is_empty() {
        EditTier::T3
    } else if !introduced.is_empty() {
        EditTier::T2
    } else {
        EditTier::T1
    };

    let affected_symbols = vec![format!("use:{clean_path}")];

    build_single_file_plan(
        "update_import",
        &params.path,
        &before,
        &patched.new_source,
        &allowed_removed_ranges,
        patched.applied_edits,
        patched.preimage_sha256,
        patched.postimage_sha256,
        patched.inverse_verified,
        diags_before,
        diags_after,
        affected_symbols,
        base_tier,
        Vec::new(),
        tier3_reasons,
        target_surface.to_style(),
        affected_desc,
    )
}

/// Executes `format_affected_region` (`SEMANTIC_EDITING.md` §4.7).
///
/// Trivia-preserving localized formatter backed by `LosslessSourceIndex`.
/// Normalizes indentation (4-space per `LANGUAGE_SPEC.md` §2.5) and trailing horizontal whitespace
/// strictly within `[start_byte, end_byte)` while preserving 100% of `//`, `///`, nested `/* */`
/// comments, all literal tokens verbatim, LF/CRLF endings, and all bytes outside the region.
pub fn format_affected_region(params: &FormatRegionParams) -> Result<EditPlan, EditError> {
    let file_id = FileId(0);
    let before = LosslessSourceIndex::build(
        file_id,
        &params.source,
        params.surface.map(SurfaceTarget::to_style),
    );
    if before.program.recovered || before.parse_diagnostics.has_errors() {
        return Err(EditError::invalid_request(format!(
            "cannot format `{}` because the file has syntax errors / recovered AST",
            params.path
        )));
    }

    // Validate UTF-8 boundaries (`LANGUAGE_SPEC.md` §2.4 & `SEMANTIC_EDITING.md` §8).
    before.validate_utf8_range(params.start_byte, params.end_byte)?;

    // Verify region boundaries do not split inside a comment or string/char/bytes literal.
    for c in &before.comments {
        let cs = c.span.start.0 as usize;
        let ce = c.span.end.0 as usize;
        let start_strictly_inside = params.start_byte > cs && params.start_byte < ce;
        let end_strictly_inside = params.end_byte > cs && params.end_byte < ce;
        if start_strictly_inside || end_strictly_inside {
            return Err(EditError::invalid_request(format!(
                "format_affected_region range [{}..{}) splits inside comment at [{}..{})",
                params.start_byte, params.end_byte, cs, ce
            )));
        }
    }
    for tok in &before.tokens {
        if matches!(
            tok.kind,
            nexa_token::TokenKind::String
                | nexa_token::TokenKind::Char
                | nexa_token::TokenKind::Bytes
        ) {
            let ts = tok.span.start.0 as usize;
            let te = tok.span.end.0 as usize;
            let start_strictly_inside = params.start_byte > ts && params.start_byte < te;
            let end_strictly_inside = params.end_byte > ts && params.end_byte < te;
            if start_strictly_inside || end_strictly_inside {
                return Err(EditError::invalid_request(format!(
                    "format_affected_region range [{}..{}) splits inside literal at [{}..{})",
                    params.start_byte, params.end_byte, ts, te
                )));
            }
        }
    }

    let target_surface = SurfaceTarget::resolve(params.surface, before.detected_surface);
    let source = &params.source;

    // Compute line-aligned boundaries covering [start_byte, end_byte).
    let (region_start, region_end) = if params.start_byte == 0 && params.end_byte == 0 {
        (0, 0)
    } else {
        let (ls, _, _) = before.line_bounds(params.start_byte);
        let re = if params.end_byte > params.start_byte {
            let (_, excl, incl) = before.line_bounds(params.end_byte - 1);
            if incl > excl { incl } else { excl }
        } else {
            params.start_byte
        };
        (ls, re)
    };

    if region_start >= region_end {
        let (diags_before, _) =
            analyze_single_file_diagnostics(&params.path, source, target_surface.to_style(), &[]);
        return build_single_file_plan(
            "format_affected_region",
            &params.path,
            &before,
            source,
            &[],
            Vec::new(),
            before.sha256.clone(),
            before.sha256.clone(),
            true,
            diags_before.clone(),
            diags_before,
            Vec::new(),
            EditTier::T1,
            Vec::new(),
            Vec::new(),
            target_surface.to_style(),
            "empty region; 0 bytes changed".to_string(),
        );
    }

    let old_region = &source[region_start..region_end];
    let formatted_region =
        format_region_trivia_preserving(source, region_start, region_end, &before, &target_surface);

    let patches = if formatted_region == old_region {
        Vec::new()
    } else {
        vec![BytePatch {
            start_byte: region_start,
            end_byte: region_end,
            expected_old_text: old_region.to_string(),
            new_text: formatted_region.clone(),
            reason: format!("trivia-preserving format of region [{region_start}..{region_end})"),
        }]
    };

    let patched = apply_byte_patches(source, &patches, before.line_ending)?;

    // Token-sequence preservation invariant: non-trivia tokens MUST be 100% identical!
    let after = LosslessSourceIndex::build(
        file_id,
        &patched.new_source,
        Some(target_surface.to_style()),
    );
    let before_sig: Vec<(nexa_token::TokenKind, &str)> = before
        .tokens
        .iter()
        .filter(|t| !matches!(t.kind, nexa_token::TokenKind::Eof))
        .map(|t| (t.kind, t.text.as_str()))
        .collect();
    let after_sig: Vec<(nexa_token::TokenKind, &str)> = after
        .tokens
        .iter()
        .filter(|t| !matches!(t.kind, nexa_token::TokenKind::Eof))
        .map(|t| (t.kind, t.text.as_str()))
        .collect();
    if before_sig != after_sig {
        return Err(EditError::invalid_proposal(
            "format_affected_region invariant failed: lexical token stream changed",
        ));
    }
    if !after.is_clean_parse() {
        return Err(EditError::invalid_proposal(
            "format_affected_region invariant failed: formatted file failed to parse",
        ));
    }

    let (diags_before, _) =
        analyze_single_file_diagnostics(&params.path, source, target_surface.to_style(), &[]);
    let (diags_after, _) = analyze_single_file_diagnostics(
        &params.path,
        &patched.new_source,
        target_surface.to_style(),
        &[],
    );

    build_single_file_plan(
        "format_affected_region",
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
        Vec::new(),
        EditTier::T1,
        Vec::new(),
        Vec::new(),
        target_surface.to_style(),
        format!(
            "formatted region [{region_start}..{region_end}) preserving 100% of {} comment(s) and {:?} line endings",
            before.comment_count(),
            before.line_ending
        ),
    )
}

/// Formats `source[region_start..region_end]` strictly preserving:
/// - Every `//`, `///`, and nested `/* ... */` comment byte-for-byte
/// - Every string/char/bytes literal byte-for-byte
/// - Exact `Lf` or `Crlf` line endings
/// - All lines outside `[region_start..region_end)` untouched
fn format_region_trivia_preserving(
    source: &str,
    region_start: usize,
    region_end: usize,
    index: &LosslessSourceIndex,
    _target_surface: &SurfaceTarget,
) -> String {
    let eol = index.line_ending;
    let eol_str = eol.as_str();

    // Precompute exact lines covered by multi-line block comments so we NEVER alter
    // interior lines of any block comment (including nested block comments!).
    let mut block_comment_line_mask: Vec<bool> = vec![false; source.len() + 1];
    for c in &index.comments {
        if c.kind == crate::source_index::CommentKind::Block {
            let cs = c.span.start.0 as usize;
            let ce = c.span.end.0 as usize;
            for slot in &mut block_comment_line_mask[cs..=ce.min(source.len())] {
                *slot = true;
            }
        }
    }

    // Compute brace depth immediately preceding `region_start` using non-comment, non-string tokens.
    let mut brace_depth: usize = 0;
    let mut in_multiline_string = false;
    for tok in &index.tokens {
        let te = tok.span.end.0 as usize;
        if te <= region_start {
            match tok.kind {
                nexa_token::TokenKind::LBrace => brace_depth += 1,
                nexa_token::TokenKind::RBrace => brace_depth = brace_depth.saturating_sub(1),
                _ => {}
            }
            if matches!(tok.kind, nexa_token::TokenKind::String) && tok.text.contains('\n') {
                in_multiline_string = true;
            }
        }
    }

    let raw_region = &source[region_start..region_end];
    let lines_with_eol = split_lines_preserving_eol(raw_region);

    // Track byte positions of lines inside `source`.
    let mut line_byte_cursor = region_start;
    let mut out = String::with_capacity(raw_region.len());
    let mut prev_line_blank = region_start > 0 && ends_with_blank_line(&source[..region_start]);

    // Also track multi-line literal spans so interior lines of multi-line strings are untouched.
    let literal_spans: Vec<(usize, usize)> = index
        .tokens
        .iter()
        .filter(|t| {
            matches!(
                t.kind,
                nexa_token::TokenKind::String
                    | nexa_token::TokenKind::Char
                    | nexa_token::TokenKind::Bytes
            ) && t.text.contains('\n')
        })
        .map(|t| (t.span.start.0 as usize, t.span.end.0 as usize))
        .collect();

    for (line_text, line_eol) in lines_with_eol {
        let line_start = line_byte_cursor;
        let line_end = line_byte_cursor + line_text.len();
        line_byte_cursor = line_end + line_eol.len();

        let inside_multiline_literal = literal_spans
            .iter()
            .any(|&(ls, le)| line_start > ls && line_start < le);
        let block_start = block_comment_line_mask
            .get(line_start..line_end.min(block_comment_line_mask.len()))
            .map(|slice| slice.iter().any(|&b| b))
            .unwrap_or(false);
        let is_blank = line_text.trim().is_empty();

        if inside_multiline_literal || in_multiline_string {
            out.push_str(line_text);
            out.push_str(if !line_eol.is_empty() { eol_str } else { "" });
            continue;
        }

        if block_start {
            // Preserve comment line text verbatim (never modify comment text or interior indentation!).
            // Only strip trailing horizontal whitespace after `*/` if it's a single-line trailing space outside `/* */`.
            out.push_str(line_text);
            out.push_str(if !line_eol.is_empty() { eol_str } else { "" });
            prev_line_blank = false;
            continue;
        }

        if is_blank {
            if !prev_line_blank {
                out.push_str(eol_str);
                prev_line_blank = true;
            }
            continue;
        }
        prev_line_blank = false;

        // Compute new brace depth for lines in this line (ignoring comments and string literals!).
        let trimmed_start = line_text.trim_start_matches([' ', '\t']);
        let leading_closes_brace = trimmed_start.starts_with('}');
        let effective_depth = if leading_closes_brace && brace_depth > 0 {
            brace_depth - 1
        } else {
            brace_depth
        };

        let indent = index.indent_unit.repeat(effective_depth);
        let trimmed_end = line_text.trim_end_matches([' ', '\t']);
        out.push_str(&indent);
        out.push_str(trimmed_end);
        if !line_eol.is_empty() {
            out.push_str(eol_str);
        }

        // Update brace depth from real tokens on this line.
        for tok in &index.tokens {
            let ts = tok.span.start.0 as usize;
            let te = tok.span.end.0 as usize;
            if ts >= line_start && te <= line_end {
                match tok.kind {
                    nexa_token::TokenKind::LBrace => brace_depth += 1,
                    nexa_token::TokenKind::RBrace => brace_depth = brace_depth.saturating_sub(1),
                    _ => {}
                }
            }
        }
    }

    out
}

fn split_lines_preserving_eol(s: &str) -> Vec<(&str, &str)> {
    let mut res = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        if let Some(pos) = rest.find('\n') {
            let line_end = if pos > 0 && rest.as_bytes()[pos - 1] == b'\r' {
                pos - 1
            } else {
                pos
            };
            res.push((&rest[..line_end], &rest[line_end..=pos]));
            rest = &rest[pos + 1..];
        } else {
            res.push((rest, ""));
            break;
        }
    }
    res
}

fn ends_with_blank_line(prefix: &str) -> bool {
    if prefix.is_empty() {
        return false;
    }
    let without_trailing_lf = prefix
        .strip_suffix("\r\n")
        .or_else(|| prefix.strip_suffix('\n'))
        .unwrap_or(prefix);
    let prev_line = without_trailing_lf
        .rsplit('\n')
        .next()
        .unwrap_or(without_trailing_lf);
    prev_line.trim().is_empty()
}

fn line_is_blank_at(source: &str, offset: usize) -> bool {
    if offset >= source.len() {
        return false;
    }
    let end = source[offset..]
        .find('\n')
        .map(|rel| offset + rel)
        .unwrap_or(source.len());
    source[offset..end].trim().is_empty()
}

fn find_last_blank_line_start(prefix: &str) -> usize {
    let bytes = prefix.as_bytes();
    let mut pos = bytes.len();
    if pos > 0 && bytes[pos - 1] == b'\n' {
        pos -= 1;
        if pos > 0 && bytes[pos - 1] == b'\r' {
            pos -= 1;
        }
    }
    prefix[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

fn use_decl_path_string(u: &nexa_ast::UseDecl) -> String {
    u.path
        .segments
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join("::")
}

fn find_use_item<'a>(
    items: &'a [Item],
    import_path: &str,
    alias: Option<&str>,
) -> Option<(usize, &'a nexa_ast::UseDecl)> {
    for (idx, it) in items.iter().enumerate() {
        if let ItemKind::Use(u) = &it.kind {
            let p = use_decl_path_string(u);
            if p == import_path && u.alias.as_deref() == alias {
                return Some((idx, u));
            }
            if !u.group.is_empty() && p == import_path {
                return Some((idx, u));
            }
        }
    }
    None
}

fn find_grouped_use_with_prefix(items: &[Item], prefix: &str) -> Option<usize> {
    for (idx, it) in items.iter().enumerate() {
        if let ItemKind::Use(u) = &it.kind
            && !u.group.is_empty()
            && use_decl_path_string(u) == prefix
        {
            return Some(idx);
        }
    }
    None
}

fn import_is_ffi(path: &str) -> bool {
    path.starts_with("extern")
        || path.starts_with("ffi")
        || path.starts_with("std::ffi")
        || path.contains("::unsafe")
}

fn plan_add_import(
    before: &LosslessSourceIndex,
    clean_path: &str,
    alias: Option<&str>,
    group_item: Option<&str>,
) -> Result<(Vec<BytePatch>, String, bool), EditError> {
    let is_ffi = import_is_ffi(clean_path);

    // Case 1: Adding a group item into an existing `use prefix::{a, b};` block.
    if let Some(item_name) = group_item
        && let Some(use_idx) = find_grouped_use_with_prefix(&before.program.items, clean_path)
    {
        let item = &before.program.items[use_idx];
        if let ItemKind::Use(u) = &item.kind {
            if u.group
                .iter()
                .any(|g| g.name == item_name && g.alias.as_deref() == alias)
            {
                return Ok((
                    Vec::new(),
                    format!("import `{clean_path}::{{{item_name}}}` already present (no-op)"),
                    is_ffi,
                ));
            }
            // Insert right before the closing `}` of this use declaration!
            let use_end = item.span.end.0 as usize;
            let slice = &before.source[item.span.start.0 as usize..use_end];
            let rbrace_rel = slice.rfind('}').ok_or_else(|| {
                EditError::invalid_request("malformed grouped import missing `}`")
            })?;
            let insert_at = item.span.start.0 as usize + rbrace_rel;
            let prefix = &before.source[..insert_at];
            let needs_comma =
                !prefix.trim_end().ends_with('{') && !prefix.trim_end().ends_with(',');
            let entry = if let Some(a) = alias {
                format!("{item_name} as {a}")
            } else {
                item_name.to_string()
            };
            let insertion = if needs_comma {
                format!(", {entry}")
            } else if prefix.trim_end().ends_with('{') {
                entry.clone()
            } else {
                format!(" {entry}")
            };
            return Ok((
                vec![BytePatch::insert_at(
                    insert_at,
                    insertion,
                    format!("add `{entry}` to grouped import `{clean_path}`"),
                )],
                format!("added `{entry}` to grouped import `{clean_path}`"),
                is_ffi,
            ));
        }
    }

    // Case 2: Exact import already exists -> deterministic no-op!
    if group_item.is_none() {
        for it in &before.program.items {
            if let ItemKind::Use(u) = &it.kind {
                let p = use_decl_path_string(u);
                if p == clean_path && u.group.is_empty() && u.alias.as_deref() == alias {
                    return Ok((
                        Vec::new(),
                        format!("import `{clean_path}` already present (no-op)"),
                        is_ffi,
                    ));
                }
            }
        }
    }

    let group_vec: Vec<String> = match group_item {
        Some(gi) => match alias {
            Some(a) => vec![format!("{gi} as {a}")],
            None => vec![gi.to_string()],
        },
        None => Vec::new(),
    };
    let formatted = format_use_import(
        clean_path,
        if group_item.is_none() { alias } else { None },
        &group_vec,
    );

    // Insert in sorted order among existing `use` declarations, preserving header & trailing comments.
    let mut insert_offset = before.insertion_offset_after_imports();
    let use_positions: Vec<(usize, String)> = before
        .program
        .items
        .iter()
        .enumerate()
        .filter_map(|(idx, it)| {
            if let ItemKind::Use(u) = &it.kind {
                Some((idx, use_decl_path_string(u)))
            } else {
                None
            }
        })
        .collect();

    if let Some(&(first_idx, _)) = use_positions.first() {
        if clean_path < use_decl_path_string_from_idx(before, first_idx).as_str() {
            // Insert right before the first `use`'s attached leading doc comment (if any) or line start.
            let start = before.item_leading_comments_start(first_idx);
            let (line_start, _, _) = before.line_bounds(start);
            insert_offset = line_start;
        } else {
            for pair in use_positions.windows(2) {
                let (left_idx, left_path) = &pair[0];
                let (right_idx, _) = &pair[1];
                let right_start = before.item_leading_comments_start(*right_idx);
                let (right_line_start, _, _) = before.line_bounds(right_start);
                if clean_path > left_path.as_str() {
                    let left_after = before.insertion_offset_after_item(*left_idx);
                    if left_after <= right_line_start {
                        insert_offset = left_after;
                    }
                }
            }
        }
    }

    let eol = before.line_ending.as_str();
    let mut text = String::new();
    if insert_offset > 0 && !before.source[..insert_offset].ends_with(eol) {
        text.push_str(eol);
    }
    text.push_str(&formatted);
    text.push_str(eol);
    if insert_offset < before.source.len() {
        let next_is_blank = line_is_blank_at(&before.source, insert_offset);
        if !next_is_blank && use_positions.is_empty() {
            text.push_str(eol);
        }
    }

    Ok((
        vec![BytePatch::insert_at(
            insert_offset,
            text,
            format!("add import `{formatted}`"),
        )],
        format!("added import `{formatted}`"),
        is_ffi,
    ))
}

fn use_decl_path_string_from_idx(index: &LosslessSourceIndex, idx: usize) -> String {
    if let ItemKind::Use(u) = &index.program.items[idx].kind {
        use_decl_path_string(u)
    } else {
        String::new()
    }
}

fn plan_remove_import(
    before: &LosslessSourceIndex,
    clean_path: &str,
    alias: Option<&str>,
    group_item: Option<&str>,
    _target_surface: SurfaceTarget,
) -> Result<(Vec<BytePatch>, String, bool), EditError> {
    // Find matching `use` declaration.
    let found = before
        .program
        .items
        .iter()
        .enumerate()
        .find(|(_, it)| {
            if let ItemKind::Use(u) = &it.kind {
                use_decl_path_string(u) == clean_path
                    && (alias.is_none() || u.alias.as_deref() == alias)
            } else {
                false
            }
        })
        .map(|(i, it)| (i, it.clone()));

    let Some((use_idx, item)) = found else {
        return Err(EditError::symbol_not_found(format!(
            "import `{clean_path}` not found in target file"
        )));
    };

    let ItemKind::Use(u) = &item.kind else {
        return Err(EditError::invalid_request("expected use declaration"));
    };
    let is_ffi = import_is_ffi(clean_path);

    // If removing a single item from a grouped import `use prefix::{a, b};`.
    if let Some(gi) = group_item {
        let target_pos = u.group.iter().position(|g| g.name == gi).ok_or_else(|| {
            EditError::symbol_not_found(format!(
                "item `{gi}` not found in grouped import `{clean_path}`"
            ))
        })?;
        let local_name = u.group[target_pos].alias.as_deref().unwrap_or(gi);
        if identifier_referenced_outside_uses(before, local_name) {
            return Err(EditError::invalid_request(format!(
                "cannot remove `{gi}` from import `{clean_path}`: `{local_name}` is still referenced in active code"
            )));
        }
        if u.group.len() > 1 {
            let mut remaining: Vec<String> = u
                .group
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != target_pos)
                .map(|(_, g)| match &g.alias {
                    Some(a) => format!("{} as {}", g.name, a),
                    None => g.name.clone(),
                })
                .collect();
            remaining.sort();
            let use_start = item.span.start.0 as usize;
            let use_end = item.span.end.0 as usize;
            let old_slice = before.source[use_start..use_end].to_string();
            let new_slice = format!("use {clean_path}::{{{}}};", remaining.join(", "));
            return Ok((
                vec![BytePatch {
                    start_byte: use_start,
                    end_byte: use_end,
                    expected_old_text: old_slice,
                    new_text: new_slice,
                    reason: format!("remove `{gi}` from grouped import `{clean_path}`"),
                }],
                format!("removed `{gi}` from grouped import `{clean_path}`"),
                is_ffi,
            ));
        }
    }

    // Removing an entire `use` line (or last remaining item in grouped import).
    let mut imported_names: Vec<String> = Vec::new();
    if let Some(a) = &u.alias {
        imported_names.push(a.clone());
    } else if !u.group.is_empty() {
        for g in &u.group {
            imported_names.push(g.alias.clone().unwrap_or_else(|| g.name.clone()));
        }
    } else if let Some(last) = u.path.segments.last() {
        imported_names.push(last.clone());
    }

    for name in &imported_names {
        if identifier_referenced_outside_uses(before, name) {
            return Err(EditError::invalid_request(format!(
                "cannot remove import `{clean_path}`: imported symbol `{name}` is still referenced in active code"
            )));
        }
    }

    // Delete ONLY this `use` declaration's own line (preserving unrelated header comments
    // AND comments attached to other `use` lines!).
    let use_start = item.span.start.0 as usize;
    let use_code_end = before.item_code_end_with_inline_comment(use_idx);
    let (line_start, _, _) = before.line_bounds(use_start);
    let (_, _, next_line) = before.line_bounds(use_code_end);

    // If this `use` line had a directly attached doc comment belonging ONLY to it AND it's NOT
    // preceded by a blank line separating it from an unrelated header comment, wait:
    // For `use` lines, keep any preceding comment unless it's clearly inline on the removed line!
    // (Conservative comment conservation: preserve all preceding comments around imports!)
    let del_start = if before.source[line_start..use_start].trim().is_empty() {
        line_start
    } else {
        use_start
    };
    let del_end = if next_line > use_code_end {
        next_line.min(before.source.len())
    } else {
        use_code_end
    };

    let _ = use_idx;
    Ok((
        vec![BytePatch {
            start_byte: del_start,
            end_byte: del_end,
            expected_old_text: before.source[del_start..del_end].to_string(),
            new_text: String::new(),
            reason: format!("remove unused import `{clean_path}`"),
        }],
        format!("removed unused import `{clean_path}`"),
        is_ffi,
    ))
}

fn plan_replace_import(
    before: &LosslessSourceIndex,
    clean_path: &str,
    alias: Option<&str>,
    group_item: Option<&str>,
    replacement: &str,
) -> Result<(Vec<BytePatch>, String, bool), EditError> {
    let found = before
        .program
        .items
        .iter()
        .enumerate()
        .find(|(_, it)| {
            if let ItemKind::Use(u) = &it.kind {
                use_decl_path_string(u) == clean_path
                    && (alias.is_none() || u.alias.as_deref() == alias)
            } else {
                false
            }
        })
        .map(|(i, it)| (i, it.clone()));

    let Some((_use_idx, item)) = found else {
        return Err(EditError::symbol_not_found(format!(
            "import `{clean_path}` not found in target file"
        )));
    };

    let ItemKind::Use(u) = &item.kind else {
        return Err(EditError::invalid_request("expected use declaration"));
    };
    let is_ffi = import_is_ffi(clean_path) || import_is_ffi(replacement);

    let use_start = item.span.start.0 as usize;
    let use_end = item.span.end.0 as usize;
    let old_slice = before.source[use_start..use_end].to_string();

    let new_slice = if let Some(gi) = group_item {
        if let Some(pos) = u.group.iter().position(|g| g.name == gi) {
            let mut items_str: Vec<String> = u
                .group
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    if i == pos {
                        replacement.to_string()
                    } else {
                        match &g.alias {
                            Some(a) => format!("{} as {}", g.name, a),
                            None => g.name.clone(),
                        }
                    }
                })
                .collect();
            if u.group.len() == 1 {
                format!("use {replacement};")
            } else {
                let _ = &mut items_str;
                format!("use {clean_path}::{{{}}};", items_str.join(", "))
            }
        } else {
            return Err(EditError::symbol_not_found(format!(
                "item `{gi}` not found in grouped import `{clean_path}`"
            )));
        }
    } else {
        format_use_import(replacement, alias, &[])
    };

    Ok((
        vec![BytePatch {
            start_byte: use_start,
            end_byte: use_end,
            expected_old_text: old_slice,
            new_text: new_slice.clone(),
            reason: format!("replace import `{clean_path}` with `{replacement}`"),
        }],
        format!("replaced import `{clean_path}` with `{new_slice}` (preserving inline comments)"),
        is_ffi,
    ))
}

/// Checks whether `ident` appears as a non-`use` identifier token anywhere outside `ItemKind::Use` items.
fn identifier_referenced_outside_uses(index: &LosslessSourceIndex, ident: &str) -> bool {
    let use_ranges: Vec<(usize, usize)> = index
        .program
        .items
        .iter()
        .filter(|it| matches!(it.kind, ItemKind::Use(_)))
        .map(|it| (it.span.start.0 as usize, it.span.end.0 as usize))
        .collect();

    for tok in &index.tokens {
        if tok.kind != nexa_token::TokenKind::Identifier || tok.text != ident {
            continue;
        }
        let _ts = tok.span.start.0 as usize;
        let te = tok.span.end.0 as usize;
        let inside_use = use_ranges.iter().any(|&(us, ue)| te >= us && te <= ue);
        if !inside_use {
            return true;
        }
    }
    false
}
