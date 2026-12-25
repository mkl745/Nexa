//! Write-gated Agent API handlers for semantic editing, structured patch
//! preview/apply, and byte-exact rollback (`AGENT_API.md` §4.10–§4.11,
//! `SEMANTIC_EDITING.md` §4–§6, `ADR-0009`, `ADR-0034`, `ADR-0042`).
//!
//! Implemented methods (all require `--allow-writes` at the session boundary;
//! read-only sessions reject every call with `AGT_WRITES_DISABLED` `-32003`):
//! - `edit/refactor`   (`nexa.agent.patch/v1` + `nexa.semantic_edit.plan/v1`; strictly preview-only, never mutates disk)
//! - `patch/preview`   (`nexa.agent.patch/v1` + `nexa.semantic_edit.plan/v1`; validates structured patch / plan / op in memory)
//! - `patch/apply`     (`nexa.agent.patch/v1` + `nexa.semantic_edit.plan/v1`; atomic `.nexa/agent-tx/` apply with ADR-0009 T0–T3 & ADR-0034 gates)
//! - `patch/rollback`  (`nexa.agent.patch/v1` + `nexa.semantic_edit.rollback/v1`; SHA-256 verified byte-exact rollback)

use std::collections::BTreeMap;
use std::fs;

use nexa_edit::operations::localized::{
    AddDeclarationParams, DeclAnchor, FormatRegionParams, ImportAction, RemoveDeclarationParams,
    UpdateImportParams, add_declaration, format_affected_region, remove_declaration, update_import,
};
use nexa_edit::operations::semantic::{
    ChangeTypeParams, ExtractFunctionParams, RenameSymbolParams, change_type, extract_function,
    rename_symbol,
};
use nexa_edit::operations::structured::{
    StructuredFilePatch, StructuredPatchParams, plan_structured_patch,
};
use nexa_edit::patch::EditError;
use nexa_edit::schema::{
    Adr0034GateStatus, AppliedEdit, DiagnosticBrief, EditPlan, EditTier, FileChange,
    SEMANTIC_EDIT_OP_SCHEMA_V1, SEMANTIC_EDIT_PLAN_SCHEMA_V1, SEMANTIC_EDIT_ROLLBACK_SCHEMA_V1,
    SurfaceStyle,
};
use nexa_edit::surface::SurfaceTarget;
use nexa_edit::tx::{ApplyOptions, apply_edit_plan_to_workspace, rollback_workspace_transaction};

use crate::budget::Budget;
use crate::error::{AgentError, ErrorCode};
use crate::json::Json;
use crate::security::WorkspaceBoundary;
use crate::server::MethodOutput;
use crate::workspace::compute_lightweight_workspace_digest;

/// Normative schema identifier for Agent API patch / refactor responses.
pub const AGENT_PATCH_SCHEMA_V1: &str = "nexa.agent.patch/v1";

/// Translates a `nexa-edit::EditError` into a canonical `nexa-agent::AgentError`
/// with the exact JSON-RPC numeric code and `AGT_*` wire code from `AGENT_API.md` §3.3.
#[must_use]
pub fn edit_error_to_agent_error(err: EditError) -> AgentError {
    let edit_code = err.code;
    let base_details = |extra: Option<String>| -> Json {
        let mut fields: Vec<(&str, Json)> = vec![("edit_code", Json::str(edit_code))];
        if let Some(s) = extra
            && let Ok(parsed) = Json::parse_str(&s)
        {
            fields.push(("edit_details", parsed));
        }
        Json::object(fields)
    };

    match edit_code {
        "AGT_PATH_ESCAPE" => AgentError::new(ErrorCode::PathEscape, err.message)
            .with_details(base_details(err.details_json)),
        "AGT_SECRET_REDACTED" => AgentError::new(ErrorCode::SecretRedacted, err.message)
            .with_details(base_details(err.details_json)),
        "AGT_SYMBOL_NOT_FOUND" => AgentError::new(ErrorCode::SymbolNotFound, err.message)
            .with_details(base_details(err.details_json)),
        "AGT_CORE_WRITE_GATED" => AgentError::new(ErrorCode::CoreWriteGated, err.message)
            .with_details(base_details(err.details_json))
            .with_hint("ADR-0034 Core ownership fence blocks this edit fail-closed; perform manually or after Core debt closure"),
        "AGT_APPROVAL_REQUIRED" => AgentError::new(ErrorCode::ApprovalRequired, err.message)
            .with_details(base_details(err.details_json))
            .with_hint("pass `approved: true` or a non-empty `approval_token` to approve this T2 edit"),
        "AGT_TIER3_BLOCKED" => AgentError::new(ErrorCode::Tier3Blocked, err.message)
            .with_details(base_details(err.details_json))
            .with_hint("ADR-0009 Tier 3 behavior-sensitive / unsafe / FFI edits are hard-blocked and cannot be applied"),
        "AGT_PREIMAGE_MISMATCH" => AgentError::new(ErrorCode::PreimageMismatch, err.message)
            .with_details(base_details(err.details_json))
            .with_hint("file SHA-256 changed since planning/preview; re-run patch/preview against current file contents"),
        "AGT_WRITES_DISABLED" => AgentError::new(ErrorCode::WritesDisabled, err.message)
            .with_details(base_details(err.details_json)),
        "AGT_UNSUPPORTED_CAPABILITY" => AgentError::new(ErrorCode::UnsupportedCapability, err.message)
            .with_details(base_details(err.details_json)),
        _ => AgentError::new(ErrorCode::InvalidParams, err.message)
            .with_details(base_details(err.details_json)),
    }
}

/// `edit/refactor` (`nexa.agent.patch/v1`, `AGENT_API.md` §4.10).
///
/// Produces a structured, previewable refactoring plan in memory and NEVER
/// mutates files on disk (even when `dry_run: false` is passed; callers commit
/// via `patch/apply` with explicit approval when required).
pub fn handle_edit_refactor(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    _budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let dry_run = opt_bool(params, "dry_run", true)?;
    let (op_name, op_params) = extract_operation_and_params(params)?;
    let changed_files =
        crate::workspace::parse_changed_files_param(boundary, params.get("changed_files"))?;
    let plan = plan_semantic_operation(boundary, &op_name, &op_params, &changed_files)?;
    build_patch_method_output(boundary, &plan, "refactor_preview", dry_run, None, None)
}

