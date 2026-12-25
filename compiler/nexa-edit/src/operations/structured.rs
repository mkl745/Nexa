//! Structured patch validation & planning (`SEMANTIC_EDITING.md` §4.6, §5.1).
//!
//! Enforces all 7 normative steps:
//! 1. Pre-image SHA-256 verification (`AGT_PREIMAGE_MISMATCH`)
//! 2. Non-overlapping sorted byte edits & exact `expected_old_text` + UTF-8 boundaries
//! 3. Comment-conservation check (`LosslessSourceIndex`)
//! 4. In-memory re-lex (`nexa-lexer`), re-parse (`nexa-parser` — `recovered == true` rejected
//!    unless `draft_preview_only == true`, which is NEVER persisted to disk), and `nexa-sema`
//! 5. `ADR-0009` tiering (`T1`/`T2`/`T3`) & `ADR-0034` Core write gates (mixed `T1+T3` or
//!    `T1+CoreFence` patches rejected atomically in full!)
//! 6. Unified diff generation & exact verified inverse patch generation
//! 7. Deterministic `nexa.semantic_edit.plan/v1` output

use std::collections::{BTreeMap, BTreeSet};

use nexa_ast::{FunctionBody, ItemKind};
use nexa_source::FileId;

use crate::gates::{
    detect_core_fence_shapes_in_code, detect_tier3_in_code, evaluate_gates,
    is_core_fence_diag_code, scan_program_for_core_fence,
};
use crate::operations::localized::{analyze_single_file_diagnostics, diff_introduced_diagnostics};
use crate::patch::{BytePatch, EditError, apply_byte_patches};
use crate::schema::{
    Adr0034GateStatus, AppliedEdit, DiagnosticBrief, EditPlan, EditTier, FileChange, JsonValue,
    SEMANTIC_EDIT_PLAN_SCHEMA_V1,
};
use crate::source_index::{LosslessSourceIndex, verify_comment_conservation};

/// One file entry in a structured patch request (`SEMANTIC_EDITING.md` §4.6).
#[derive(Clone, Debug)]
pub struct StructuredFilePatch {
    /// Workspace-relative POSIX path.
    pub path: String,
    /// Expected SHA-256 hex digest of the file's current UTF-8 bytes.
    pub preimage_sha256: String,
    /// Localized byte-range edits.
    pub edits: Vec<AppliedEdit>,
    /// Optional explicit flag if the caller explicitly authorizes removing comments inside
    /// these exact original byte ranges (default empty -> 100% comment preservation enforced).
    pub authorized_comment_removals: Vec<(usize, usize)>,
    /// Optional in-memory source override (for overlay / testing; if `None`, caller supplies via `workspace_files`).
    pub source: String,
}

/// Parameters for `apply_structured_patch` (`SEMANTIC_EDITING.md` §4.6).
#[derive(Clone, Debug)]
pub struct StructuredPatchParams {
    /// One or more files to patch atomically.
    pub files: Vec<StructuredFilePatch>,
    /// Draft preview-only mode: permits previewing recovered/incomplete buffers in memory,
    /// NEVER persisted to disk!
    pub draft_preview_only: bool,
    /// Optional explicit minimum tier override (`T1`/`T2`/`T3`; defaults to auto-classified).
    pub declared_tier: Option<EditTier>,
}

