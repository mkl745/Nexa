//! Workspace-local atomic transaction store under `.nexa/agent-tx/`:
//!
//! ```text
//! .nexa/
//!   agent-tx/
//!     snapshots/<sha256>.snap   # Immutable original bytes (content-addressed)
//!     audit.jsonl               # Append-only JSONL log (`nexa.nacr.audit/v1`)
//!     index.json                # Deterministic transaction & proposal index
//! ```
//!
//! Normative basis: `docs/compiler/RECOVERY_ENGINE.md §6`, `ADR-0009`, `ADR-0034`,
//! `ADR-0043`. Writes always use temp-file + fsync + atomic rename. Every source
//! file write persists and verifies the immutable pre-image `.snap` first.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use nexa_codegen::sha256;
use nexa_diag::RepairTier;
use nexa_http::Value;

use crate::audit::{
    AUDIT_SCHEMA_V1, AuditRecordV1, DiagBrief, FileChange, InverseOperation, RecoveryStage,
    RollbackState, TestOutcomeSummary, UserApprovalStatus, unified_diff,
};
use crate::codes;
use crate::json_util::{obj, parse_json, str_array, to_pretty_json};

/// Structured error returned by NACR repair/transaction operations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryError {
    /// Stable error code (`AGT_PREIMAGE_MISMATCH`, `AGT_TIER3_BLOCKED`, ...).
    pub code: String,
    /// Human-readable explanation.
    pub message: String,
    /// Optional affected path.
    pub path: Option<PathBuf>,
    /// Optional 3-way / unified diff hint (e.g. when rollback refuses to clobber edits).
    pub diff_hint: Option<String>,
}

impl RecoveryError {
    /// Creates a new [`RecoveryError`].
    #[must_use]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            path: None,
            diff_hint: None,
        }
    }

    /// Attaches a file path.
    #[must_use]
    pub fn with_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Attaches a diff hint.
    #[must_use]
    pub fn with_diff_hint(mut self, hint: impl Into<String>) -> Self {
        self.diff_hint = Some(hint.into());
        self
    }
}

impl std::fmt::Display for RecoveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)?;
        if let Some(path) = &self.path {
            write!(f, " ({})", path.display())?;
        }
        Ok(())
    }
}

impl std::error::Error for RecoveryError {}

/// One single-file edit inside a repair proposal or transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditOperation {
    /// Workspace-relative path (e.g. `src/main.nx`).
    pub rel_path: String,
    /// Half-open UTF-8 byte range `[start_byte, end_byte)` to replace.
    pub start_byte: usize,
    /// Half-open UTF-8 end byte.
    pub end_byte: usize,
    /// Replacement UTF-8 text.
    pub replacement: String,
}

/// Whether the edit touches an ADR-0034 Core ownership/async/State fence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoreFenceCheck {
    /// Edit does not touch any retained ADR-0034 Core ownership fence.
    Clear,
    /// Edit touches a retained ADR-0034 Core fence and must fail closed.
    BlockedAdr0034,
}

/// Request to record a repair proposal (zero disk writes to source files).
#[derive(Clone, Debug)]
pub struct ProposalRequest {
    /// Triggering operation (e.g. `"cli:--repair=suggest"`, `"cli:nexa check --repair=suggest"`).
    pub trigger: String,
    /// NACR stage (`A` or `B`).
    pub stage: RecoveryStage,
    /// ADR-0009 tier (`T1`, `T2`, or `T3`).
    pub tier: RepairTier,
    /// Confidence score in `0.0..=1.0`.
    pub confidence: f64,
    /// Human-readable reason.
    pub reason: String,
    /// Affected symbols.
    pub affected_symbols: Vec<String>,
    /// File edits proposed.
    pub edits: Vec<EditOperation>,
    /// Diagnostics observed before the repair.
    pub diagnostics_before: Vec<DiagBrief>,
    /// Optional explicit UTC epoch timestamp (defaults to system clock).
    pub timestamp_epoch: Option<u64>,
}

/// Stored proposal record inside `.nexa/agent-tx/index.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredProposal {
    /// Deterministic proposal identifier (`prop-YYYYMMDD-NNNN`).
    pub proposal_id: String,
    /// Unix epoch seconds when proposed.
    pub timestamp_epoch: u64,
    /// Trigger string.
    pub trigger: String,
    /// NACR stage.
    pub stage: RecoveryStage,
    /// Repair tier (`T1`, `T2`, `T3`).
    pub tier: RepairTier,
    /// Confidence score.
    pub confidence: f64,
    /// Human-readable explanation.
    pub reason: String,
    /// Affected symbols.
    pub affected_symbols: Vec<String>,
    /// Proposed edits.
    pub edits: Vec<EditOperation>,
    /// Diagnostics before.
    pub diagnostics_before: Vec<DiagBrief>,
    /// Pre-image SHA-256 of each affected file (`rel_path -> sha256:<hex>`).
    pub preimage_hashes: BTreeMap<String, String>,
    /// Closed approval status (`proposal_only`, `blocked_t3`, `blocked_adr0034`, `rejected`).
    pub user_approval_status: UserApprovalStatus,
    /// Optional reason the proposal was blocked (if T3 / ADR-0034).
    pub blocked_code: Option<String>,
}

/// Request to apply one or more edits atomically with pre-image snapshots & audit log.
#[derive(Clone, Debug)]
pub struct ApplyRequest {
    /// Triggering operation (e.g. `"cli:--repair=syntax"`).
    pub trigger: String,
    /// NACR stage (`A` or `B`).
    pub stage: RecoveryStage,
    /// ADR-0009 tier (`T1` or `T2`; `T0` cannot write disk; `T3` is ALWAYS blocked).
    pub tier: RepairTier,
    /// Confidence score in `0.0..=1.0`.
    pub confidence: f64,
    /// Human-readable reason.
    pub reason: String,
    /// Affected symbols.
    pub affected_symbols: Vec<String>,
    /// File edits to apply (multiple edits to the same file are applied in
    /// reverse byte-offset order after validating non-overlapping spans).
    pub edits: Vec<EditOperation>,
    /// Diagnostics before repair.
    pub diagnostics_before: Vec<DiagBrief>,
    /// Diagnostics after repair (optional, populated when re-checked immediately).
    pub diagnostics_after: Vec<DiagBrief>,
    /// Diagnostics introduced (must be empty for clean T1).
    pub diagnostics_introduced: Vec<DiagBrief>,
    /// Tests executed alongside the repair (optional).
    pub tests_executed: Vec<String>,
    /// Test outcomes (optional).
    pub test_outcomes: TestOutcomeSummary,
    /// Explicit human approval flag (`--approve` / interactive confirmation).
    pub approved: bool,
    /// Optional explicit caller approval token (`AGENT_API.md` §4.10).
    pub approval_token: Option<String>,
    /// ADR-0034 Core ownership fence classification.
    pub core_fence: CoreFenceCheck,
    /// Optional explicit UTC epoch timestamp (defaults to system clock).
    pub timestamp_epoch: Option<u64>,
}

/// Result of successfully applying a transaction to disk.
#[derive(Clone, Debug, PartialEq)]
pub struct AppliedTx {
    /// Assigned transaction identifier (`tx-YYYYMMDD-NNNN`).
    pub tx_id: String,
    /// Unix epoch timestamp recorded in audit log.
    pub timestamp_epoch: u64,
    /// File changes applied (with snapshots, pre/post SHA-256, and unified diffs).
    pub changes: Vec<FileChange>,
    /// Post-edit raw bytes per modified workspace-relative path.
    pub post_contents: BTreeMap<String, Vec<u8>>,
    /// Audit record appended to `.nexa/agent-tx/audit.jsonl`.
    pub audit_record: AuditRecordV1,
}

/// Summary returned after a successful byte-exact rollback.
#[derive(Clone, Debug, PartialEq)]
pub struct RollbackOutcome {
    /// Rolled-back transaction identifier.
    pub tx_id: String,
    /// Restored workspace-relative paths and verified SHA-256 digests.
    pub restored_files: Vec<(String, String)>,
    /// Appended audit record (`trigger` + `"rollback_applied"`).
    pub audit_record: AuditRecordV1,
}