/// `patch/preview` (`nexa.agent.patch/v1`, `AGENT_API.md` §4.11).
///
/// Validates a structured patch (`files`), a previously generated `plan`, a
/// semantic edit `operation` + `params`, or a `changed_files` overlay against
/// current file pre-images, parser, sema, comment conservation, ADR-0009 tier
/// policy, and ADR-0034 Core gates strictly in memory without touching disk.
pub fn handle_patch_preview(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    _budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let changed_files =
        crate::workspace::parse_changed_files_param(boundary, params.get("changed_files"))?;
    let plan = resolve_plan_from_request(boundary, params, &changed_files, true)?;
    build_patch_method_output(boundary, &plan, "preview", true, None, None)
}

/// `patch/apply` (`nexa.agent.patch/v1`, `AGENT_API.md` §4.11).
///
/// Applies a validated edit plan or structured patch atomically through
/// `.nexa/agent-tx/` (`TxStore::apply_transaction`) enforcing `--allow-writes`,
/// workspace containment, secret denylist, pre-image SHA-256 verification,
/// `ADR-0009` (`T1` opt-in, `T2` explicit approval, `T3` hard-blocked), and
/// `ADR-0034` fail-closed Core ownership gates (`AGT_CORE_WRITE_GATED`).
pub fn handle_patch_apply(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    _budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let changed_files =
        crate::workspace::parse_changed_files_param(boundary, params.get("changed_files"))?;
    if !changed_files.is_empty() {
        return Err(AgentError::invalid_params(
            "`changed_files` overlay is only supported in preview mode (`patch/preview` or `edit/refactor`); `patch/apply` verifies and writes real disk pre-images",
        ));
    }

    let mut plan = resolve_plan_from_request(boundary, params, &changed_files, false)?;

    // Optional caller-declared preimage verification map `{ "src/a.nx": "<sha>" }`.
    if let Some(Json::Object(expected_map)) = params.get("expected_preimages") {
        for (raw_path, val) in expected_map {
            let (abs, rel) = boundary.resolve_non_secret_path(raw_path)?;
            let expected_sha = val.as_str().ok_or_else(|| {
                AgentError::invalid_params(format!(
                    "`expected_preimages[\"{raw_path}\"]` must be a SHA-256 string"
                ))
            })?;
            let current_bytes = fs::read(&abs).unwrap_or_default();
            let current_hex = nexa_codegen::sha256::hex(&current_bytes);
            let norm_expected = expected_sha.strip_prefix("sha256:").unwrap_or(expected_sha);
            if current_hex != norm_expected {
                return Err(AgentError::new(
                    ErrorCode::PreimageMismatch,
                    format!(
                        "preimage SHA-256 mismatch for `{rel}`: expected `{expected_sha}`, disk has `sha256:{current_hex}`"
                    ),
                )
                .with_details(Json::object([
                    ("current_sha256", Json::str(format!("sha256:{current_hex}"))),
                    ("expected_sha256", Json::str(expected_sha)),
                    ("path", Json::str(rel.as_str())),
                ]))
                .with_hint("re-run patch/preview to refresh preimage_sha256 against current disk contents"));
            }
        }
    }

    // Also verify caller-supplied `preimage_sha256` fields on an already-built `plan`
    // against live disk bytes before invoking atomic commit.
    if params.contains_key("plan")
        && let Some(Json::Object(_)) = params.get("plan")
    {
        for fc in &plan.file_changes {
            let (abs, rel) = boundary.resolve_non_secret_path(&fc.path)?;
            let current_bytes = fs::read(&abs).unwrap_or_default();
            let current_hex = nexa_codegen::sha256::hex(&current_bytes);
            let norm_pre = fc
                .preimage_sha256
                .strip_prefix("sha256:")
                .unwrap_or(&fc.preimage_sha256);
            if current_hex != norm_pre {
                return Err(AgentError::new(
                    ErrorCode::PreimageMismatch,
                    format!(
                        "preimage SHA-256 mismatch for `{rel}`: plan expected `{}`, disk has `sha256:{current_hex}`",
                        fc.preimage_sha256
                    ),
                )
                .with_details(Json::object([
                    ("current_sha256", Json::str(format!("sha256:{current_hex}"))),
                    ("expected_sha256", Json::str(fc.preimage_sha256.as_str())),
                    ("path", Json::str(rel.as_str())),
                ])));
            }
        }
    }

    let approved =
        opt_bool(params, "approved", false)? || opt_bool(params, "explicit_approval", false)?;
    let approval_token = opt_str(params, "approval_token")?;

    let opts = ApplyOptions {
        trigger: "agent:patch/apply".to_string(),
        approved,
        approval_token,
        source_overrides: BTreeMap::new(),
    };

    let outcome = apply_edit_plan_to_workspace(boundary.root(), &plan, &opts)
        .map_err(edit_error_to_agent_error)?;

    plan = outcome.plan.clone();
    let audit_jsonl = outcome.audit_record_json.clone();
    build_patch_method_output(
        boundary,
        &plan,
        "applied",
        false,
        Some(&outcome.tx_id),
        Some(audit_jsonl),
    )
}

