//! Atomic workspace apply and byte-exact rollback over `.nexa/agent-tx/` (`SEMANTIC_EDITING.md` §7,
//! `RECOVERY_ENGINE.md` §6, §9, `ADR-0009`, `ADR-0034`).
//!
//! Enforces workspace path containment (`AGT_PATH_ESCAPE`), secret-file denylist
//! (`AGT_SECRET_REDACTED`), pre-image SHA-256 verification (`AGT_PREIMAGE_MISMATCH`),
//! `ADR-0034` Core fence (`AGT_CORE_WRITE_GATED`), `ADR-0009` Tier 2 explicit approval
//! (`AGT_APPROVAL_REQUIRED`), Tier 3 hard-block (`AGT_TIER3_BLOCKED`), immutable `.snap`
//! persistence before atomic replace, `nexa.nacr.audit/v1` logging, and user-edit-protected
//! byte-exact rollback (`rollback_workspace_transaction`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use nexa_diag::RepairTier;
use nexa_recovery::{
    ApplyRequest, CoreFenceCheck, EditOperation, RecoveryStage, TestOutcomeSummary, TxStore, codes,
};

use crate::patch::{BytePatch, EditError, apply_byte_patches};
use crate::schema::{
    Adr0034GateStatus, ApplyResult, EditPlan, EditTier, JsonValue, RollbackResult,
};
use crate::source_index::{LineEnding, LosslessSourceIndex, verify_comment_conservation};

/// Options controlling atomic disk application of an `EditPlan`.
#[derive(Clone, Debug)]
pub struct ApplyOptions {
    /// Trigger label recorded in `.nexa/agent-tx/audit.jsonl` (e.g. `"agent:patch/apply"`).
    pub trigger: String,
    /// Explicit user approval flag (`approved: true`).
    pub approved: bool,
    /// Optional explicit user approval token (non-empty satisfies `ADR-0009` T2 approval).
    pub approval_token: Option<String>,
    /// Optional in-memory source overlays (e.g. from patch preview) that MUST still match `preimage_sha256`.
    pub source_overrides: BTreeMap<String, String>,
}

impl Default for ApplyOptions {
    fn default() -> Self {
        Self {
            trigger: "agent:patch/apply".to_string(),
            approved: false,
            approval_token: None,
            source_overrides: BTreeMap::new(),
        }
    }
}

/// Resolves `rel_path` strictly within `workspace_root`, rejecting absolute paths,
/// `..` traversal, and symlink escapes (`AGENT_API.md` §2.3, `AGT_PATH_ESCAPE`).
pub fn resolve_workspace_rel_path(
    workspace_root: &Path,
    rel_path: &str,
) -> Result<(String, PathBuf), EditError> {
    let trimmed = rel_path.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return Err(EditError::invalid_request(
            "workspace path must not be empty",
        ));
    }
    let p = Path::new(&trimmed);
    if p.is_absolute() {
        return Err(EditError::path_escape(format!(
            "absolute path `{rel_path}` is forbidden (AGT_PATH_ESCAPE)"
        )));
    }
    let mut clean_parts: Vec<String> = Vec::new();
    for comp in p.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy().to_string();
                if s == ".." {
                    return Err(EditError::path_escape(format!(
                        "path traversal `{rel_path}` escapes workspace root (AGT_PATH_ESCAPE)"
                    )));
                }
                clean_parts.push(s);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(EditError::path_escape(format!(
                    "path `{rel_path}` escapes workspace root (AGT_PATH_ESCAPE)"
                )));
            }
        }
    }
    if clean_parts.is_empty() {
        return Err(EditError::path_escape(format!(
            "path `{rel_path}` does not identify a file inside workspace root"
        )));
    }
    let norm_rel = clean_parts.join("/");

    // Enforce secret-file denylist (`AGENT_API.md` §2.3 & §3.4, `AGT_SECRET_REDACTED`).
    if is_secret_workspace_path(&norm_rel) {
        return Err(EditError::secret_redacted(format!(
            "path `{norm_rel}` is on the secret-file denylist and cannot be edited (AGT_SECRET_REDACTED)"
        )));
    }

    let canonical_root = workspace_root.canonicalize().map_err(|e| {
        EditError::invalid_request(format!(
            "cannot canonicalize workspace root `{}`: {e}",
            workspace_root.display()
        ))
    })?;

    let candidate = canonical_root.join(&norm_rel);
    // Canonicalize existing ancestor chain to defeat symlink escapes!
    let mut check_ancestor = candidate.clone();
    while !check_ancestor.exists() {
        if let Some(parent) = check_ancestor.parent() {
            check_ancestor = parent.to_path_buf();
        } else {
            break;
        }
    }
    if check_ancestor.exists() {
        let canon_anc = check_ancestor.canonicalize().map_err(|e| {
            EditError::path_escape(format!(
                "cannot verify symlink target for `{norm_rel}`: {e}"
            ))
        })?;
        if !canon_anc.starts_with(&canonical_root) {
            return Err(EditError::path_escape(format!(
                "symlink escape detected for `{norm_rel}` (AGT_PATH_ESCAPE)"
            )));
        }
    }
    if candidate.exists() {
        let canon_file = candidate.canonicalize().map_err(|e| {
            EditError::path_escape(format!("cannot canonicalize target `{norm_rel}`: {e}"))
        })?;
        if !canon_file.starts_with(&canonical_root) {
            return Err(EditError::path_escape(format!(
                "symlink escape detected for `{norm_rel}` (AGT_PATH_ESCAPE)"
            )));
        }
    }

    Ok((norm_rel, candidate))
}