/// Summary returned by `nexa repair status`.
#[derive(Clone, Debug, PartialEq)]
pub struct TxStatus {
    /// Workspace root inspected.
    pub workspace_root: PathBuf,
    /// Whether `.nexa/agent-tx/` exists on disk.
    pub store_initialized: bool,
    /// Ordered list of applied transactions (`tx_id -> state`).
    pub transactions: Vec<IndexedTxSummary>,
    /// Ordered list of stored proposals.
    pub proposals: Vec<StoredProposal>,
    /// Total audit lines present in `.nexa/agent-tx/audit.jsonl`.
    pub audit_entry_count: usize,
}

/// Compact transaction summary for `nexa repair status`.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexedTxSummary {
    /// Transaction identifier.
    pub tx_id: String,
    /// Timestamp epoch seconds.
    pub timestamp_epoch: u64,
    /// Stage letter (`A`–`E`).
    pub stage: RecoveryStage,
    /// Repair tier (`T0`–`T3`).
    pub tier: String,
    /// Human-readable reason.
    pub reason: String,
    /// Workspace-relative paths touched.
    pub paths: Vec<String>,
    /// Closed rollback state.
    pub rollback_state: RollbackState,
}

/// Workspace-local transaction manager rooted at a workspace directory.
#[derive(Clone, Debug)]
pub struct TxStore {
    root: PathBuf,
}

impl TxStore {
    /// Opens a transaction store bound to `workspace_root`.
    ///
    /// # Errors
    /// Returns [`RecoveryError`] with `AGT_INVALID_REQUEST` if `workspace_root`
    /// does not exist or cannot be canonicalized.
    pub fn open(workspace_root: &Path) -> Result<Self, RecoveryError> {
        let canonical = workspace_root.canonicalize().map_err(|e| {
            RecoveryError::new(
                codes::AGT_INVALID_REQUEST,
                format!(
                    "cannot resolve workspace root `{}`: {e}",
                    workspace_root.display()
                ),
            )
            .with_path(workspace_root)
        })?;
        if !canonical.is_dir() {
            return Err(RecoveryError::new(
                codes::AGT_INVALID_REQUEST,
                format!(
                    "workspace root `{}` is not a directory",
                    canonical.display()
                ),
            )
            .with_path(&canonical));
        }
        Ok(Self { root: canonical })
    }

    /// Workspace root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `.nexa` directory inside workspace root.
    #[must_use]
    pub fn nexa_dir(&self) -> PathBuf {
        self.root.join(".nexa")
    }

    /// `.nexa/agent-tx` directory.
    #[must_use]
    pub fn agent_tx_dir(&self) -> PathBuf {
        self.nexa_dir().join("agent-tx")
    }

    /// `.nexa/agent-tx/snapshots` directory.
    #[must_use]
    pub fn snapshots_dir(&self) -> PathBuf {
        self.agent_tx_dir().join("snapshots")
    }

    /// `.nexa/agent-tx/audit.jsonl` path.
    #[must_use]
    pub fn audit_path(&self) -> PathBuf {
        self.agent_tx_dir().join("audit.jsonl")
    }

    /// `.nexa/agent-tx/index.json` path.
    #[must_use]
    pub fn index_path(&self) -> PathBuf {
        self.agent_tx_dir().join("index.json")
    }