/// `patch/rollback` (`nexa.agent.patch/v1`, `AGENT_API.md` §4.11).
///
/// Reverses a previously recorded `tx_id` in `.nexa/agent-tx/` atomically after
/// verifying every affected file's current SHA-256 still matches the recorded
/// post-image digest (refuses to clobber manual user edits with `AGT_PREIMAGE_MISMATCH`).
pub fn handle_patch_rollback(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    _budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let tx_id = opt_str(params, "tx_id")?.ok_or_else(|| {
        AgentError::invalid_params("`patch/rollback` requires a non-empty `tx_id: string`")
    })?;
    if tx_id.trim().is_empty() {
        return Err(AgentError::invalid_params(
            "`tx_id` must be a non-empty transaction identifier",
        ));
    }
    let trigger = opt_str(params, "trigger")?.unwrap_or_else(|| "agent:patch/rollback".to_string());

    let outcome = rollback_workspace_transaction(boundary.root(), &tx_id, &trigger)
        .map_err(|err| map_rollback_error(&err, &tx_id))?;

    let ws_digest = compute_lightweight_workspace_digest(boundary);
    let scope_key = format!("patch/rollback:{tx_id}:{ws_digest}");
    let fp =
        nexa_codegen::sha256::hex(format!("{scope_key}:{}", outcome.audit_record_json).as_bytes());

    let restored_json: Vec<Json> = outcome
        .restored_files
        .iter()
        .map(|(p, sha)| {
            Json::object([
                ("path", Json::str(p.as_str())),
                ("restored_sha256", Json::str(sha.as_str())),
            ])
        })
        .collect();
    let restored_paths: Vec<Json> = outcome
        .restored_files
        .iter()
        .map(|(p, _)| Json::str(p.as_str()))
        .collect();

    let audit_json = Json::parse_str(&outcome.audit_record_json).unwrap_or(Json::Null);
    let rollback_obj = Json::object([
        ("audit_record", audit_json),
        ("rolled_back", Json::bool(outcome.rolled_back)),
        ("restored_files", Json::Array(restored_json)),
        ("schema", Json::str(SEMANTIC_EDIT_ROLLBACK_SCHEMA_V1)),
        ("tx_id", Json::str(outcome.tx_id.as_str())),
    ]);

    let data = Json::object([
        ("applied_tx_id", Json::str(outcome.tx_id.as_str())),
        ("changed_files", Json::Array(restored_paths)),
        ("mode", Json::str("rolled_back")),
        ("rollback", rollback_obj),
        ("rollback_available", Json::bool(false)),
        ("schema", Json::str(AGENT_PATCH_SCHEMA_V1)),
        (
            "schema_rollback",
            Json::str(SEMANTIC_EDIT_ROLLBACK_SCHEMA_V1),
        ),
        ("tx_id", Json::str(outcome.tx_id.as_str())),
    ]);

    Ok(MethodOutput {
        schema: AGENT_PATCH_SCHEMA_V1,
        data,
        snapshot: crate::protocol::SnapshotMeta {
            workspace_digest: format!("sha256:{ws_digest}"),
            input_fingerprint: format!("sha256:{fp}"),
        },
        truncation: None,
    })
}

fn map_rollback_error(err: &EditError, tx_id: &str) -> AgentError {
    let lower = err.message.to_ascii_lowercase();
    if err.code == "AGT_PREIMAGE_MISMATCH" {
        let mut fields = vec![
            ("tx_id", Json::str(tx_id)),
            ("edit_code", Json::str(err.code)),
        ];
        if let Some(dh) = &err.details_json
            && let Ok(j) = Json::parse_str(dh)
        {
            fields.push(("diff_hint", j));
        }
        return AgentError::new(ErrorCode::PreimageMismatch, err.message.clone())
            .with_details(Json::object(fields))
            .with_hint("user edits made after transaction apply were preserved; review manually before rolling back");
    }
    if err.code == "AGT_TX_NOT_FOUND"
        || lower.contains("not found")
        || lower.contains("unknown transaction")
    {
        return AgentError::new(
            ErrorCode::InvalidParams,
            format!("transaction `{tx_id}` not found in `.nexa/agent-tx/`"),
        )
        .with_details(Json::object([
            ("tx_id", Json::str(tx_id)),
            ("edit_code", Json::str(err.code)),
        ]));
    }
    edit_error_to_agent_error(err.clone())
}

fn build_patch_method_output(
    boundary: &WorkspaceBoundary,
    plan: &EditPlan,
    mode: &str,
    dry_run: bool,
    applied_tx_id: Option<&str>,
    audit_jsonl: Option<String>,
) -> Result<MethodOutput, AgentError> {
    let ws_digest = compute_lightweight_workspace_digest(boundary);
    let fp = nexa_codegen::sha256::hex(
        format!(
            "{ws_digest}:{mode}:{}:{}",
            plan.plan_id,
            applied_tx_id.unwrap_or("-")
        )
        .as_bytes(),
    );
    let plan_json =
        Json::parse_str(&plan.to_json_value().to_canonical_string()).unwrap_or(Json::Null);
    let changed_files: Vec<Json> = plan
        .file_changes
        .iter()
        .map(|fc| Json::str(fc.path.as_str()))
        .collect();
    let tier_str = plan.highest_tier.as_str();
    let gate_str = plan.adr0034_gate_status.as_str();

    let mut fields: Vec<(&str, Json)> = vec![
        ("adr0034_gate_status", Json::str(gate_str)),
        ("applied", Json::bool(applied_tx_id.is_some())),
        ("applied_tx_id", applied_tx_id.map_or(Json::Null, Json::str)),
        ("approval_required", Json::bool(plan.approval_required)),
        ("auto_applicable", Json::bool(plan.auto_applicable)),
        ("changed_files", Json::Array(changed_files)),
        (
            "comments_preserved",
            Json::bool(plan.file_changes.iter().all(|fc| fc.comments_preserved)),
        ),
        ("dry_run", Json::bool(dry_run)),
        ("highest_tier", Json::str(tier_str)),
        (
            "inverse_patch_available",
            Json::bool(plan.inverse_patch_available),
        ),
        ("mode", Json::str(mode)),
        ("operation", Json::str(plan.operation.as_str())),
        ("plan", plan_json),
        ("plan_id", Json::str(plan.plan_id.as_str())),
        ("rollback_available", Json::bool(applied_tx_id.is_some())),
        ("schema", Json::str(AGENT_PATCH_SCHEMA_V1)),
        ("schema_op", Json::str(SEMANTIC_EDIT_OP_SCHEMA_V1)),
        ("schema_plan", Json::str(SEMANTIC_EDIT_PLAN_SCHEMA_V1)),
        ("unified_diff", Json::str(plan.unified_diff.as_str())),
    ];
    if let Some(tx) = applied_tx_id {
        fields.push(("tx_id", Json::str(tx)));
    }
    if let Some(audit_line) = audit_jsonl
        && let Ok(audit_json) = Json::parse_str(&audit_line)
    {
        fields.push(("audit_record", audit_json));
    }

    Ok(MethodOutput {
        schema: AGENT_PATCH_SCHEMA_V1,
        data: Json::object(fields),
        snapshot: crate::protocol::SnapshotMeta {
            workspace_digest: format!("sha256:{ws_digest}"),
            input_fingerprint: format!("sha256:{fp}"),
        },
        truncation: None,
    })
}