/// Checks whether `norm_rel` is a secret path forbidden from read/write (`AGENT_API.md` §2.3, §3.4).
pub fn is_secret_workspace_path(norm_rel: &str) -> bool {
    let lower = norm_rel.to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    if file_name == ".env"
        || file_name.starts_with(".env.")
        || lower.starts_with(".env/")
        || lower.contains("/.env/")
        || lower.contains("/.env.")
    {
        return true;
    }
    if file_name.ends_with(".pem")
        || file_name.ends_with(".key")
        || file_name.ends_with(".p12")
        || file_name.ends_with(".pfx")
        || file_name == "id_rsa"
        || file_name == "id_ed25519"
        || file_name == "id_ecdsa"
        || file_name == ".netrc"
        || file_name == ".git-credentials"
        || lower.ends_with(".git/config")
        || lower.ends_with(".git/credentials")
        || lower.contains(".ssh/")
    {
        return true;
    }
    nexa_recovery::is_secret_rel_path(&norm_rel.replace('/', "\\"))
        || nexa_recovery::is_secret_rel_path(norm_rel)
}

/// Applies a validated `EditPlan` atomically to `workspace_root` via `.nexa/agent-tx/`.
///
/// Enforces every `ADR-0009`, `ADR-0034`, comment-conservation, pre-image SHA-256, and
/// UTF-8 boundary invariant BEFORE writing a single byte to any workspace source file.
pub fn apply_edit_plan_to_workspace(
    workspace_root: &Path,
    plan: &EditPlan,
    opts: &ApplyOptions,
) -> Result<ApplyResult, EditError> {
    // 1. Draft preview-only plans MUST NEVER persist to disk (`SEMANTIC_EDITING.md` §4.6).
    if plan.draft_preview_only {
        return Err(EditError::invalid_request(
            "draft_preview_only plans cannot be applied to disk (SEMANTIC_EDITING.md §4.6)",
        ));
    }

    // 2. T3 ALWAYS fails closed (`AGT_TIER3_BLOCKED`) — even with explicit approval token!
    if plan.adr0034_gate_status == Adr0034GateStatus::BlockedT3 || plan.highest_tier == EditTier::T3
    {
        let details = JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                JsonValue::Str(Adr0034GateStatus::BlockedT3.as_str().into()),
            ),
            ("plan_id".into(), JsonValue::Str(plan.plan_id.clone())),
        ])
        .to_canonical_string();
        return Err(EditError::tier3_blocked(
            "Tier 3 behavior-sensitive edits are hard-blocked and can never be applied (ADR-0009)",
            Some(details),
        ));
    }

    // 3. ADR-0034 Core ownership fence ALWAYS fails closed (`AGT_CORE_WRITE_GATED`) — even with approval!
    if plan.adr0034_gate_status == Adr0034GateStatus::GatedByCoreFence {
        let details = JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                JsonValue::Str(Adr0034GateStatus::GatedByCoreFence.as_str().into()),
            ),
            (
                "core_gate_flags".into(),
                JsonValue::Array(
                    plan.core_gate_flags
                        .iter()
                        .cloned()
                        .map(JsonValue::Str)
                        .collect(),
                ),
            ),
            ("plan_id".into(), JsonValue::Str(plan.plan_id.clone())),
        ])
        .to_canonical_string();
        return Err(EditError::core_write_gated(
            "edit refused fail-closed by ADR-0034 Core ownership/safety fence (AGT_CORE_WRITE_GATED)",
            Some(details),
        ));
    }

    // 4. Check ADR-0009 Tier 2 explicit approval gate (`AGT_APPROVAL_REQUIRED`).
    let has_explicit_approval = opts.approved
        || opts
            .approval_token
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty());

    let needs_approval =
        plan.approval_required || plan.highest_tier == EditTier::T2 || !plan.auto_applicable;
    if needs_approval && !has_explicit_approval {
        let details = JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                JsonValue::Str(plan.adr0034_gate_status.as_str().into()),
            ),
            (
                "highest_tier".into(),
                JsonValue::Str(plan.highest_tier.as_str().into()),
            ),
            ("plan_id".into(), JsonValue::Str(plan.plan_id.clone())),
        ])
        .to_canonical_string();
        return Err(EditError::approval_required(
            format!(
                "Tier {} semantic edit `{}` requires explicit user approval (`approved: true` or non-empty `approval_token`, ADR-0009 / AGENT_API.md §4.11)",
                plan.highest_tier.as_str(),
                plan.plan_id
            ),
            Some(details),
        ));
    }

    // 5. Validate every file path (path containment + secret denylist) & pre-image SHA-256 against disk!
    if plan.file_changes.is_empty() {
        return Err(EditError::invalid_request(
            "edit plan contains no file changes",
        ));
    }

    let mut resolved_paths: Vec<(String, PathBuf, String)> = Vec::new();
    let mut tx_edits: Vec<EditOperation> = Vec::new();

    for fc in &plan.file_changes {
        let (norm_rel, abs_path) = resolve_workspace_rel_path(workspace_root, &fc.path)?;

        let disk_bytes = fs::read(&abs_path).map_err(|e| {
            EditError::invalid_request(format!(
                "cannot read target file `{norm_rel}` for apply: {e}"
            ))
        })?;
        let disk_source = String::from_utf8(disk_bytes).map_err(|_| {
            EditError::invalid_request(format!("target file `{norm_rel}` is not valid UTF-8"))
        })?;
        let disk_sha = nexa_codegen::sha256::hex(disk_source.as_bytes());

        if disk_sha != fc.preimage_sha256 {
            let details = JsonValue::Object(vec![
                (
                    "expected_sha256".into(),
                    JsonValue::Str(fc.preimage_sha256.clone()),
                ),
                ("actual_sha256".into(), JsonValue::Str(disk_sha)),
                ("path".into(), JsonValue::Str(norm_rel.clone())),
            ])
            .to_canonical_string();
            return Err(EditError::preimage_mismatch_with_details(
                format!(
                    "pre-image SHA-256 mismatch on disk for `{norm_rel}`: expected {}, found disk {}",
                    fc.preimage_sha256,
                    nexa_codegen::sha256::hex(disk_source.as_bytes())
                ),
                details,
            ));
        }

        // Verify UTF-8 boundaries, expected_old_text, comment conservation, and postimage SHA-256 on live disk source!
        let eol = LineEnding::detect(&disk_source);
        let byte_patches: Vec<BytePatch> = fc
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
        let patched = apply_byte_patches(&disk_source, &byte_patches, eol)?;
        if patched.postimage_sha256 != fc.postimage_sha256 {
            return Err(EditError::preimage_mismatch(format!(
                "postimage digest mismatch for `{norm_rel}`"
            )));
        }

        let fid = nexa_source::FileId(resolved_paths.len() as u32);
        let before_idx = LosslessSourceIndex::build(fid, &disk_source, Some(plan.surface));
        let comment_rep = verify_comment_conservation(&before_idx, &patched.new_source, fid, &[]);
        if !comment_rep.preserved {
            return Err(EditError::invalid_proposal(format!(
                "live comment-conservation check failed on `{norm_rel}`: {:?}",
                comment_rep.missing_comments
            )));
        }

        for e in &patched.applied_edits {
            tx_edits.push(EditOperation {
                rel_path: norm_rel.clone(),
                start_byte: e.start_byte,
                end_byte: e.end_byte,
                replacement: e.new_text.clone(),
            });
        }
        resolved_paths.push((norm_rel, abs_path, disk_source));
    }

    // 6. Commit atomically via `.nexa/agent-tx/` (`TxStore`), writing immutable verified `.snap` first!
    let store = TxStore::open(workspace_root).map_err(|e| {
        EditError::invalid_request(format!("cannot open `.nexa/agent-tx/` store: {e}"))
    })?;

    let recovery_tier = match plan.highest_tier {
        EditTier::T1 => RepairTier::T1,
        EditTier::T2 => RepairTier::T2,
        EditTier::T3 | EditTier::T0 => RepairTier::T3,
    };
    let stage = match plan.highest_tier {
        EditTier::T1 => RecoveryStage::A,
        EditTier::T2 => RecoveryStage::B,
        _ => RecoveryStage::E,
    };

    let apply_req = ApplyRequest {
        trigger: opts.trigger.clone(),
        stage,
        tier: recovery_tier,
        confidence: 1.0,
        reason: plan.reason.clone(),
        affected_symbols: plan.affected_symbols.clone(),
        edits: tx_edits,
        diagnostics_before: plan
            .diagnostics_before
            .iter()
            .map(|d| d.to_recovery_brief())
            .collect(),
        diagnostics_after: plan
            .diagnostics_after
            .iter()
            .map(|d| d.to_recovery_brief())
            .collect(),
        diagnostics_introduced: plan
            .diagnostics_introduced
            .iter()
            .map(|d| d.to_recovery_brief())
            .collect(),
        tests_executed: Vec::new(),
        test_outcomes: TestOutcomeSummary::default(),
        approved: opts.approved,
        approval_token: opts.approval_token.clone(),
        core_fence: CoreFenceCheck::Clear,
        timestamp_epoch: None,
    };

    let applied = store
        .apply_transaction(apply_req)
        .map_err(recovery_err_to_edit_err)?;
    let audit_json = applied.audit_record.to_jsonl_line();

    Ok(ApplyResult {
        schema: crate::schema::AGENT_PATCH_SCHEMA_V1.to_string(),
        applied: true,
        tx_id: applied.tx_id,
        plan: plan.clone(),
        audit_record_json: audit_json,
        rollback_available: true,
    })
}