    /// Validates and resolves a workspace-relative path, rejecting `..` escapes,
    /// symlink escapes, secret files, and `.git/` internals.
    ///
    /// # Errors
    /// Returns `AGT_PATH_ESCAPE` on escape attempts, `AGT_SECRET_REDACTED` on
    /// secret files, or `AGT_INVALID_REQUEST` on empty/absolute paths.
    pub fn resolve_workspace_path(
        &self,
        rel_path: &str,
    ) -> Result<(PathBuf, String), RecoveryError> {
        if rel_path.is_empty() || rel_path.starts_with('/') || rel_path.starts_with('\\') {
            return Err(RecoveryError::new(
                codes::AGT_PATH_ESCAPE,
                format!("repair path `{rel_path}` must be a relative path inside workspace root"),
            )
            .with_path(rel_path));
        }
        let candidate = Path::new(rel_path);
        let mut clean_rel = PathBuf::new();
        for comp in candidate.components() {
            match comp {
                Component::Normal(part) => clean_rel.push(part),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(RecoveryError::new(
                        codes::AGT_PATH_ESCAPE,
                        format!(
                            "path `{rel_path}` escapes workspace root `{}`",
                            self.root.display()
                        ),
                    )
                    .with_path(rel_path));
                }
            }
        }
        if clean_rel.as_os_str().is_empty() {
            return Err(RecoveryError::new(
                codes::AGT_PATH_ESCAPE,
                "empty relative path",
            ));
        }
        let normalized = clean_rel.to_string_lossy().replace('\\', "/");
        if normalized == ".git" || normalized.starts_with(".git/") {
            return Err(RecoveryError::new(
                codes::AGT_PATH_ESCAPE,
                format!("cannot edit git metadata path `{normalized}`"),
            )
            .with_path(&clean_rel));
        }
        if is_secret_rel_path(&normalized) {
            return Err(RecoveryError::new(
                codes::AGT_SECRET_REDACTED,
                format!("refusing to read or modify secret-denied path `{normalized}`"),
            )
            .with_path(&clean_rel));
        }
        let joined = self.root.join(&clean_rel);
        // Verify canonical containment (catching symlinks escaping workspace root,
        // even when the target or intermediate directories do not yet exist).
        let mut existing_ancestor = joined.as_path();
        let mut missing_suffix: Vec<std::ffi::OsString> = Vec::new();
        while !existing_ancestor.exists() {
            if let Some(name) = existing_ancestor.file_name() {
                missing_suffix.push(name.to_os_string());
            }
            match existing_ancestor.parent() {
                Some(p) if !p.as_os_str().is_empty() => existing_ancestor = p,
                _ => break,
            }
        }
        let mut check_target = existing_ancestor.canonicalize().map_err(|e| {
            RecoveryError::new(
                codes::AGT_PATH_ESCAPE,
                format!("cannot canonicalize `{normalized}`: {e}"),
            )
            .with_path(&joined)
        })?;
        for part in missing_suffix.into_iter().rev() {
            check_target.push(part);
        }
        if !check_target.starts_with(&self.root) {
            return Err(RecoveryError::new(
                codes::AGT_PATH_ESCAPE,
                format!(
                    "path `{normalized}` resolves outside workspace root `{}`",
                    self.root.display()
                ),
            )
            .with_path(&joined));
        }
        Ok((joined, normalized))
    }

    /// Applies a repair transaction atomically, persisting and fsyncing immutable
    /// pre-image snapshots BEFORE modifying any workspace file, and appending a
    /// complete `nexa.nacr.audit/v1` record.
    ///
    /// # Errors
    /// Returns `AGT_TIER3_BLOCKED`, `AGT_CORE_WRITE_GATED`, `AGT_APPROVAL_REQUIRED`,
    /// `AGT_PREIMAGE_MISMATCH`, `AGT_PATH_ESCAPE`, `AGT_SECRET_REDACTED`, or I/O errors.
    pub fn apply_transaction(&self, req: ApplyRequest) -> Result<AppliedTx, RecoveryError> {
        let now = req.timestamp_epoch.unwrap_or_else(current_epoch_secs);
        // 1. Enforce ADR-0009 Tier policy & ADR-0034 Core ownership fence BEFORE touching disk.
        if req.core_fence == CoreFenceCheck::BlockedAdr0034 {
            let _ = self.append_blocked_audit(
                &req.trigger,
                req.stage,
                req.tier,
                req.confidence,
                &req.reason,
                &req.affected_symbols,
                &req.edits,
                &req.diagnostics_before,
                UserApprovalStatus::BlockedAdr0034,
                RollbackState::NotRolledBack,
                now,
            );
            return Err(RecoveryError::new(
                codes::AGT_CORE_WRITE_GATED,
                format!(
                    "edit touches a retained ADR-0034 Core ownership fence and is blocked from automated apply: {}",
                    req.reason
                ),
            ));
        }
        if req.tier == RepairTier::T3 {
            let _ = self.append_blocked_audit(
                &req.trigger,
                req.stage,
                req.tier,
                req.confidence,
                &req.reason,
                &req.affected_symbols,
                &req.edits,
                &req.diagnostics_before,
                UserApprovalStatus::BlockedT3,
                RollbackState::NotRolledBack,
                now,
            );
            return Err(RecoveryError::new(
                codes::AGT_TIER3_BLOCKED,
                format!(
                    "Tier 3 behavior-sensitive edit is hard-blocked from apply (ADR-0009): {}",
                    req.reason
                ),
            ));
        }
        if req.tier == RepairTier::T0 {
            return Err(RecoveryError::new(
                codes::AGT_WRITES_DISABLED,
                "Tier 0 syntax recovery is in-memory only and cannot write to disk",
            ));
        }
        let has_explicit_token = req
            .approval_token
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty());
        if req.tier == RepairTier::T2 && !req.approved && !has_explicit_token {
            return Err(RecoveryError::new(
                codes::AGT_APPROVAL_REQUIRED,
                "Tier 2 semantic repair requires explicit `--approve` or a non-empty `--approval-token` (ADR-0009)",
            ));
        }
        if req.edits.is_empty() {
            return Err(RecoveryError::new(
                codes::AGT_INVALID_PROPOSAL,
                "repair transaction contains zero file edits",
            ));
        }

        // 2. Group edits by validated workspace path, verify pre-image bytes and valid UTF-8 spans.
        let mut edits_by_file: BTreeMap<String, Vec<EditOperation>> = BTreeMap::new();
        let mut abs_paths: BTreeMap<String, PathBuf> = BTreeMap::new();
        for edit in &req.edits {
            let (abs, norm) = self.resolve_workspace_path(&edit.rel_path)?;
            abs_paths.insert(norm.clone(), abs);
            edits_by_file.entry(norm).or_default().push(edit.clone());
        }

        let mut pre_bytes_map: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut post_bytes_map: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut changes: Vec<FileChange> = Vec::new();

        for (norm_path, mut file_edits) in edits_by_file {
            let abs_path = &abs_paths[&norm_path];
            let pre_bytes = fs::read(abs_path).map_err(|e| {
                RecoveryError::new(
                    codes::AGT_INVALID_REQUEST,
                    format!("cannot read source file `{norm_path}`: {e}"),
                )
                .with_path(abs_path)
            })?;
            let pre_text = String::from_utf8(pre_bytes.clone()).map_err(|_| {
                RecoveryError::new(
                    codes::AGT_INVALID_PROPOSAL,
                    format!("source file `{norm_path}` is not valid UTF-8"),
                )
                .with_path(abs_path)
            })?;

            // Sort descending by byte start so earlier offsets stay valid.
            file_edits.sort_by(|a, b| {
                b.start_byte
                    .cmp(&a.start_byte)
                    .then(b.end_byte.cmp(&a.end_byte))
            });
            let mut new_text = pre_text.clone();
            let mut prev_start = usize::MAX;
            for op in &file_edits {
                if op.start_byte > op.end_byte
                    || op.end_byte > new_text.len()
                    || op.end_byte > prev_start
                    || !new_text.is_char_boundary(op.start_byte)
                    || !new_text.is_char_boundary(op.end_byte)
                {
                    return Err(RecoveryError::new(
                        codes::AGT_INVALID_PROPOSAL,
                        format!(
                            "invalid or overlapping UTF-8 byte range {}..{} in `{norm_path}`",
                            op.start_byte, op.end_byte
                        ),
                    )
                    .with_path(abs_path));
                }
                new_text.replace_range(op.start_byte..op.end_byte, &op.replacement);
                prev_start = op.start_byte;
            }

            let post_bytes = new_text.as_bytes().to_vec();
            let pre_hex = sha256::hex(&pre_bytes);
            let post_hex = sha256::hex(&post_bytes);
            let pre_sha = format!("sha256:{pre_hex}");
            let post_sha = format!("sha256:{post_hex}");
            let snap_rel = format!(".nexa/agent-tx/snapshots/{pre_hex}.snap");
            let diff = unified_diff(&norm_path, &pre_text, &new_text);

            pre_bytes_map.insert(norm_path.clone(), pre_bytes);
            post_bytes_map.insert(norm_path.clone(), post_bytes);
            changes.push(FileChange {
                path: norm_path,
                preimage_sha256: pre_sha,
                postimage_sha256: post_sha,
                snapshot_path: snap_rel,
                unified_diff: diff,
            });
        }

        // 3. Persist and verify EVERY immutable pre-image snapshot BEFORE touching any source file.
        for change in &changes {
            let pre_bytes = &pre_bytes_map[&change.path];
            let (snap_abs, _) = self.resolve_workspace_path(&change.snapshot_path)?;
            self.persist_verified_snapshot(&snap_abs, pre_bytes, &change.preimage_sha256)?;
        }

        // 4. Determine tx_id and atomically write modified source files.
        let mut index = self.load_index()?;
        let tx_id = index.next_tx_id(now);
        for change in &changes {
            let abs_path = &abs_paths[&change.path];
            // Re-verify pre-image on disk right before replacing (guard against concurrent modification).
            let current = fs::read(abs_path).map_err(|e| {
                RecoveryError::new(
                    codes::AGT_INVALID_REQUEST,
                    format!("cannot re-read `{}` before write: {e}", change.path),
                )
                .with_path(abs_path)
            })?;
            let current_sha = format!("sha256:{}", sha256::hex(&current));
            if current_sha != change.preimage_sha256 {
                return Err(RecoveryError::new(
                    codes::AGT_PREIMAGE_MISMATCH,
                    format!(
                        "`{}` changed concurrently before atomic write (expected {}, found {})",
                        change.path, change.preimage_sha256, current_sha
                    ),
                )
                .with_path(abs_path));
            }
            let post_bytes = &post_bytes_map[&change.path];
            write_atomic_fsync(abs_path, post_bytes).map_err(|e| {
                RecoveryError::new(
                    codes::AGT_INVALID_REQUEST,
                    format!("failed atomic write to `{}`: {e}", change.path),
                )
                .with_path(abs_path)
            })?;
        }

        // 5. Build complete `nexa.nacr.audit/v1` record, append to audit.jsonl, and update index.json.
        let approval_status = if req.tier == RepairTier::T1 {
            if req.approved || has_explicit_token || req.trigger.contains("syntax") {
                UserApprovalStatus::AutoT1OptIn
            } else {
                UserApprovalStatus::UserApproved
            }
        } else {
            UserApprovalStatus::UserApproved
        };
        let first_change = &changes[0];
        let audit_record = AuditRecordV1 {
            schema: AUDIT_SCHEMA_V1.to_string(),
            tx_id: tx_id.clone(),
            timestamp_epoch: now,
            compiler_version: env!("CARGO_PKG_VERSION").to_string(),
            trigger: req.trigger,
            stage: req.stage,
            tier: req.tier.as_str().to_string(),
            confidence: req.confidence,
            reason: req.reason.clone(),
            affected_symbols: req.affected_symbols,
            changes: changes.clone(),
            diagnostics_before: req.diagnostics_before,
            diagnostics_after: req.diagnostics_after,
            diagnostics_introduced: req.diagnostics_introduced,
            tests_executed: req.tests_executed,
            test_outcomes: req.test_outcomes,
            user_approval_status: approval_status,
            inverse_operation: Some(InverseOperation {
                kind: "restore_snapshot".to_string(),
                preimage_sha256: first_change.preimage_sha256.clone(),
                expected_current_sha256: first_change.postimage_sha256.clone(),
            }),
            rollback_state: RollbackState::NotRolledBack,
        };

        self.append_audit_line(&audit_record.to_jsonl_line())?;
        index.record_applied_tx(&audit_record);
        self.save_index(&index)?;

        Ok(AppliedTx {
            tx_id,
            timestamp_epoch: now,
            changes,
            post_contents: post_bytes_map,
            audit_record,
        })
    }

    /// Records an advisory / pending repair proposal in `.nexa/agent-tx/index.json`
    /// and appends a `proposal_only` (or `blocked_t3`) record to `audit.jsonl`
    /// WITHOUT modifying any workspace source file on disk.
    ///
    /// # Errors
    /// Returns `AGT_PATH_ESCAPE`, `AGT_SECRET_REDACTED`, or I/O errors.
    pub fn record_proposal(&self, req: ProposalRequest) -> Result<StoredProposal, RecoveryError> {
        let now = req.timestamp_epoch.unwrap_or_else(current_epoch_secs);
        let mut preimage_hashes = BTreeMap::new();
        let mut changes = Vec::new();
        let mut by_file: BTreeMap<String, Vec<EditOperation>> = BTreeMap::new();
        for edit in &req.edits {
            let (abs, norm) = self.resolve_workspace_path(&edit.rel_path)?;
            if !preimage_hashes.contains_key(&norm) {
                let bytes = fs::read(&abs).map_err(|e| {
                    RecoveryError::new(
                        codes::AGT_INVALID_REQUEST,
                        format!("cannot read `{norm}`: {e}"),
                    )
                    .with_path(&abs)
                })?;
                preimage_hashes.insert(norm.clone(), format!("sha256:{}", sha256::hex(&bytes)));
            }
            by_file.entry(norm).or_default().push(edit.clone());
        }
        for (norm, mut ops) in by_file {
            let (abs, _) = self.resolve_workspace_path(&norm)?;
            let pre_bytes = fs::read(&abs).map_err(|e| {
                RecoveryError::new(
                    codes::AGT_INVALID_REQUEST,
                    format!("cannot read `{norm}`: {e}"),
                )
                .with_path(&abs)
            })?;
            let pre_text = String::from_utf8(pre_bytes.clone()).map_err(|_| {
                RecoveryError::new(
                    codes::AGT_INVALID_PROPOSAL,
                    format!("`{norm}` is not valid UTF-8"),
                )
            })?;
            ops.sort_by(|a, b| {
                b.start_byte
                    .cmp(&a.start_byte)
                    .then(b.end_byte.cmp(&a.end_byte))
            });
            let mut new_text = pre_text.clone();
            let mut valid = true;
            for op in &ops {
                if op.start_byte <= op.end_byte
                    && op.end_byte <= new_text.len()
                    && new_text.is_char_boundary(op.start_byte)
                    && new_text.is_char_boundary(op.end_byte)
                {
                    new_text.replace_range(op.start_byte..op.end_byte, &op.replacement);
                } else {
                    valid = false;
                    break;
                }
            }
            let post_sha = if valid {
                format!("sha256:{}", sha256::hex(new_text.as_bytes()))
            } else {
                format!("sha256:{}", sha256::hex(&pre_bytes))
            };
            let pre_sha = format!("sha256:{}", sha256::hex(&pre_bytes));
            changes.push(FileChange {
                path: norm,
                preimage_sha256: pre_sha,
                postimage_sha256: post_sha,
                snapshot_path: String::new(),
                unified_diff: if valid {
                    unified_diff(
                        &req.edits
                            .first()
                            .map(|e| e.rel_path.clone())
                            .unwrap_or_default(),
                        &pre_text,
                        &new_text,
                    )
                } else {
                    String::new()
                },
            });
        }

        let (approval_status, blocked_code) = if req.tier == RepairTier::T3 {
            (
                UserApprovalStatus::BlockedT3,
                Some(codes::AGT_TIER3_BLOCKED.to_string()),
            )
        } else {
            (UserApprovalStatus::ProposalOnly, None)
        };

        let mut index = self.load_index()?;
        let proposal_id = index.next_proposal_id(now);
        let proposal = StoredProposal {
            proposal_id: proposal_id.clone(),
            timestamp_epoch: now,
            trigger: req.trigger.clone(),
            stage: req.stage,
            tier: req.tier,
            confidence: req.confidence,
            reason: req.reason.clone(),
            affected_symbols: req.affected_symbols.clone(),
            edits: req.edits.clone(),
            diagnostics_before: req.diagnostics_before.clone(),
            preimage_hashes,
            user_approval_status: approval_status,
            blocked_code,
        };

        let audit_record = AuditRecordV1 {
            schema: AUDIT_SCHEMA_V1.to_string(),
            tx_id: proposal_id.clone(),
            timestamp_epoch: now,
            compiler_version: env!("CARGO_PKG_VERSION").to_string(),
            trigger: req.trigger,
            stage: req.stage,
            tier: req.tier.as_str().to_string(),
            confidence: req.confidence,
            reason: req.reason,
            affected_symbols: req.affected_symbols,
            changes,
            diagnostics_before: req.diagnostics_before,
            diagnostics_after: Vec::new(),
            diagnostics_introduced: Vec::new(),
            tests_executed: Vec::new(),
            test_outcomes: TestOutcomeSummary::default(),
            user_approval_status: approval_status,
            inverse_operation: None,
            rollback_state: RollbackState::NotRolledBack,
        };
        self.append_audit_line(&audit_record.to_jsonl_line())?;
        index
            .proposals
            .insert(proposal_id.clone(), proposal.clone());
        self.save_index(&index)?;
        Ok(proposal)
    }

    /// Applies a previously recorded proposal by `proposal_id` (`nexa repair apply`).
    ///
    /// Enforces T1 opt-in, explicit `--approve` / `approval_token` for T2,
    /// hard-blocks T3 (`AGT_TIER3_BLOCKED`), checks ADR-0034 Core fence, and
    /// verifies every file's current SHA-256 matches the planned pre-image.
    ///
    /// # Errors
    /// Returns `AGT_TX_NOT_FOUND`, `AGT_TIER3_BLOCKED`, `AGT_CORE_WRITE_GATED`,
    /// `AGT_APPROVAL_REQUIRED`, or `AGT_PREIMAGE_MISMATCH`.
    pub fn apply_proposal(
        &self,
        proposal_id: &str,
        approved: bool,
        approval_token: Option<String>,
        trigger: impl Into<String>,
    ) -> Result<AppliedTx, RecoveryError> {
        let index = self.load_index()?;
        let proposal = index.proposals.get(proposal_id).cloned().ok_or_else(|| {
            RecoveryError::new(
                codes::AGT_TX_NOT_FOUND,
                format!("proposal `{proposal_id}` not found in `.nexa/agent-tx/index.json`"),
            )
        })?;
        if proposal.tier == RepairTier::T3 {
            let blocked_record = AuditRecordV1 {
                schema: AUDIT_SCHEMA_V1.to_string(),
                tx_id: format!("{proposal_id}-blocked-t3"),
                timestamp_epoch: current_epoch_secs(),
                compiler_version: env!("CARGO_PKG_VERSION").to_string(),
                trigger: trigger.into(),
                stage: proposal.stage,
                tier: RepairTier::T3.as_str().to_string(),
                confidence: proposal.confidence,
                reason: proposal.reason.clone(),
                affected_symbols: proposal.affected_symbols.clone(),
                changes: Vec::new(),
                diagnostics_before: proposal.diagnostics_before.clone(),
                diagnostics_after: Vec::new(),
                diagnostics_introduced: Vec::new(),
                tests_executed: Vec::new(),
                test_outcomes: TestOutcomeSummary::default(),
                user_approval_status: UserApprovalStatus::BlockedT3,
                inverse_operation: None,
                rollback_state: RollbackState::NotRolledBack,
            };
            let _ = self.append_audit_line(&blocked_record.to_jsonl_line());
            return Err(RecoveryError::new(
                codes::AGT_TIER3_BLOCKED,
                format!("Tier 3 proposal `{proposal_id}` is hard-blocked from apply (ADR-0009)"),
            ));
        }
        let core_fence =
            check_edits_against_core_fence(self, &proposal.edits, &proposal.diagnostics_before);
        // Verify pre-image hashes match current disk state before applying.
        for (rel, expected_sha) in &proposal.preimage_hashes {
            let (abs, _) = self.resolve_workspace_path(rel)?;
            let current = fs::read(&abs).map_err(|e| {
                RecoveryError::new(
                    codes::AGT_INVALID_REQUEST,
                    format!("cannot read `{rel}`: {e}"),
                )
                .with_path(&abs)
            })?;
            let actual_sha = format!("sha256:{}", sha256::hex(&current));
            if &actual_sha != expected_sha {
                return Err(RecoveryError::new(
                    codes::AGT_PREIMAGE_MISMATCH,
                    format!(
                        "proposal `{proposal_id}` is stale for `{rel}` (planned pre-image {expected_sha}, current {actual_sha})"
                    ),
                )
                .with_path(&abs));
            }
        }
        self.apply_transaction(ApplyRequest {
            trigger: trigger.into(),
            stage: proposal.stage,
            tier: proposal.tier,
            confidence: proposal.confidence,
            reason: proposal.reason,
            affected_symbols: proposal.affected_symbols,
            edits: proposal.edits,
            diagnostics_before: proposal.diagnostics_before,
            diagnostics_after: Vec::new(),
            diagnostics_introduced: Vec::new(),
            tests_executed: Vec::new(),
            test_outcomes: TestOutcomeSummary::default(),
            approved,
            approval_token,
            core_fence,
            timestamp_epoch: None,
        })
    }

    /// Marks a pending proposal as rejected and appends a `"rejected"` audit record.
    ///
    /// # Errors
    /// Returns `AGT_TX_NOT_FOUND` if the proposal does not exist.
    pub fn reject_proposal(
        &self,
        proposal_id: &str,
        trigger: impl Into<String>,
    ) -> Result<StoredProposal, RecoveryError> {
        let mut index = self.load_index()?;
        let mut proposal = index.proposals.get(proposal_id).cloned().ok_or_else(|| {
            RecoveryError::new(
                codes::AGT_TX_NOT_FOUND,
                format!("proposal `{proposal_id}` not found in `.nexa/agent-tx/index.json`"),
            )
        })?;
        let now = current_epoch_secs();
        proposal.user_approval_status = UserApprovalStatus::Rejected;
        let audit_record = AuditRecordV1 {
            schema: AUDIT_SCHEMA_V1.to_string(),
            tx_id: format!("{proposal_id}-reject"),
            timestamp_epoch: now,
            compiler_version: env!("CARGO_PKG_VERSION").to_string(),
            trigger: trigger.into(),
            stage: proposal.stage,
            tier: proposal.tier.as_str().to_string(),
            confidence: proposal.confidence,
            reason: format!("proposal `{proposal_id}` rejected by user"),
            affected_symbols: proposal.affected_symbols.clone(),
            changes: Vec::new(),
            diagnostics_before: proposal.diagnostics_before.clone(),
            diagnostics_after: Vec::new(),
            diagnostics_introduced: Vec::new(),
            tests_executed: Vec::new(),
            test_outcomes: TestOutcomeSummary::default(),
            user_approval_status: UserApprovalStatus::Rejected,
            inverse_operation: None,
            rollback_state: RollbackState::NotRolledBack,
        };
        self.append_audit_line(&audit_record.to_jsonl_line())?;
        index
            .proposals
            .insert(proposal_id.to_string(), proposal.clone());
        self.save_index(&index)?;
        Ok(proposal)
    }

    /// Rolls back a previously applied transaction (`tx_id`), verifying that
    /// every affected file's current SHA-256 matches the recorded `postimage_sha256`.
    ///
    /// If the user manually edited any file after the repair, rollback REFUSES
    /// with `AGT_PREIMAGE_MISMATCH`, returns a unified diff hint, and changes
    /// ZERO bytes on disk (`RECOVERY_ENGINE.md §6.4`, `ADR-0043`).
    ///
    /// # Errors
    /// Returns `AGT_TX_NOT_FOUND`, `AGT_ALREADY_ROLLED_BACK`, `AGT_PREIMAGE_MISMATCH`,
    /// `AGT_SNAPSHOT_CORRUPT`, or `AGT_PATH_ESCAPE`.
    pub fn rollback_tx(
        &self,
        tx_id: &str,
        trigger: impl Into<String>,
    ) -> Result<RollbackOutcome, RecoveryError> {
        let now = current_epoch_secs();
        let trigger_str = trigger.into();
        let mut index = self.load_index()?;
        let tx_entry = index.transactions.get(tx_id).cloned().ok_or_else(|| {
            RecoveryError::new(
                codes::AGT_TX_NOT_FOUND,
                format!("transaction `{tx_id}` not found in `.nexa/agent-tx/index.json`"),
            )
        })?;
        if tx_entry.rollback_state == RollbackState::RolledBack {
            return Err(RecoveryError::new(
                codes::AGT_ALREADY_ROLLED_BACK,
                format!("transaction `{tx_id}` has already been rolled back"),
            ));
        }

        // Find the original applied audit record for exact changes & inverse metadata.
        let records = self.read_audit(None)?;
        let original = records
            .iter()
            .rev()
            .find(|r| r.tx_id == tx_id && r.inverse_operation.is_some())
            .cloned()
            .ok_or_else(|| {
                RecoveryError::new(
                    codes::AGT_TX_NOT_FOUND,
                    format!("audit record with inverse_operation for `{tx_id}` not found in `.nexa/agent-tx/audit.jsonl`"),
                )
            })?;

        // 1. Pre-image safety check across EVERY affected file BEFORE modifying any byte!
        let mut mismatch_error: Option<RecoveryError> = None;
        for change in &original.changes {
            let (abs_path, _) = self.resolve_workspace_path(&change.path)?;
            let current_bytes = fs::read(&abs_path).map_err(|e| {
                RecoveryError::new(
                    codes::AGT_PREIMAGE_MISMATCH,
                    format!(
                        "cannot read `{}` for rollback verification: {e}",
                        change.path
                    ),
                )
                .with_path(&abs_path)
            })?;
            let current_sha = format!("sha256:{}", sha256::hex(&current_bytes));
            if current_sha != change.postimage_sha256 {
                let hint = String::from_utf8(current_bytes)
                    .ok()
                    .and_then(|cur_text| {
                        self.load_verified_snapshot(change).ok().and_then(|pre_bytes| {
                            let pre_text = String::from_utf8(pre_bytes).ok()?;
                            Some(format!(
                                "# Rollback refused for `{}`: file was modified after `{}`.\n# Expected post-image SHA-256: {}\n# Current file SHA-256:       {}\n# Original pre-image vs current disk content:\n{}",
                                change.path,
                                tx_id,
                                change.postimage_sha256,
                                current_sha,
                                unified_diff(&change.path, &pre_text, &cur_text),
                            ))
                        })
                    });
                let mut err = RecoveryError::new(
                    codes::AGT_PREIMAGE_MISMATCH,
                    format!(
                        "rollback refused for `{}` ({tx_id}): file was modified after repair (expected {}, found {}); zero bytes changed",
                        change.path, change.postimage_sha256, current_sha
                    ),
                )
                .with_path(&abs_path);
                if let Some(h) = hint {
                    err = err.with_diff_hint(h);
                }
                mismatch_error = Some(err);
                break;
            }
        }

        if let Some(err) = mismatch_error {
            // Append a refusal event (audit log stays append-only) and mark refusal in index.
            let refusal_record = AuditRecordV1 {
                schema: AUDIT_SCHEMA_V1.to_string(),
                tx_id: format!("{tx_id}-rollback-refused"),
                timestamp_epoch: now,
                compiler_version: env!("CARGO_PKG_VERSION").to_string(),
                trigger: trigger_str,
                stage: RecoveryStage::E,
                tier: original.tier.clone(),
                confidence: 1.0,
                reason: err.message.clone(),
                affected_symbols: original.affected_symbols.clone(),
                changes: original.changes.clone(),
                diagnostics_before: Vec::new(),
                diagnostics_after: Vec::new(),
                diagnostics_introduced: Vec::new(),
                tests_executed: Vec::new(),
                test_outcomes: TestOutcomeSummary::default(),
                user_approval_status: original.user_approval_status,
                inverse_operation: original.inverse_operation.clone(),
                rollback_state: RollbackState::RollbackRefused,
            };
            let _ = self.append_audit_line(&refusal_record.to_jsonl_line());
            if let Some(entry) = index.transactions.get_mut(tx_id) {
                entry.rollback_state = RollbackState::RollbackRefused;
            }
            let _ = self.save_index(&index);
            return Err(err);
        }

        // 2. Load and verify ALL snapshots BEFORE restoring any file.
        let mut snap_payloads: Vec<(PathBuf, String, Vec<u8>, String)> = Vec::new();
        for change in &original.changes {
            let (abs_path, norm) = self.resolve_workspace_path(&change.path)?;
            let snap_bytes = self.load_verified_snapshot(change)?;
            snap_payloads.push((abs_path, norm, snap_bytes, change.preimage_sha256.clone()));
        }

        // 3. Atomically restore every file and verify 100% byte-exact pre-image SHA-256.
        let mut restored_files = Vec::new();
        for (abs_path, norm, snap_bytes, expected_pre_sha) in snap_payloads {
            write_atomic_fsync(&abs_path, &snap_bytes).map_err(|e| {
                RecoveryError::new(
                    codes::AGT_INVALID_REQUEST,
                    format!("failed atomic rollback write to `{norm}`: {e}"),
                )
                .with_path(&abs_path)
            })?;
            let verified = fs::read(&abs_path).map_err(|e| {
                RecoveryError::new(
                    codes::AGT_INVALID_REQUEST,
                    format!("cannot verify restored `{norm}`: {e}"),
                )
                .with_path(&abs_path)
            })?;
            let verified_sha = format!("sha256:{}", sha256::hex(&verified));
            if verified_sha != expected_pre_sha {
                return Err(RecoveryError::new(
                    codes::AGT_SNAPSHOT_CORRUPT,
                    format!(
                        "restored `{norm}` digest {verified_sha} did not match expected {expected_pre_sha}"
                    ),
                )
                .with_path(&abs_path));
            }
            restored_files.push((norm, verified_sha));
        }

        // 4. Append new `"rollback_applied"` audit entry (NEVER rewriting prior audit lines).
        let rollback_record = AuditRecordV1 {
            schema: AUDIT_SCHEMA_V1.to_string(),
            tx_id: tx_id.to_string(),
            timestamp_epoch: now,
            compiler_version: env!("CARGO_PKG_VERSION").to_string(),
            trigger: trigger_str,
            stage: RecoveryStage::E,
            tier: original.tier.clone(),
            confidence: 1.0,
            reason: format!(
                "byte-exact rollback of `{tx_id}` restored original pre-image snapshot"
            ),
            affected_symbols: original.affected_symbols.clone(),
            changes: original.changes.clone(),
            diagnostics_before: Vec::new(),
            diagnostics_after: Vec::new(),
            diagnostics_introduced: Vec::new(),
            tests_executed: Vec::new(),
            test_outcomes: TestOutcomeSummary::default(),
            user_approval_status: original.user_approval_status,
            inverse_operation: original.inverse_operation.clone(),
            rollback_state: RollbackState::RolledBack,
        };
        self.append_audit_line(&rollback_record.to_jsonl_line())?;
        if let Some(entry) = index.transactions.get_mut(tx_id) {
            entry.rollback_state = RollbackState::RolledBack;
        }
        self.save_index(&index)?;

        Ok(RollbackOutcome {
            tx_id: tx_id.to_string(),
            restored_files,
            audit_record: rollback_record,
        })
    }

    /// Computes the unified diff of a transaction or proposal without modifying files.
    ///
    /// # Errors
    /// Returns `AGT_TX_NOT_FOUND` if neither a transaction nor proposal matches `id`.
    pub fn diff_tx(&self, id: &str) -> Result<String, RecoveryError> {
        let records = self.read_audit(None)?;
        // Prefer the applied/proposal audit record for `id`.
        let record = records.iter().rev().find(|r| r.tx_id == id).cloned();
        if let Some(rec) = record {
            let mut out = String::new();
            out.push_str(&format!(
                "# {id} ({}, tier={}, stage={}, approval={}, rollback={})\n",
                rec.trigger,
                rec.tier,
                rec.stage.as_str(),
                rec.user_approval_status.as_str(),
                rec.rollback_state.as_str()
            ));
            for change in &rec.changes {
                out.push_str(&change.unified_diff);
            }
            return Ok(out);
        }
        let index = self.load_index()?;
        if let Some(prop) = index.proposals.get(id) {
            let mut out = String::new();
            out.push_str(&format!(
                "# proposal {id} (tier={}, stage={}, approval={})\n",
                prop.tier.as_str(),
                prop.stage.as_str(),
                prop.user_approval_status.as_str()
            ));
            for edit in &prop.edits {
                let (abs, norm) = self.resolve_workspace_path(&edit.rel_path)?;
                let pre_text = fs::read_to_string(&abs).unwrap_or_default();
                let mut post_text = pre_text.clone();
                if edit.start_byte <= edit.end_byte
                    && edit.end_byte <= post_text.len()
                    && post_text.is_char_boundary(edit.start_byte)
                    && post_text.is_char_boundary(edit.end_byte)
                {
                    post_text.replace_range(edit.start_byte..edit.end_byte, &edit.replacement);
                }
                out.push_str(&unified_diff(&norm, &pre_text, &post_text));
            }
            return Ok(out);
        }
        Err(RecoveryError::new(
            codes::AGT_TX_NOT_FOUND,
            format!("transaction or proposal `{id}` not found in `.nexa/agent-tx/`"),
        ))
    }

    /// Returns current status of `.nexa/agent-tx/` (transactions, proposals, audit count).
    ///
    /// # Errors
    /// Returns I/O errors if an existing `index.json` is unreadable or corrupted.
    pub fn status(&self) -> Result<TxStatus, RecoveryError> {
        let store_initialized = self.agent_tx_dir().is_dir();
        let index = self.load_index()?;
        let audit_entries = self.read_audit(None)?;
        let transactions = index
            .transactions
            .values()
            .map(|entry| IndexedTxSummary {
                tx_id: entry.tx_id.clone(),
                timestamp_epoch: entry.timestamp_epoch,
                stage: entry.stage,
                tier: entry.tier.clone(),
                reason: entry.reason.clone(),
                paths: entry.paths.clone(),
                rollback_state: entry.rollback_state,
            })
            .collect();
        Ok(TxStatus {
            workspace_root: self.root.clone(),
            store_initialized,
            transactions,
            proposals: index.proposals.values().cloned().collect(),
            audit_entry_count: audit_entries.len(),
        })
    }

    /// Reads parsed `nexa.nacr.audit/v1` records from `.nexa/agent-tx/audit.jsonl`,
    /// optionally filtering to entries after `since_id`.
    ///
    /// # Errors
    /// Returns `AGT_INVALID_REQUEST` if `since_id` is specified and not found.
    pub fn read_audit(&self, since_id: Option<&str>) -> Result<Vec<AuditRecordV1>, RecoveryError> {
        let raw_lines = self.read_audit_raw_lines()?;
        let mut parsed = Vec::new();
        for line in &raw_lines {
            if let Some(rec) = AuditRecordV1::from_jsonl_line(line) {
                parsed.push(rec);
            }
        }
        if let Some(since) = since_id {
            if let Some(pos) = parsed.iter().position(|r| r.tx_id == since) {
                return Ok(parsed.into_iter().skip(pos + 1).collect());
            }
            return Err(RecoveryError::new(
                codes::AGT_TX_NOT_FOUND,
                format!("audit `--since` transaction `{since}` not found"),
            ));
        }
        Ok(parsed)
    }

    /// Returns raw non-empty JSONL lines from `.nexa/agent-tx/audit.jsonl`.
    ///
    /// # Errors
    /// Returns I/O error if `audit.jsonl` exists and cannot be read.
    pub fn read_audit_raw_lines(&self) -> Result<Vec<String>, RecoveryError> {
        let path = self.audit_path();
        if !path.is_file() {
            return Ok(Vec::new());
        }
        let text = fs::read_to_string(&path).map_err(|e| {
            RecoveryError::new(
                codes::AGT_INVALID_REQUEST,
                format!("cannot read `{}`: {e}", path.display()),
            )
            .with_path(&path)
        })?;
        Ok(text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToString::to_string)
            .collect())
    }

    fn persist_verified_snapshot(
        &self,
        snap_abs: &Path,
        pre_bytes: &[u8],
        expected_sha: &str,
    ) -> Result<(), RecoveryError> {
        if snap_abs.is_file() {
            let existing = fs::read(snap_abs).map_err(|e| {
                RecoveryError::new(
                    codes::AGT_SNAPSHOT_CORRUPT,
                    format!(
                        "cannot read existing snapshot `{}`: {e}",
                        snap_abs.display()
                    ),
                )
                .with_path(snap_abs)
            })?;
            let existing_sha = format!("sha256:{}", sha256::hex(&existing));
            if existing_sha == expected_sha {
                return Ok(());
            }
        }
        write_atomic_fsync(snap_abs, pre_bytes).map_err(|e| {
            RecoveryError::new(
                codes::AGT_INVALID_REQUEST,
                format!("cannot write snapshot `{}`: {e}", snap_abs.display()),
            )
            .with_path(snap_abs)
        })?;
        let written = fs::read(snap_abs).map_err(|e| {
            RecoveryError::new(
                codes::AGT_SNAPSHOT_CORRUPT,
                format!(
                    "cannot verify written snapshot `{}`: {e}",
                    snap_abs.display()
                ),
            )
            .with_path(snap_abs)
        })?;
        let actual_sha = format!("sha256:{}", sha256::hex(&written));
        if actual_sha != expected_sha {
            return Err(RecoveryError::new(
                codes::AGT_SNAPSHOT_CORRUPT,
                format!(
                    "snapshot digest mismatch for `{}`: expected {expected_sha}, got {actual_sha}",
                    snap_abs.display()
                ),
            )
            .with_path(snap_abs));
        }
        Ok(())
    }

    fn load_verified_snapshot(&self, change: &FileChange) -> Result<Vec<u8>, RecoveryError> {
        let (snap_abs, _) = self.resolve_workspace_path(&change.snapshot_path)?;
        if !snap_abs.is_file() {
            return Err(RecoveryError::new(
                codes::AGT_SNAPSHOT_CORRUPT,
                format!("missing pre-image snapshot `{}`", change.snapshot_path),
            )
            .with_path(&snap_abs));
        }
        let bytes = fs::read(&snap_abs).map_err(|e| {
            RecoveryError::new(
                codes::AGT_SNAPSHOT_CORRUPT,
                format!("cannot read snapshot `{}`: {e}", change.snapshot_path),
            )
            .with_path(&snap_abs)
        })?;
        let actual_sha = format!("sha256:{}", sha256::hex(&bytes));
        if actual_sha != change.preimage_sha256 {
            return Err(RecoveryError::new(
                codes::AGT_SNAPSHOT_CORRUPT,
                format!(
                    "snapshot `{}` digest mismatch (expected {}, found {})",
                    change.snapshot_path, change.preimage_sha256, actual_sha
                ),
            )
            .with_path(&snap_abs));
        }
        Ok(bytes)
    }

    #[allow(clippy::too_many_arguments)]
    fn append_blocked_audit(
        &self,
        trigger: &str,
        stage: RecoveryStage,
        tier: RepairTier,
        confidence: f64,
        reason: &str,
        affected_symbols: &[String],
        edits: &[EditOperation],
        diagnostics_before: &[DiagBrief],
        approval: UserApprovalStatus,
        rollback_state: RollbackState,
        now: u64,
    ) -> Result<(), RecoveryError> {
        let mut index = self.load_index().unwrap_or_default();
        let tx_id = index.next_tx_id(now);
        let changes = edits
            .iter()
            .map(|e| FileChange {
                path: e.rel_path.clone(),
                preimage_sha256: String::new(),
                postimage_sha256: String::new(),
                snapshot_path: String::new(),
                unified_diff: String::new(),
            })
            .collect();
        let record = AuditRecordV1 {
            schema: AUDIT_SCHEMA_V1.to_string(),
            tx_id,
            timestamp_epoch: now,
            compiler_version: env!("CARGO_PKG_VERSION").to_string(),
            trigger: trigger.to_string(),
            stage,
            tier: tier.as_str().to_string(),
            confidence,
            reason: reason.to_string(),
            affected_symbols: affected_symbols.to_vec(),
            changes,
            diagnostics_before: diagnostics_before.to_vec(),
            diagnostics_after: Vec::new(),
            diagnostics_introduced: Vec::new(),
            tests_executed: Vec::new(),
            test_outcomes: TestOutcomeSummary::default(),
            user_approval_status: approval,
            inverse_operation: None,
            rollback_state,
        };
        self.append_audit_line(&record.to_jsonl_line())?;
        index.seq += 1;
        self.save_index(&index)?;
        Ok(())
    }

    fn append_audit_line(&self, line: &str) -> Result<(), RecoveryError> {
        let path = self.audit_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                RecoveryError::new(
                    codes::AGT_INVALID_REQUEST,
                    format!("cannot create `{}`: {e}", parent.display()),
                )
                .with_path(parent)
            })?;
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| {
                RecoveryError::new(
                    codes::AGT_INVALID_REQUEST,
                    format!("cannot open `{}` for append: {e}", path.display()),
                )
                .with_path(&path)
            })?;
        file.write_all(line.as_bytes())
            .and_then(|()| file.write_all(b"\n"))
            .and_then(|()| file.sync_all())
            .map_err(|e| {
                RecoveryError::new(
                    codes::AGT_INVALID_REQUEST,
                    format!("cannot append audit entry to `{}`: {e}", path.display()),
                )
                .with_path(&path)
            })
    }

    /// Loads `.nexa/agent-tx/index.json` (returning an empty index if absent).
    ///
    /// # Errors
    /// Returns `AGT_IO_ERROR` if the index file exists but cannot be read or parsed.
    pub fn load_index(&self) -> Result<TxIndex, RecoveryError> {
        let path = self.index_path();
        if !path.is_file() {
            return Ok(TxIndex::default());
        }
        let text = fs::read_to_string(&path).map_err(|e| {
            RecoveryError::new(
                codes::AGT_INVALID_REQUEST,
                format!("cannot read `{}`: {e}", path.display()),
            )
            .with_path(&path)
        })?;
        let val = parse_json(&text).map_err(|e| {
            RecoveryError::new(
                codes::AGT_INVALID_REQUEST,
                format!("corrupt `{}`: {e}", path.display()),
            )
            .with_path(&path)
        })?;
        TxIndex::from_value(&val).ok_or_else(|| {
            RecoveryError::new(
                codes::AGT_INVALID_REQUEST,
                format!("invalid schema in `{}`", path.display()),
            )
            .with_path(&path)
        })
    }

    fn save_index(&self, index: &TxIndex) -> Result<(), RecoveryError> {
        let path = self.index_path();
        let pretty = format!("{}\n", to_pretty_json(&index.to_value()));
        write_atomic_fsync(&path, pretty.as_bytes()).map_err(|e| {
            RecoveryError::new(
                codes::AGT_INVALID_REQUEST,
                format!("cannot write `{}`: {e}", path.display()),
            )
            .with_path(&path)
        })
    }
}