fn resolve_plan_from_request(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    changed_files: &BTreeMap<String, Option<String>>,
    is_preview: bool,
) -> Result<EditPlan, AgentError> {
    // 1. Explicit `plan` object (`nexa.semantic_edit.plan/v1`).
    if let Some(plan_val) = params.get("plan") {
        let mut plan = parse_plan_json(plan_val)?;
        for fc in &mut plan.file_changes {
            let (_, rel) = boundary.resolve_non_secret_path(&fc.path)?;
            fc.path = rel;
        }
        if is_preview {
            plan.draft_preview_only = true;
        }
        return Ok(plan);
    }

    // 2. Explicit `files: [...]` structured patch (`SEMANTIC_EDITING.md §4.6`).
    if let Some(files_val) = params.get("files") {
        return plan_structured_patch_from_json(
            boundary,
            files_val,
            changed_files,
            params,
            is_preview,
        );
    }

    // 3. Semantic edit `operation` + `params` (either nested under `op` / `params` or top-level).
    if params.contains_key("operation") || params.contains_key("op") {
        let (op_name, op_params) = extract_operation_and_params(params)?;
        return plan_semantic_operation(boundary, &op_name, &op_params, changed_files);
    }

    // 4. In `patch/preview`, if `changed_files` overlay was supplied, compute exact
    // minimal structured patch diff against current disk pre-images!
    if is_preview && !changed_files.is_empty() {
        return plan_from_changed_files_diff(boundary, changed_files);
    }

    Err(AgentError::invalid_params(
        "patch request requires one of: `files` (structured patch), `plan` (edit plan), `operation` + `params`, or `changed_files` (preview only)",
    )
    .with_hint("pass `files: [{ path, preimage_sha256, edits: [...] }]`, `plan: {...}`, or `operation: \"add_declaration\"|...`"))
}

fn plan_from_changed_files_diff(
    boundary: &WorkspaceBoundary,
    changed_files: &BTreeMap<String, Option<String>>,
) -> Result<EditPlan, AgentError> {
    let mut file_patches = Vec::new();
    for (rel, new_content_opt) in changed_files {
        let Some(new_content) = new_content_opt else {
            return Err(AgentError::invalid_params(format!(
                "`changed_files` deletion of `{rel}` is not supported by structured patch preview"
            )));
        };
        let (abs, norm_rel) = boundary.resolve_non_secret_path(rel)?;
        let old_content = if abs.is_file() {
            fs::read_to_string(&abs).map_err(|e| {
                AgentError::invalid_params(format!("cannot read `{norm_rel}` from disk: {e}"))
            })?
        } else {
            String::new()
        };
        let pre_sha = nexa_codegen::sha256::hex(old_content.as_bytes());
        let edits = minimal_diff_edits(&old_content, new_content);
        if edits.is_empty() {
            continue;
        }
        file_patches.push(StructuredFilePatch {
            path: norm_rel,
            preimage_sha256: pre_sha,
            edits,
            authorized_comment_removals: Vec::new(),
            source: old_content,
        });
    }
    if file_patches.is_empty() {
        return Err(AgentError::invalid_params(
            "`changed_files` produces zero byte changes relative to disk",
        ));
    }
    plan_structured_patch(&StructuredPatchParams {
        files: file_patches,
        draft_preview_only: true,
        declared_tier: None,
    })
    .map_err(edit_error_to_agent_error)
}

/// Computes a deterministic single-span minimal byte splice covering the differing
/// prefix and suffix of `old_text` vs `new_text` on valid UTF-8 char boundaries.
fn minimal_diff_edits(old_text: &str, new_text: &str) -> Vec<AppliedEdit> {
    if old_text == new_text {
        return Vec::new();
    }
    let ob = old_text.as_bytes();
    let nb = new_text.as_bytes();
    let mut prefix = 0usize;
    while prefix < ob.len() && prefix < nb.len() && ob[prefix] == nb[prefix] {
        prefix += 1;
    }
    while prefix > 0 && (!old_text.is_char_boundary(prefix) || !new_text.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let mut suffix = 0usize;
    while suffix < (ob.len() - prefix)
        && suffix < (nb.len() - prefix)
        && ob[ob.len() - 1 - suffix] == nb[nb.len() - 1 - suffix]
    {
        suffix += 1;
    }
    while suffix > 0
        && (!old_text.is_char_boundary(ob.len() - suffix)
            || !new_text.is_char_boundary(nb.len() - suffix))
    {
        suffix -= 1;
    }
    let old_end = ob.len() - suffix;
    let new_end = nb.len() - suffix;
    vec![AppliedEdit {
        start_byte: prefix,
        end_byte: old_end,
        expected_old_text: old_text[prefix..old_end].to_string(),
        new_text: new_text[prefix..new_end].to_string(),
        reason: "preview changed_files diff".to_string(),
    }]
}

fn plan_structured_patch_from_json(
    boundary: &WorkspaceBoundary,
    files_val: &Json,
    overlay: &BTreeMap<String, Option<String>>,
    params: &BTreeMap<String, Json>,
    is_preview: bool,
) -> Result<EditPlan, AgentError> {
    let Json::Array(arr) = files_val else {
        return Err(AgentError::invalid_params(
            "`files` must be a non-empty array of file patch objects",
        ));
    };
    if arr.is_empty() {
        return Err(AgentError::invalid_params(
            "`files` array must not be empty",
        ));
    }

    let draft_only = opt_bool(params, "draft_preview_only", is_preview)?;
    let mut file_patches = Vec::with_capacity(arr.len());

    for item in arr {
        let obj = item.as_object().ok_or_else(|| {
            AgentError::invalid_params("each element of `files` must be a JSON object")
        })?;
        let raw_path = obj
            .get("path")
            .and_then(Json::as_str)
            .ok_or_else(|| AgentError::invalid_params("file patch entry missing string `path`"))?;
        let (abs, rel) = boundary.resolve_non_secret_path(raw_path)?;

        let source = if let Some(ov) = overlay.get(&rel) {
            ov.clone().ok_or_else(|| {
                AgentError::invalid_params(format!("target file `{rel}` is deleted by overlay"))
            })?
        } else if abs.is_file() {
            fs::read_to_string(&abs).map_err(|e| {
                AgentError::invalid_params(format!("cannot read target file `{rel}`: {e}"))
            })?
        } else if let Some(initial) = obj.get("content").and_then(Json::as_str) {
            initial.to_string()
        } else {
            return Err(AgentError::invalid_params(format!(
                "target file `{rel}` does not exist in workspace"
            )));
        };

        let preimage_sha256 = if let Some(s) = obj.get("preimage_sha256").and_then(Json::as_str) {
            s.to_string()
        } else {
            nexa_codegen::sha256::hex(source.as_bytes())
        };
        let edits_val = obj.get("edits").ok_or_else(|| {
            AgentError::invalid_params(format!("file patch entry `{rel}` missing `edits` array"))
        })?;
        let edits = parse_applied_edits_array(edits_val)?;

        file_patches.push(StructuredFilePatch {
            path: rel,
            preimage_sha256,
            edits,
            authorized_comment_removals: Vec::new(),
            source,
        });
    }

    plan_structured_patch(&StructuredPatchParams {
        files: file_patches,
        draft_preview_only: draft_only,
        declared_tier: None,
    })
    .map_err(edit_error_to_agent_error)
}

fn parse_applied_edits_array(val: &Json) -> Result<Vec<AppliedEdit>, AgentError> {
    let Json::Array(arr) = val else {
        return Err(AgentError::invalid_params("`edits` must be a JSON array"));
    };
    let mut out = Vec::with_capacity(arr.len());
    for e in arr {
        let obj = e
            .as_object()
            .ok_or_else(|| AgentError::invalid_params("each edit entry must be a JSON object"))?;
        let start_byte = obj
            .get("start_byte")
            .and_then(Json::as_u64)
            .ok_or_else(|| AgentError::invalid_params("edit missing integer `start_byte`"))?
            as usize;
        let end_byte = obj
            .get("end_byte")
            .and_then(Json::as_u64)
            .ok_or_else(|| AgentError::invalid_params("edit missing integer `end_byte`"))?
            as usize;
        let expected_old_text = obj
            .get("expected_old_text")
            .and_then(Json::as_str)
            .ok_or_else(|| AgentError::invalid_params("edit missing string `expected_old_text`"))?
            .to_string();
        let new_text = obj
            .get("new_text")
            .and_then(Json::as_str)
            .ok_or_else(|| AgentError::invalid_params("edit missing string `new_text`"))?
            .to_string();
        let reason = obj
            .get("reason")
            .and_then(Json::as_str)
            .unwrap_or("structured patch edit")
            .to_string();
        out.push(AppliedEdit {
            start_byte,
            end_byte,
            expected_old_text,
            new_text,
            reason,
        });
    }
    Ok(out)
}

fn parse_diagnostic_briefs(val: Option<&Json>) -> Vec<DiagnosticBrief> {
    let Some(Json::Array(arr)) = val else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let o = item.as_object()?;
            Some(DiagnosticBrief {
                code: o.get("code")?.as_str()?.to_string(),
                severity: o
                    .get("severity")
                    .and_then(Json::as_str)
                    .unwrap_or("error")
                    .to_string(),
                message: o
                    .get("message")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string(),
                line: o.get("line").and_then(Json::as_u64).map(|n| n as u32),
                column: o.get("column").and_then(Json::as_u64).map(|n| n as u32),
            })
        })
        .collect()
}