/// Rolls back a previously applied transaction `tx_id` in `workspace_root` to exact pre-image bytes
/// (`SEMANTIC_EDITING.md` §7, `AGENT_API.md` §4.11, `RECOVERY_ENGINE.md` §6.4).
///
/// Protects manual user edits: if the file on disk changed since the transaction was applied,
/// fails deterministically with `AGT_PREIMAGE_MISMATCH` + structured `diff_hint` and writes ZERO bytes!
pub fn rollback_workspace_transaction(
    workspace_root: &Path,
    tx_id: &str,
    trigger: &str,
) -> Result<RollbackResult, EditError> {
    let clean_tx_id = tx_id.trim();
    if clean_tx_id.is_empty() {
        return Err(EditError::invalid_request(
            "patch/rollback requires a non-empty `tx_id`",
        ));
    }

    let store = TxStore::open(workspace_root).map_err(|e| {
        EditError::invalid_request(format!("cannot open `.nexa/agent-tx/` store: {e}"))
    })?;

    let outcome = store
        .rollback_tx(clean_tx_id, trigger)
        .map_err(recovery_err_to_edit_err)?;

    Ok(RollbackResult {
        schema: crate::schema::SEMANTIC_EDIT_ROLLBACK_SCHEMA_V1.to_string(),
        tx_id: outcome.tx_id,
        rolled_back: true,
        restored_files: outcome.restored_files,
        audit_record_json: outcome.audit_record.to_jsonl_line(),
    })
}