/// Checks whether any edit or diagnostic hits an ADR-0034 Core ownership fence
/// (`E0920`, `E0601`, `E0603`, `E0801`, non-Copy `State`, partial moves, or
/// `unsafe`/FFI shapes). Conservative & fail-closed per `ADR-0034` & `ADR-0042`.
#[must_use]
pub fn check_edits_against_core_fence(
    store: &TxStore,
    edits: &[EditOperation],
    diagnostics_before: &[DiagBrief],
) -> CoreFenceCheck {
    for d in diagnostics_before {
        if matches!(d.code.as_str(), "E0920" | "E0601" | "E0603" | "E0801") {
            return CoreFenceCheck::BlockedAdr0034;
        }
    }
    let core_markers = [
        "unsafe",
        "extern \"C\"",
        "State<",
        ".update(",
        ".replace(",
        "Shared<",
        "Mutex<",
        "RefCell<",
        "LocalCell<",
        "*const ",
        "*mut ",
    ];
    for edit in edits {
        if core_markers.iter().any(|m| edit.replacement.contains(m)) {
            return CoreFenceCheck::BlockedAdr0034;
        }
        if let Ok((abs, _)) = store.resolve_workspace_path(&edit.rel_path)
            && let Ok(text) = fs::read_to_string(&abs)
            && edit.start_byte <= text.len()
            && edit.end_byte <= text.len()
            && text.is_char_boundary(edit.start_byte)
            && text.is_char_boundary(edit.end_byte)
        {
            // Check enclosing line context around the edit span for unsafe/FFI/Core State fences.
            let line_start = text[..edit.start_byte].rfind('\n').map_or(0, |p| p + 1);
            let line_end = text[edit.end_byte..]
                .find('\n')
                .map_or(text.len(), |p| edit.end_byte + p);
            let line = &text[line_start..line_end];
            if core_markers.iter().any(|m| line.contains(m)) {
                return CoreFenceCheck::BlockedAdr0034;
            }
        }
    }
    CoreFenceCheck::Clear
}