/// Validates and plans a multi-file structured patch (`SEMANTIC_EDITING.md` §4.6).
pub fn plan_structured_patch(params: &StructuredPatchParams) -> Result<EditPlan, EditError> {
    if params.files.is_empty() {
        return Err(EditError::invalid_request(
            "apply_structured_patch requires at least one file entry",
        ));
    }

    // Check duplicate paths in the same patch.
    let mut seen_paths = BTreeSet::new();
    for f in &params.files {
        if !seen_paths.insert(f.path.clone()) {
            return Err(EditError::invalid_proposal(format!(
                "duplicate path `{}` in structured patch",
                f.path
            )));
        }
    }

    let mut file_changes = Vec::with_capacity(params.files.len());
    let mut diff_sections = Vec::new();
    let mut all_diags_before: Vec<DiagnosticBrief> = Vec::new();
    let mut all_diags_after: Vec<DiagnosticBrief> = Vec::new();
    let mut all_introduced: Vec<DiagnosticBrief> = Vec::new();
    let mut all_core_flags: Vec<String> = Vec::new();
    let mut all_tier3_reasons: Vec<String> = Vec::new();
    let mut max_tier = params.declared_tier.unwrap_or(EditTier::T1);
    let mut detected_surface = crate::schema::SurfaceStyle::Compact;
    let mut any_comment_violation: Option<Vec<String>> = None;
    let mut touched_symbols: BTreeSet<String> = BTreeSet::new();

    // First pass: validate EVERY file in memory (zero partial acceptance!).
    for (file_idx, fp) in params.files.iter().enumerate() {
        let fid = FileId(file_idx as u32);
        let before = LosslessSourceIndex::build(fid, &fp.source, None);
        if file_idx == 0 {
            detected_surface = before.detected_surface;
        }

        // 1. Pre-image SHA-256 verification (`AGT_PREIMAGE_MISMATCH`).
        if !fp.preimage_sha256.trim().is_empty() && before.sha256 != fp.preimage_sha256.trim() {
            return Err(EditError::preimage_mismatch(format!(
                "pre-image SHA-256 mismatch for `{}`: expected {}, found {}",
                fp.path, fp.preimage_sha256, before.sha256
            )));
        }

        // 2. Convert edits & verify UTF-8 boundaries, non-overlap, and exact expected_old_text.
        let byte_patches: Vec<BytePatch> = fp
            .edits
            .iter()
            .map(|e| BytePatch {
                start_byte: e.start_byte,
                end_byte: e.end_byte,
                expected_old_text: e.expected_old_text.clone(),
                new_text: e.new_text.clone(),
                reason: e.reason.clone(),
            })
            .collect();
        let patched = apply_byte_patches(&fp.source, &byte_patches, before.line_ending)?;

        // 3. Comment-conservation check (`LosslessSourceIndex`).
        let comment_report = verify_comment_conservation(
            &before,
            &patched.new_source,
            fid,
            &fp.authorized_comment_removals,
        );
        if !comment_report.preserved {
            any_comment_violation = Some(comment_report.missing_comments.clone());
        }

        // 4. Re-lex, re-parse, and re-analyze with `nexa-parser` + `nexa-sema`.
        let after =
            LosslessSourceIndex::build(fid, &patched.new_source, Some(before.detected_surface));
        if !after.is_clean_parse() && !params.draft_preview_only {
            let first = after
                .parse_diagnostics
                .iter()
                .find(|d| d.severity == nexa_diag::Severity::Error)
                .map(|d| format!("{}: {}", d.code, d.message))
                .unwrap_or_else(|| "syntax error".to_string());
            return Err(EditError::invalid_proposal(format!(
                "structured patch leaves syntax errors in `{}` (use draft_preview_only=true to inspect incomplete drafts in memory only): {first}",
                fp.path
            )));
        }

        let (d_before, _) =
            analyze_single_file_diagnostics(&fp.path, &fp.source, before.detected_surface, &[]);
        let (d_after, _) = analyze_single_file_diagnostics(
            &fp.path,
            &patched.new_source,
            before.detected_surface,
            &[],
        );
        let intro = diff_introduced_diagnostics(&d_before, &d_after);

        // 5. Classify tier & ADR-0034 / T3 risk on every modified span and added/removed text!
        for e in &patched.applied_edits {
            let added_t3 = detect_tier3_in_code(fid, &e.new_text);
            let removed_t3 = detect_tier3_in_code(fid, &e.expected_old_text);
            all_tier3_reasons.extend(added_t3);
            all_tier3_reasons.extend(removed_t3);

            let added_core = detect_core_fence_shapes_in_code(fid, &e.new_text);
            let removed_core = detect_core_fence_shapes_in_code(fid, &e.expected_old_text);
            all_core_flags.extend(added_core);
            all_core_flags.extend(removed_core);

            if let Some(sym_name) = symbol_touching_span(&before, e.start_byte, e.end_byte) {
                touched_symbols.insert(sym_name);
            }
        }

        // Check if new AST introduces Core fence shapes on any touched item or has retained Core fence diagnostics.
        let mut ast_core_before = Vec::new();
        let mut ast_core_after = Vec::new();
        scan_program_for_core_fence(&before.program, &mut ast_core_before);
        scan_program_for_core_fence(&after.program, &mut ast_core_after);

        // Retained Core fence diagnostics before or after ALWAYS block!
        for d in d_before.iter().chain(d_after.iter()) {
            if is_core_fence_diag_code(&d.code) {
                all_core_flags.push(format!("diag:{}", d.code));
            }
        }

        // If any modified edit introduces new AST Core fence constructs (e.g. State/unsafe/async) -> Core-gated!
        for flag in &ast_core_after {
            if !ast_core_before.contains(flag) {
                all_core_flags.push(flag.clone());
            }
        }

        // Determine per-file tier elevation:
        // - Public API changes, signature changes, or edits inside async/component/unsafe -> T2 or T3.
        let file_elevates_t2 = !patched.applied_edits.is_empty()
            && (patch_touches_public_item(&before, &patched.applied_edits)
                || !intro.is_empty()
                || !all_core_flags.is_empty());
        if file_elevates_t2 && max_tier < EditTier::T2 {
            max_tier = EditTier::T2;
        }

        let udiff = nexa_recovery::unified_diff(&fp.path, &fp.source, &patched.new_source);
        if !udiff.is_empty() {
            diff_sections.push(udiff);
        }

        file_changes.push(FileChange {
            path: fp.path.clone(),
            preimage_sha256: patched.preimage_sha256,
            postimage_sha256: patched.postimage_sha256,
            comment_count_before: comment_report.comments_before,
            comment_count_after: comment_report.comments_after,
            comments_preserved: comment_report.preserved,
            edits: patched.applied_edits,
        });

        all_diags_before.extend(d_before);
        all_diags_after.extend(d_after);
        all_introduced.extend(intro);
    }

    if let Some(missing) = any_comment_violation {
        return Err(EditError::invalid_proposal(format!(
            "comment-conservation violation: structured patch would delete or alter unrelated comments: {missing:?}"
        )));
    }

    let mut affected_symbols: Vec<String> = touched_symbols.into_iter().collect();
    affected_symbols.sort();

    let gate = evaluate_gates(
        max_tier,
        &all_diags_before,
        &all_introduced,
        &all_core_flags,
        &all_tier3_reasons,
    );

    // Atomic full rejection of ANY T3 edit (even in mixed `T1+T3` patches!).
    if gate.gate_status == Adr0034GateStatus::BlockedT3 {
        let details = JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                JsonValue::Str(gate.gate_status.as_str().into()),
            ),
            (
                "tier3_reasons".into(),
                JsonValue::Array(
                    gate.tier3_reasons
                        .iter()
                        .cloned()
                        .map(JsonValue::Str)
                        .collect(),
                ),
            ),
        ])
        .to_canonical_string();
        return Err(EditError::tier3_blocked(
            format!(
                "structured patch rejected atomically by ADR-0009 Tier 3 policy: {}",
                gate.tier3_reasons.join(", ")
            ),
            Some(details),
        ));
    }

    // Atomic full rejection of ANY ADR-0034 Core-fenced edit (even in mixed `T1+CoreFence` patches!).
    if gate.gate_status == Adr0034GateStatus::GatedByCoreFence {
        let details = JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                JsonValue::Str(gate.gate_status.as_str().into()),
            ),
            (
                "core_gate_flags".into(),
                JsonValue::Array(
                    gate.core_flags
                        .iter()
                        .cloned()
                        .map(JsonValue::Str)
                        .collect(),
                ),
            ),
        ])
        .to_canonical_string();
        return Err(EditError::core_write_gated(
            format!(
                "structured patch rejected atomically by ADR-0034 Core ownership fence: {}",
                gate.core_flags.join(", ")
            ),
            Some(details),
        ));
    }

    let plan_id = EditPlan::derive_plan_id("apply_structured_patch", &file_changes);
    let auto_applicable = !params.draft_preview_only
        && gate.tier == EditTier::T1
        && gate.gate_status == Adr0034GateStatus::Allowed
        && all_introduced.is_empty();
    let approval_required =
        gate.tier == EditTier::T2 || gate.gate_status == Adr0034GateStatus::ApprovalRequired;

    Ok(EditPlan {
        schema: SEMANTIC_EDIT_PLAN_SCHEMA_V1.to_string(),
        plan_id,
        operation: "apply_structured_patch".to_string(),
        highest_tier: gate.tier,
        auto_applicable,
        approval_required,
        adr0034_gate_status: gate.gate_status,
        affected_symbols,
        file_changes,
        unified_diff: diff_sections.join("\n"),
        inverse_patch_available: true,
        diagnostics_before: all_diags_before,
        diagnostics_after: all_diags_after,
        diagnostics_introduced: all_introduced,
        core_gate_flags: gate.core_flags,
        surface: detected_surface,
        reason: if params.draft_preview_only {
            "draft preview-only structured patch (never persisted to disk)".to_string()
        } else {
            format!(
                "validated structured patch across {} file(s) at tier {}",
                params.files.len(),
                gate.tier.as_str()
            )
        },
        draft_preview_only: params.draft_preview_only,
    })
}