fn recovery_err_to_edit_err(err: nexa_recovery::RecoveryError) -> EditError {
    let mut fields: Vec<(String, JsonValue)> = Vec::new();
    if let Some(p) = &err.path {
        fields.push((
            "path".into(),
            JsonValue::Str(p.to_string_lossy().to_string()),
        ));
    }
    if let Some(hint) = &err.diff_hint {
        fields.push(("diff_hint".into(), JsonValue::Str(hint.clone())));
    }
    let details = if fields.is_empty() {
        None
    } else {
        Some(JsonValue::Object(fields).to_canonical_string())
    };

    let code: &'static str = match err.code.as_str() {
        c if c == codes::AGT_PREIMAGE_MISMATCH => codes::AGT_PREIMAGE_MISMATCH,
        c if c == codes::AGT_CORE_WRITE_GATED => codes::AGT_CORE_WRITE_GATED,
        c if c == codes::AGT_APPROVAL_REQUIRED => codes::AGT_APPROVAL_REQUIRED,
        c if c == codes::AGT_TIER3_BLOCKED => codes::AGT_TIER3_BLOCKED,
        c if c == codes::AGT_PATH_ESCAPE => codes::AGT_PATH_ESCAPE,
        c if c == codes::AGT_SECRET_REDACTED => codes::AGT_SECRET_REDACTED,
        c if c == codes::AGT_WRITES_DISABLED => codes::AGT_WRITES_DISABLED,
        c if c == codes::AGT_SNAPSHOT_CORRUPT => codes::AGT_SNAPSHOT_CORRUPT,
        c if c == codes::AGT_TX_NOT_FOUND => codes::AGT_TX_NOT_FOUND,
        c if c == codes::AGT_ALREADY_ROLLED_BACK => codes::AGT_ALREADY_ROLLED_BACK,
        c if c == codes::AGT_INVALID_PROPOSAL => codes::AGT_INVALID_PROPOSAL,
        _ => codes::AGT_INVALID_REQUEST,
    };

    EditError {
        code,
        message: err.message,
        details_json: details,
    }
}