/// Secret-file denylist aligned with `AGENT_API.md` §3.4.
#[must_use]
pub fn is_secret_rel_path(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    if file_name == ".env" || file_name.starts_with(".env.") || lower.contains("/.env") {
        return true;
    }
    if file_name.ends_with(".pem")
        || file_name.ends_with(".key")
        || file_name == ".netrc"
        || file_name == ".git-credentials"
    {
        return true;
    }
    lower == ".git/config" || lower.ends_with("/.git/config")
}

/// Index stored in `.nexa/agent-tx/index.json` tracking transactions and proposals.
#[derive(Clone, Debug, Default)]
pub struct TxIndex {
    pub seq: u64,
    pub transactions: BTreeMap<String, IndexedTxEntry>,
    pub proposals: BTreeMap<String, StoredProposal>,
}

/// Summary entry for a single applied repair transaction in `.nexa/agent-tx/index.json`.
#[derive(Clone, Debug)]
pub struct IndexedTxEntry {
    pub tx_id: String,
    pub timestamp_epoch: u64,
    pub stage: RecoveryStage,
    pub tier: String,
    pub reason: String,
    pub paths: Vec<String>,
    pub rollback_state: RollbackState,
}

impl TxIndex {
    fn next_tx_id(&mut self, epoch: u64) -> String {
        self.seq += 1;
        format!("tx-{}-{:04}", yyyymmdd_utc(epoch), self.seq)
    }