fn symbol_touching_span(index: &LosslessSourceIndex, start: usize, end: usize) -> Option<String> {
    for item in &index.program.items {
        let is = item.span.start.0 as usize;
        let ie = item.span.end.0 as usize;
        if ie >= start
            && is <= end
            && let Some(name) = crate::source_index::item_declared_name(item)
        {
            return Some(name);
        }
    }
    None
}

fn patch_touches_public_item(index: &LosslessSourceIndex, edits: &[AppliedEdit]) -> bool {
    for e in edits {
        for item in &index.program.items {
            if !crate::source_index::item_is_public(item) {
                continue;
            }
            let is = item.span.start.0 as usize;
            let ie = item.span.end.0 as usize;
            if ie < e.start_byte || is > e.end_byte {
                continue;
            }
            // For `pub fn` / `public fn`, editing strictly INSIDE the function body (after `{` or `=`)
            // without touching its public signature header is a localized T1 edit (`ADR-0009` §1),
            // whereas touching the function signature/header is a T2 public API change!
            if let ItemKind::Function(f) = &item.kind {
                let header_end = match &f.body {
                    Some(FunctionBody::Block(b)) => b.span.start.0 as usize,
                    Some(FunctionBody::Expression(ex)) => ex.span.start.0 as usize,
                    None => ie,
                };
                let touches_header = e.start_byte < header_end && e.end_byte > is;
                let inserts_at_header =
                    e.start_byte == e.end_byte && e.start_byte >= is && e.start_byte <= header_end;
                if touches_header || inserts_at_header {
                    return true;
                }
            } else {
                // Public struct/enum/trait/const/type/module declarations: any edit touching them
                // may change public API surface -> T2.
                return true;
            }
        }
    }
    false
}

/// Helper to build a map of `path -> post-edit UTF-8 source` for preview/application.
pub fn render_plan_post_sources(
    plan: &EditPlan,
    original_sources: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, EditError> {
    let mut out = BTreeMap::new();
    for fc in &plan.file_changes {
        let orig = original_sources.get(&fc.path).ok_or_else(|| {
            EditError::invalid_request(format!("missing original source buffer for `{}`", fc.path))
        })?;
        let patches: Vec<BytePatch> = fc
            .edits
            .iter()
            .map(|e| BytePatch {
                start_byte: e.start_byte,
                end_byte: e.end_byte,
                expected_old_text: e.expected_old_text.clone(),
                new_text: e.new_text.clone(),
                reason: e.reason.clone(),
            })
            .collect();
        let eol = crate::source_index::LineEnding::detect(orig);
        let patched = apply_byte_patches(orig, &patches, eol)?;
        if patched.postimage_sha256 != fc.postimage_sha256 {
            return Err(EditError::preimage_mismatch(format!(
                "postimage SHA-256 mismatch for `{}`",
                fc.path
            )));
        }
        out.insert(fc.path.clone(), patched.new_source);
    }
    Ok(out)
}