fn parse_plan_json(val: &Json) -> Result<EditPlan, AgentError> {
    let obj = val.as_object().ok_or_else(|| {
        AgentError::invalid_params("`plan` must be a `nexa.semantic_edit.plan/v1` JSON object")
    })?;
    let schema = obj.get("schema").and_then(Json::as_str).unwrap_or("");
    if !schema.is_empty() && schema != SEMANTIC_EDIT_PLAN_SCHEMA_V1 {
        return Err(AgentError::invalid_params(format!(
            "unsupported plan schema `{schema}` (expected `{SEMANTIC_EDIT_PLAN_SCHEMA_V1}`)"
        )));
    }
    let plan_id = obj
        .get("plan_id")
        .and_then(Json::as_str)
        .unwrap_or("plan-agent-imported")
        .to_string();
    let operation = obj
        .get("operation")
        .and_then(Json::as_str)
        .ok_or_else(|| AgentError::invalid_params("plan missing string `operation`"))?
        .to_string();
    let highest_tier = match obj.get("highest_tier").and_then(Json::as_str) {
        Some("T0") => EditTier::T0,
        Some("T1") | None => EditTier::T1,
        Some("T2") => EditTier::T2,
        Some("T3") => EditTier::T3,
        Some(other) => {
            return Err(AgentError::invalid_params(format!(
                "invalid `highest_tier` `{other}`"
            )));
        }
    };
    let gate_status = match obj.get("adr0034_gate_status").and_then(Json::as_str) {
        Some("allowed") | None => Adr0034GateStatus::Allowed,
        Some("approval_required") => Adr0034GateStatus::ApprovalRequired,
        Some("gated_by_core_fence") => Adr0034GateStatus::GatedByCoreFence,
        Some("blocked_t3") => Adr0034GateStatus::BlockedT3,
        Some(other) => {
            return Err(AgentError::invalid_params(format!(
                "invalid `adr0034_gate_status` `{other}`"
            )));
        }
    };
    let affected_symbols = obj
        .get("affected_symbols")
        .and_then(Json::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Json::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();
    let file_changes_arr = obj
        .get("file_changes")
        .and_then(Json::as_array)
        .ok_or_else(|| AgentError::invalid_params("plan missing `file_changes` array"))?;
    let mut file_changes = Vec::with_capacity(file_changes_arr.len());
    for fc_val in file_changes_arr {
        let fc = fc_val.as_object().ok_or_else(|| {
            AgentError::invalid_params("plan `file_changes` elements must be objects")
        })?;
        let path = fc
            .get("path")
            .and_then(Json::as_str)
            .ok_or_else(|| AgentError::invalid_params("file_change missing `path`"))?
            .to_string();
        let preimage_sha256 = fc
            .get("preimage_sha256")
            .and_then(Json::as_str)
            .ok_or_else(|| AgentError::invalid_params("file_change missing `preimage_sha256`"))?
            .to_string();
        let postimage_sha256 = fc
            .get("postimage_sha256")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        let edits = parse_applied_edits_array(
            fc.get("edits")
                .ok_or_else(|| AgentError::invalid_params("file_change missing `edits`"))?,
        )?;
        let comment_count_before = fc
            .get("comment_count_before")
            .and_then(Json::as_u64)
            .unwrap_or(0) as usize;
        let comment_count_after = fc
            .get("comment_count_after")
            .and_then(Json::as_u64)
            .unwrap_or(0) as usize;
        let comments_preserved = fc
            .get("comments_preserved")
            .and_then(Json::as_bool)
            .unwrap_or(true);
        file_changes.push(FileChange {
            path,
            preimage_sha256,
            postimage_sha256,
            comment_count_before,
            comment_count_after,
            comments_preserved,
            edits,
        });
    }
    let unified_diff = obj
        .get("unified_diff")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let inverse_patch_available = obj
        .get("inverse_patch_available")
        .and_then(Json::as_bool)
        .unwrap_or(true);
    let core_gate_flags = obj
        .get("core_gate_flags")
        .and_then(Json::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Json::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();
    let surface = match obj.get("surface").and_then(Json::as_str) {
        Some("compact") => SurfaceStyle::Compact,
        Some("pro") => SurfaceStyle::Pro,
        _ => SurfaceStyle::Mixed,
    };
    let auto_applicable = obj
        .get("auto_applicable")
        .and_then(Json::as_bool)
        .unwrap_or(
            matches!(highest_tier, EditTier::T0 | EditTier::T1)
                && gate_status == Adr0034GateStatus::Allowed,
        );
    let approval_required = obj
        .get("approval_required")
        .and_then(Json::as_bool)
        .unwrap_or(
            highest_tier == EditTier::T2 || gate_status == Adr0034GateStatus::ApprovalRequired,
        );
    let draft_preview_only = obj
        .get("draft_preview_only")
        .and_then(Json::as_bool)
        .unwrap_or(false);
    let reason = obj
        .get("reason")
        .and_then(Json::as_str)
        .unwrap_or("imported edit plan")
        .to_string();

    Ok(EditPlan {
        schema: SEMANTIC_EDIT_PLAN_SCHEMA_V1.to_string(),
        plan_id,
        operation,
        highest_tier,
        auto_applicable,
        approval_required,
        adr0034_gate_status: gate_status,
        affected_symbols,
        file_changes,
        unified_diff,
        inverse_patch_available,
        diagnostics_before: parse_diagnostic_briefs(obj.get("diagnostics_before")),
        diagnostics_after: parse_diagnostic_briefs(obj.get("diagnostics_after")),
        diagnostics_introduced: parse_diagnostic_briefs(obj.get("diagnostics_introduced")),
        core_gate_flags,
        surface,
        reason,
        draft_preview_only,
    })
}

fn extract_operation_and_params(
    params: &BTreeMap<String, Json>,
) -> Result<(String, BTreeMap<String, Json>), AgentError> {
    if let Some(Json::Object(op_obj)) = params.get("op") {
        let kind = op_obj
            .get("kind")
            .and_then(Json::as_str)
            .ok_or_else(|| {
                AgentError::invalid_params(
                    "`op` (`nexa.semantic_edit.op/v1`) missing string `kind`",
                )
            })?
            .to_string();
        let mut inner = match op_obj.get("params") {
            Some(Json::Object(m)) => m.clone(),
            None | Some(Json::Null) => BTreeMap::new(),
            Some(_) => {
                return Err(AgentError::invalid_params(
                    "`op.params` must be a JSON object when present",
                ));
            }
        };
        if let Some(tp) = op_obj.get("target_path").and_then(Json::as_str) {
            inner
                .entry("path".to_string())
                .or_insert_with(|| Json::str(tp));
        }
        if let Some(sf) = op_obj.get("surface").and_then(Json::as_str) {
            inner
                .entry("surface".to_string())
                .or_insert_with(|| Json::str(sf));
        }
        if let Some(pre) = op_obj.get("preimage_sha256").and_then(Json::as_str) {
            inner
                .entry("preimage_sha256".to_string())
                .or_insert_with(|| Json::str(pre));
        }
        return Ok((kind, inner));
    }

    let op_name = opt_str(params, "operation")?.ok_or_else(|| {
        AgentError::invalid_params("missing string `operation` parameter for `edit/refactor`")
    })?;
    let op_params = match params.get("params") {
        Some(Json::Object(m)) => m.clone(),
        None | Some(Json::Null) => {
            let mut flat = params.clone();
            flat.remove("operation");
            flat.remove("dry_run");
            flat.remove("budget");
            flat.remove("max_bytes");
            flat.remove("max_items");
            flat.remove("accept_schema_major");
            flat.remove("changed_files");
            flat
        }
        Some(_) => {
            return Err(AgentError::invalid_params(
                "`params` must be a JSON object when present",
            ));
        }
    };
    Ok((op_name, op_params))
}

#[allow(clippy::too_many_lines)]
fn plan_semantic_operation(
    boundary: &WorkspaceBoundary,
    op_name: &str,
    op_params: &BTreeMap<String, Json>,
    overlay: &BTreeMap<String, Option<String>>,
) -> Result<EditPlan, AgentError> {
    let mut effective_params = op_params.clone();
    if !effective_params.contains_key("path")
        && let Some(sym_ref) = opt_str(op_params, "symbol_id")?
            .or(opt_str(op_params, "target_symbol_id")?)
            .or(opt_str(op_params, "qualified_name")?)
    {
        let (resolved_path, resolved_qname) =
            resolve_symbol_ref_in_workspace(boundary, &sym_ref, overlay)?;
        effective_params.insert("path".to_string(), Json::str(resolved_path));
        if !effective_params.contains_key("qualified_name") {
            effective_params.insert("qualified_name".to_string(), Json::str(resolved_qname));
        }
    }

    let mut peer_files: Vec<(String, String)> = Vec::new();
    if !opt_bool(op_params, "scope_is_file", false)? {
        collect_peer_sources(boundary, overlay, &mut peer_files);
    }

    match op_name {
        "add_declaration" => {
            let raw_path = req_str(&effective_params, "path")?;
            let (_, rel) = boundary.resolve_non_secret_path(&raw_path)?;
            let source = read_target_source(boundary, &rel, overlay)?;
            let anchor_str =
                opt_str(&effective_params, "anchor")?.unwrap_or_else(|| "end_of_file".to_string());
            let anchor = DeclAnchor::parse(&anchor_str).map_err(edit_error_to_agent_error)?;
            let source_text = req_str(&effective_params, "source_text")?;
            let surface = opt_surface(&effective_params)?;
            let plan = add_declaration(&AddDeclarationParams {
                path: rel,
                source,
                anchor,
                source_text,
                surface,
            })
            .map_err(edit_error_to_agent_error)?;
            verify_optional_preimage(&effective_params, &plan)?;
            Ok(plan)
        }
        "remove_declaration" => {
            let raw_path = req_str(&effective_params, "path")?;
            let (_, rel) = boundary.resolve_non_secret_path(&raw_path)?;
            let source = read_target_source(boundary, &rel, overlay)?;
            let target = opt_str(&effective_params, "qualified_name")?
                .or(opt_str(&effective_params, "name")?)
                .or(opt_str(&effective_params, "symbol_id")?)
                .ok_or_else(|| {
                    AgentError::invalid_params(
                        "`remove_declaration` requires `qualified_name`, `name`, or `symbol_id`",
                    )
                })?;
            let surface = opt_surface(&effective_params)?;
            let plan = remove_declaration(&RemoveDeclarationParams {
                path: rel,
                source,
                target,
                peer_files,
                surface,
            })
            .map_err(edit_error_to_agent_error)?;
            verify_optional_preimage(&effective_params, &plan)?;
            Ok(plan)
        }
        "update_import" => {
            let raw_path = req_str(&effective_params, "path")?;
            let (_, rel) = boundary.resolve_non_secret_path(&raw_path)?;
            let source = read_target_source(boundary, &rel, overlay)?;
            let action_str = req_str(&effective_params, "action")?;
            let action = match action_str.as_str() {
                "add" => ImportAction::Add,
                "remove" => ImportAction::Remove,
                "replace" => ImportAction::Replace,
                other => {
                    return Err(AgentError::invalid_params(format!(
                        "invalid import `action` `{other}` (expected `add`, `remove`, or `replace`)"
                    )));
                }
            };
            let import_path = req_str(&effective_params, "import_path")?;
            let alias = opt_str(&effective_params, "alias")?;
            let group_item = opt_str(&effective_params, "group_item")?;
            let replace_with = opt_str(&effective_params, "replace_with")?;
            let surface = opt_surface(&effective_params)?;
            let plan = update_import(&UpdateImportParams {
                path: rel,
                source,
                action,
                import_path,
                alias,
                group_item,
                replace_with,
                surface,
            })
            .map_err(edit_error_to_agent_error)?;
            verify_optional_preimage(&effective_params, &plan)?;
            Ok(plan)
        }
        "format_region" | "format_affected_region" => {
            let raw_path = req_str(&effective_params, "path")?;
            let (_, rel) = boundary.resolve_non_secret_path(&raw_path)?;
            let source = read_target_source(boundary, &rel, overlay)?;
            let start_byte = opt_usize(&effective_params, "start_byte")?.unwrap_or(0);
            let end_byte = opt_usize(&effective_params, "end_byte")?.unwrap_or(source.len());
            let surface = opt_surface(&effective_params)?;
            let plan = format_affected_region(&FormatRegionParams {
                path: rel,
                source,
                start_byte,
                end_byte,
                surface,
            })
            .map_err(edit_error_to_agent_error)?;
            verify_optional_preimage(&effective_params, &plan)?;
            Ok(plan)
        }
        "rename_symbol" | "rename" => {
            let new_name = req_str(&effective_params, "new_name")?;
            let symbol_id = opt_str(&effective_params, "symbol_id")?;
            let qualified_name = opt_str(&effective_params, "qualified_name")?
                .or(opt_str(&effective_params, "target")?)
                .unwrap_or_default();
            let scope_hint = opt_str(&effective_params, "scope_hint")?;
            let scope_str = opt_str(&effective_params, "scope")?;
            let include_peers = match scope_str.as_deref() {
                None | Some("workspace" | "package") => true,
                Some("file") => false,
                Some(other) => {
                    return Err(AgentError::invalid_params(format!(
                        "invalid rename `scope` `{other}` (expected `file` or `workspace`)"
                    )));
                }
            };
            let (rel, source) = if let Some(raw_path) = opt_str(&effective_params, "path")? {
                let (_, norm) = boundary.resolve_non_secret_path(&raw_path)?;
                let src = read_target_source(boundary, &norm, overlay)?;
                (norm, src)
            } else {
                let sym_ref = symbol_id.as_deref().unwrap_or(&qualified_name);
                let (norm, qn) = resolve_symbol_ref_in_workspace(boundary, sym_ref, overlay)?;
                let src = read_target_source(boundary, &norm, overlay)?;
                let qn_use = if qualified_name.is_empty() {
                    qn
                } else {
                    qualified_name
                };
                let plan = rename_symbol(&RenameSymbolParams {
                    path: norm,
                    source: src,
                    symbol_id,
                    qualified_name: qn_use,
                    scope_hint,
                    new_name,
                    peer_files: if include_peers {
                        peer_files
                    } else {
                        Vec::new()
                    },
                    surface: opt_surface(&effective_params)?,
                })
                .map_err(edit_error_to_agent_error)?;
                verify_optional_preimage(&effective_params, &plan)?;
                return Ok(plan);
            };
            let plan = rename_symbol(&RenameSymbolParams {
                path: rel,
                source,
                symbol_id,
                qualified_name,
                scope_hint,
                new_name,
                peer_files: if include_peers {
                    peer_files
                } else {
                    Vec::new()
                },
                surface: opt_surface(&effective_params)?,
            })
            .map_err(edit_error_to_agent_error)?;
            verify_optional_preimage(&effective_params, &plan)?;
            Ok(plan)
        }
        "change_type" => {
            let raw_path = req_str(&effective_params, "path")?;
            let (_, rel) = boundary.resolve_non_secret_path(&raw_path)?;
            let source = read_target_source(boundary, &rel, overlay)?;
            let target = opt_str(&effective_params, "target_symbol_id")?
                .or(opt_str(&effective_params, "qualified_name")?)
                .or(opt_str(&effective_params, "symbol_id")?)
                .or(opt_str(&effective_params, "target")?)
                .ok_or_else(|| {
                    AgentError::invalid_params(
                        "`change_type` requires `target_symbol_id`, `qualified_name`, or `target`",
                    )
                })?;
            let new_type = req_str(&effective_params, "new_type")?;
            let plan = change_type(&ChangeTypeParams {
                path: rel,
                source,
                target,
                new_type,
                peer_files,
                surface: opt_surface(&effective_params)?,
            })
            .map_err(edit_error_to_agent_error)?;
            verify_optional_preimage(&effective_params, &plan)?;
            Ok(plan)
        }
        "extract_function" => {
            let raw_path = req_str(&effective_params, "path")?;
            let (_, rel) = boundary.resolve_non_secret_path(&raw_path)?;
            let source = read_target_source(boundary, &rel, overlay)?;
            let (start_byte, end_byte) = if let Some(Json::Object(range)) =
                effective_params.get("range")
            {
                let s = range
                    .get("start_byte")
                    .and_then(Json::as_u64)
                    .ok_or_else(|| {
                        AgentError::invalid_params("`range.start_byte` must be an integer")
                    })? as usize;
                let e = range
                    .get("end_byte")
                    .and_then(Json::as_u64)
                    .ok_or_else(|| {
                        AgentError::invalid_params("`range.end_byte` must be an integer")
                    })? as usize;
                (s, e)
            } else {
                let s = opt_usize(&effective_params, "start_byte")?.ok_or_else(|| {
                        AgentError::invalid_params(
                            "`extract_function` requires `start_byte` and `end_byte` (or `range: { start_byte, end_byte }`)",
                        )
                    })?;
                let e = opt_usize(&effective_params, "end_byte")?.ok_or_else(|| {
                    AgentError::invalid_params("`extract_function` requires `end_byte`")
                })?;
                (s, e)
            };
            let new_fn_name = req_str(&effective_params, "new_fn_name")?;
            let vis_str =
                opt_str(&effective_params, "visibility")?.unwrap_or_else(|| "private".to_string());
            let is_public = match vis_str.as_str() {
                "private" => false,
                "public" | "pub" => true,
                other => {
                    return Err(AgentError::invalid_params(format!(
                        "invalid `visibility` `{other}` (expected `private` or `public`)"
                    )));
                }
            };
            let plan = extract_function(&ExtractFunctionParams {
                path: rel,
                source,
                start_byte,
                end_byte,
                new_fn_name,
                is_public,
                surface: opt_surface(&effective_params)?,
            })
            .map_err(edit_error_to_agent_error)?;
            verify_optional_preimage(&effective_params, &plan)?;
            Ok(plan)
        }
        "apply_structured_patch" => {
            let mut req_params = effective_params.clone();
            if !req_params.contains_key("files") {
                return Err(AgentError::invalid_params(
                    "`apply_structured_patch` requires a `files` array",
                ));
            }
            let files_val = req_params
                .remove("files")
                .unwrap_or(Json::Array(Vec::new()));
            plan_structured_patch_from_json(boundary, &files_val, overlay, &req_params, true)
        }
        other => Err(AgentError::invalid_params(format!(
            "unknown semantic edit operation `{other}` (expected one of: add_declaration, remove_declaration, update_import, format_region, rename_symbol, change_type, extract_function, apply_structured_patch)"
        ))),
    }
}

fn verify_optional_preimage(
    params: &BTreeMap<String, Json>,
    plan: &EditPlan,
) -> Result<(), AgentError> {
    let Some(expected) = opt_str(params, "preimage_sha256")? else {
        return Ok(());
    };
    let norm_expected = expected.strip_prefix("sha256:").unwrap_or(&expected);
    for fc in &plan.file_changes {
        if fc.preimage_sha256 != norm_expected {
            return Err(AgentError::new(
                ErrorCode::PreimageMismatch,
                format!(
                    "preimage SHA-256 mismatch for `{}`: expected `{expected}`, actual `{}`",
                    fc.path, fc.preimage_sha256
                ),
            )
            .with_details(Json::object([
                ("actual_sha256", Json::str(fc.preimage_sha256.as_str())),
                ("expected_sha256", Json::str(expected.as_str())),
                ("path", Json::str(fc.path.as_str())),
            ])));
        }
    }
    Ok(())
}

fn resolve_symbol_ref_in_workspace(
    boundary: &WorkspaceBoundary,
    sym_ref: &str,
    overlay: &BTreeMap<String, Option<String>>,
) -> Result<(String, String), AgentError> {
    let mut opts = crate::workspace::LoadOptions::standard();
    opts.changed_files = overlay.clone();
    let snap = crate::workspace::load_workspace_snapshot(boundary, &opts)?;
    for s in &snap.symbols {
        if s.symbol_id == sym_ref || s.qualified_name == sym_ref || s.name == sym_ref {
            return Ok((s.file_path.clone(), s.qualified_name.clone()));
        }
    }
    if let Some((parent, _field)) = sym_ref.rsplit_once("::") {
        for s in &snap.symbols {
            if s.qualified_name == parent || s.name == parent {
                return Ok((s.file_path.clone(), sym_ref.to_string()));
            }
        }
    }
    if let Some(rest) = sym_ref.strip_prefix("sym:")
        && let Some((qname, tail)) = rest.split_once('@')
        && let Some((rel_path, _)) = tail.rsplit_once(':')
    {
        let (_, norm) = boundary.resolve_non_secret_path(rel_path)?;
        return Ok((norm, qname.to_string()));
    }
    Err(AgentError::symbol_not_found(format!(
        "symbol `{sym_ref}` not found in workspace"
    )))
}

fn read_target_source(
    boundary: &WorkspaceBoundary,
    rel: &str,
    overlay: &BTreeMap<String, Option<String>>,
) -> Result<String, AgentError> {
    if let Some(ov) = overlay.get(rel) {
        return ov.clone().ok_or_else(|| {
            AgentError::invalid_params(format!("target file `{rel}` is deleted by overlay"))
        });
    }
    let (abs, norm) = boundary.resolve_non_secret_path(rel)?;
    fs::read_to_string(&abs)
        .map_err(|e| AgentError::invalid_params(format!("cannot read target file `{norm}`: {e}")))
}

fn collect_peer_sources(
    boundary: &WorkspaceBoundary,
    overlay: &BTreeMap<String, Option<String>>,
    out: &mut Vec<(String, String)>,
) {
    let mut opts = crate::workspace::LoadOptions::standard();
    opts.changed_files = overlay.clone();
    opts.run_sema = false;
    if let Ok(snap) = crate::workspace::load_workspace_snapshot(boundary, &opts) {
        for f in snap.files {
            if !crate::security::is_secret_path(&f.rel_path) {
                out.push((f.rel_path, f.content));
            }
        }
    }
}

fn opt_surface(params: &BTreeMap<String, Json>) -> Result<Option<SurfaceTarget>, AgentError> {
    let s = opt_str(params, "surface")?;
    SurfaceTarget::parse_optional(s.as_deref()).map_err(edit_error_to_agent_error)
}

fn req_str(params: &BTreeMap<String, Json>, key: &str) -> Result<String, AgentError> {
    opt_str(params, key)?
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            AgentError::invalid_params(format!("missing required string parameter `{key}`"))
        })
}

fn opt_str(params: &BTreeMap<String, Json>, key: &str) -> Result<Option<String>, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(AgentError::invalid_params(format!(
            "`{key}` must be a string when present"
        ))),
    }
}

fn opt_bool(params: &BTreeMap<String, Json>, key: &str, default: bool) -> Result<bool, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(default),
        Some(Json::Bool(b)) => Ok(*b),
        Some(_) => Err(AgentError::invalid_params(format!(
            "`{key}` must be a boolean when present"
        ))),
    }
}

fn opt_usize(params: &BTreeMap<String, Json>, key: &str) -> Result<Option<usize>, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| {
                AgentError::invalid_params(format!("`{key}` must be a non-negative integer"))
            })?;
            usize::try_from(n)
                .map(Some)
                .map_err(|_| AgentError::invalid_params(format!("`{key}` exceeds usize range")))
        }
    }
}