    fn next_proposal_id(&mut self, epoch: u64) -> String {
        self.seq += 1;
        format!("prop-{}-{:04}", yyyymmdd_utc(epoch), self.seq)
    }

    fn record_applied_tx(&mut self, rec: &AuditRecordV1) {
        let paths = rec.changes.iter().map(|c| c.path.clone()).collect();
        self.transactions.insert(
            rec.tx_id.clone(),
            IndexedTxEntry {
                tx_id: rec.tx_id.clone(),
                timestamp_epoch: rec.timestamp_epoch,
                stage: rec.stage,
                tier: rec.tier.clone(),
                reason: rec.reason.clone(),
                paths,
                rollback_state: rec.rollback_state,
            },
        );
    }

    fn to_value(&self) -> Value {
        let txs = Value::array(
            self.transactions
                .values()
                .map(|t| {
                    obj([
                        ("tx_id", Value::String(t.tx_id.clone())),
                        ("timestamp_epoch", Value::Number(t.timestamp_epoch as f64)),
                        ("stage", Value::String(t.stage.as_str().to_string())),
                        ("tier", Value::String(t.tier.clone())),
                        ("reason", Value::String(t.reason.clone())),
                        ("paths", str_array(&t.paths)),
                        (
                            "rollback_state",
                            Value::String(t.rollback_state.as_str().to_string()),
                        ),
                    ])
                })
                .collect(),
        );
        let props = Value::array(self.proposals.values().map(proposal_to_value).collect());
        obj([
            ("schema", Value::String("nexa.nacr.tx_index/v1".to_string())),
            ("seq", Value::Number(self.seq as f64)),
            ("transactions", txs),
            ("proposals", props),
        ])
    }

    fn from_value(v: &Value) -> Option<Self> {
        let seq = v.get("seq").and_then(Value::as_f64).unwrap_or(0.0) as u64;
        let mut transactions = BTreeMap::new();
        if let Some(arr) = v.get("transactions").and_then(Value::as_array) {
            for item in arr {
                let tx_id = item.get("tx_id")?.as_str()?.to_string();
                let entry = IndexedTxEntry {
                    tx_id: tx_id.clone(),
                    timestamp_epoch: item.get("timestamp_epoch")?.as_f64()? as u64,
                    stage: RecoveryStage::parse(item.get("stage")?.as_str()?)?,
                    tier: item.get("tier")?.as_str()?.to_string(),
                    reason: item.get("reason")?.as_str()?.to_string(),
                    paths: item
                        .get("paths")?
                        .as_array()?
                        .iter()
                        .filter_map(|x| x.as_str().map(ToString::to_string))
                        .collect(),
                    rollback_state: RollbackState::parse(item.get("rollback_state")?.as_str()?)?,
                };
                transactions.insert(tx_id, entry);
            }
        }
        let mut proposals = BTreeMap::new();
        if let Some(arr) = v.get("proposals").and_then(Value::as_array) {
            for item in arr {
                let prop = proposal_from_value(item)?;
                proposals.insert(prop.proposal_id.clone(), prop);
            }
        }
        Some(Self {
            seq,
            transactions,
            proposals,
        })
    }
}

fn edit_to_value(e: &EditOperation) -> Value {
    obj([
        ("rel_path", Value::String(e.rel_path.clone())),
        ("start_byte", Value::Number(e.start_byte as f64)),
        ("end_byte", Value::Number(e.end_byte as f64)),
        ("replacement", Value::String(e.replacement.clone())),
    ])
}

fn edit_from_value(v: &Value) -> Option<EditOperation> {
    Some(EditOperation {
        rel_path: v.get("rel_path")?.as_str()?.to_string(),
        start_byte: v.get("start_byte")?.as_f64()? as usize,
        end_byte: v.get("end_byte")?.as_f64()? as usize,
        replacement: v.get("replacement")?.as_str()?.to_string(),
    })
}

fn proposal_to_value(p: &StoredProposal) -> Value {
    let edits = Value::array(p.edits.iter().map(edit_to_value).collect());
    let diags = Value::array(
        p.diagnostics_before
            .iter()
            .map(DiagBrief::to_value)
            .collect(),
    );
    let preimages = Value::object(
        p.preimage_hashes
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone()))),
    );
    obj([
        ("proposal_id", Value::String(p.proposal_id.clone())),
        ("timestamp_epoch", Value::Number(p.timestamp_epoch as f64)),
        ("trigger", Value::String(p.trigger.clone())),
        ("stage", Value::String(p.stage.as_str().to_string())),
        ("tier", Value::String(p.tier.as_str().to_string())),
        ("confidence", Value::Number(p.confidence)),
        ("reason", Value::String(p.reason.clone())),
        ("affected_symbols", str_array(&p.affected_symbols)),
        ("edits", edits),
        ("diagnostics_before", diags),
        ("preimage_hashes", preimages),
        (
            "user_approval_status",
            Value::String(p.user_approval_status.as_str().to_string()),
        ),
        (
            "blocked_code",
            p.blocked_code
                .as_ref()
                .map_or(Value::Null, |c| Value::String(c.clone())),
        ),
    ])
}

fn proposal_from_value(v: &Value) -> Option<StoredProposal> {
    let tier = match v.get("tier")?.as_str()? {
        "T0" => RepairTier::T0,
        "T1" => RepairTier::T1,
        "T2" => RepairTier::T2,
        "T3" => RepairTier::T3,
        _ => return None,
    };
    let mut preimage_hashes = BTreeMap::new();
    if let Value::Object(map) = v.get("preimage_hashes")? {
        for (k, val) in map {
            if let Some(s) = val.as_str() {
                preimage_hashes.insert(k.clone(), s.to_string());
            }
        }
    }
    Some(StoredProposal {
        proposal_id: v.get("proposal_id")?.as_str()?.to_string(),
        timestamp_epoch: v.get("timestamp_epoch")?.as_f64()? as u64,
        trigger: v.get("trigger")?.as_str()?.to_string(),
        stage: RecoveryStage::parse(v.get("stage")?.as_str()?)?,
        tier,
        confidence: v.get("confidence")?.as_f64()?,
        reason: v.get("reason")?.as_str()?.to_string(),
        affected_symbols: v
            .get("affected_symbols")?
            .as_array()?
            .iter()
            .filter_map(|x| x.as_str().map(ToString::to_string))
            .collect(),
        edits: v
            .get("edits")?
            .as_array()?
            .iter()
            .map(edit_from_value)
            .collect::<Option<Vec<_>>>()?,
        diagnostics_before: v
            .get("diagnostics_before")?
            .as_array()?
            .iter()
            .map(DiagBrief::from_value)
            .collect::<Option<Vec<_>>>()?,
        preimage_hashes,
        user_approval_status: UserApprovalStatus::parse(v.get("user_approval_status")?.as_str()?)?,
        blocked_code: v
            .get("blocked_code")
            .and_then(Value::as_str)
            .map(ToString::to_string),
    })
}

/// Atomic write via temp file in same directory + write_all + sync_all + rename.
pub fn write_atomic_fsync(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let tmp_name = format!(
        ".{}.tmp.{}.{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("nexa"),
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let tmp = parent.join(tmp_name);
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Current Unix epoch seconds.
#[must_use]
pub fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Formats a Unix epoch second as UTC `YYYYMMDD` using Howard Hinnant's civil-from-days algorithm.
#[must_use]
pub fn yyyymmdd_utc(epoch_secs: u64) -> String {
    let days = (epoch_secs / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}")
}
