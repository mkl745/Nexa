//! Stage E tests: `.nexa/agent-tx/` atomic store, `nexa.nacr.audit/v1` schema
//! completeness, 100% byte-exact rollback, user-edit rollback safety
//! (`AGT_PREIMAGE_MISMATCH`), T2 explicit approval gate, T3 hard-block,
//! ADR-0034 Core fence, path escape, and snapshot corruption checks.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_codegen::sha256;
use nexa_diag::{RepairTier, Severity, Stage};
use nexa_recovery::{
    AUDIT_SCHEMA_V1, ApplyRequest, CoreFenceCheck, DiagBrief, EditOperation, ProposalRequest,
    RecoveryError, RecoveryStage, RollbackState, TestOutcomeSummary, TxStore, UserApprovalStatus,
    codes, json_util, unified_diff,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nexa_recovery_tx_{tag}_{}_{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self {
            path: path.canonicalize().expect("canonicalize temp dir"),
        }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn byte_exact_rollback_and_complete_audit_schema_round_trip() {
    let dir = TempDir::new("exact_rollback");
    let original =
        "// header comment\r\nfn main() -> I32 {\r\n    let café = 1\r\n    café + 2\r\n";
    let file_path = dir.path().join("src/main.nx");
    fs::create_dir_all(file_path.parent().unwrap()).unwrap();
    fs::write(&file_path, original).unwrap();
    let original_sha = sha256::hex(original.as_bytes());

    let store = TxStore::open(dir.path()).unwrap();
    let insert_pos = original.len();
    let applied = store
        .apply_transaction(ApplyRequest {
            trigger: "cli:--repair=syntax".to_string(),
            stage: RecoveryStage::A,
            tier: RepairTier::T1,
            confidence: 1.0,
            reason: "Insert missing closing `}` at EOF (E0002)".to_string(),
            affected_symbols: vec!["sym:app::main@src/main.nx:0".to_string()],
            edits: vec![EditOperation {
                rel_path: "src/main.nx".to_string(),
                start_byte: insert_pos,
                end_byte: insert_pos,
                replacement: "}\n".to_string(),
            }],
            diagnostics_before: vec![DiagBrief::new(
                "E0002",
                Severity::Error,
                Stage::Parse,
                18,
                18,
            )],
            diagnostics_after: vec![],
            diagnostics_introduced: vec![],
            tests_executed: vec!["app::tests::smoke".to_string()],
            test_outcomes: TestOutcomeSummary {
                passed: 1,
                failed: 0,
                skipped: 0,
            },
            approved: false,
            approval_token: None,
            core_fence: CoreFenceCheck::Clear,
            timestamp_epoch: Some(1_798_134_400),
        })
        .expect("apply T1 repair");

    // File updated with closing brace and comments/CRLF preserved verbatim.
    let after_apply = fs::read_to_string(&file_path).unwrap();
    assert!(after_apply.starts_with("// header comment\r\n"));
    assert!(after_apply.ends_with("}\n"));
    assert_ne!(sha256::hex(after_apply.as_bytes()), original_sha);

    // Snapshot exists and is content-addressed under `.nexa/agent-tx/snapshots/<hex>.snap`.
    let snap_path = dir.path().join(&applied.changes[0].snapshot_path);
    assert!(snap_path.is_file());
    assert_eq!(fs::read_to_string(&snap_path).unwrap(), original);

    // Validate `nexa.nacr.audit/v1` JSONL completeness (all mandatory Stage E fields).
    let raw_lines = store.read_audit_raw_lines().unwrap();
    assert_eq!(raw_lines.len(), 1);
    let raw_val = json_util::parse_json(&raw_lines[0]).unwrap();
    let required_keys = [
        "schema",
        "tx_id",
        "timestamp_epoch",
        "compiler_version",
        "trigger",
        "stage",
        "tier",
        "confidence",
        "reason",
        "affected_symbols",
        "changes",
        "diagnostics_before",
        "diagnostics_after",
        "diagnostics_introduced",
        "tests_executed",
        "test_outcomes",
        "user_approval_status",
        "inverse_operation",
        "rollback_state",
    ];
    for key in required_keys {
        assert!(
            raw_val.get(key).is_some(),
            "audit JSONL missing mandatory key `{key}`: {}",
            raw_lines[0]
        );
    }
    assert_eq!(
        raw_val.get("schema").and_then(|v| v.as_str()),
        Some(AUDIT_SCHEMA_V1)
    );
    assert_eq!(
        raw_val.get("user_approval_status").and_then(|v| v.as_str()),
        Some("auto_t1_opt_in")
    );

    // Rollback restores 100% byte-exact original bytes!
    let rb = store
        .rollback_tx(&applied.tx_id, "cli:nexa repair rollback")
        .expect("rollback succeeds");
    let restored_bytes = fs::read(&file_path).unwrap();
    assert_eq!(restored_bytes, original.as_bytes());
    assert_eq!(sha256::hex(&restored_bytes), original_sha);
    assert_eq!(rb.restored_files.len(), 1);
    assert_eq!(rb.restored_files[0].1, format!("sha256:{original_sha}"));
    assert_eq!(rb.audit_record.rollback_state, RollbackState::RolledBack);

    // Audit log is append-only: 2 lines now (original apply + rollback_applied).
    let records = store.read_audit(None).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].rollback_state, RollbackState::NotRolledBack);
    assert_eq!(records[1].rollback_state, RollbackState::RolledBack);

    // Second rollback fails cleanly with AGT_ALREADY_ROLLED_BACK.
    let err = store
        .rollback_tx(&applied.tx_id, "cli:nexa repair rollback")
        .unwrap_err();
    assert_eq!(err.code, codes::AGT_ALREADY_ROLLED_BACK);
}

#[test]
fn rollback_refuses_to_clobber_manual_user_edits_with_preimage_mismatch() {
    let dir = TempDir::new("user_edit_safety");
    let original = "fn main() -> I32 {\n    42\n";
    let file_path = dir.path().join("src/main.nx");
    fs::create_dir_all(file_path.parent().unwrap()).unwrap();
    fs::write(&file_path, original).unwrap();

    let store = TxStore::open(dir.path()).unwrap();
    let applied = store
        .apply_transaction(ApplyRequest {
            trigger: "cli:--repair=syntax".to_string(),
            stage: RecoveryStage::A,
            tier: RepairTier::T1,
            confidence: 1.0,
            reason: "Insert closing brace".to_string(),
            affected_symbols: vec!["main".to_string()],
            edits: vec![EditOperation {
                rel_path: "src/main.nx".to_string(),
                start_byte: original.len(),
                end_byte: original.len(),
                replacement: "}\n".to_string(),
            }],
            diagnostics_before: vec![],
            diagnostics_after: vec![],
            diagnostics_introduced: vec![],
            tests_executed: vec![],
            test_outcomes: TestOutcomeSummary::default(),
            approved: false,
            approval_token: None,
            core_fence: CoreFenceCheck::Clear,
            timestamp_epoch: Some(1_798_134_401),
        })
        .unwrap();

    // User manually edits the file after the repair!
    let user_edited = "fn main() -> I32 {\n    99 // user manual edit\n}\n";
    fs::write(&file_path, user_edited).unwrap();

    // Rollback MUST refuse with AGT_PREIMAGE_MISMATCH and touch ZERO bytes!
    let err: RecoveryError = store
        .rollback_tx(&applied.tx_id, "cli:nexa repair rollback")
        .unwrap_err();
    assert_eq!(err.code, codes::AGT_PREIMAGE_MISMATCH);
    assert!(err.diff_hint.is_some(), "expected 3-way/unified diff hint");
    assert_eq!(
        fs::read_to_string(&file_path).unwrap(),
        user_edited,
        "rollback must never clobber user edits"
    );

    // Append-only audit log records rollback_refused_preimage_mismatch.
    let records = store.read_audit(None).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[1].rollback_state, RollbackState::RollbackRefused);
}

#[test]
fn t2_requires_explicit_approval_and_t3_and_adr0034_are_hard_blocked() {
    let dir = TempDir::new("policy_gates");
    let src = "fn main() -> I32 {\n    let x = 1\n    x\n}\n";
    let file_path = dir.path().join("src/main.nx");
    fs::create_dir_all(file_path.parent().unwrap()).unwrap();
    fs::write(&file_path, src).unwrap();

    let store = TxStore::open(dir.path()).unwrap();

    // 1. T2 without approval MUST fail with AGT_APPROVAL_REQUIRED and leave disk untouched.
    let t2_edit = EditOperation {
        rel_path: "src/main.nx".to_string(),
        start_byte: 24,
        end_byte: 25,
        replacement: "2i32".to_string(),
    };
    let err = store
        .apply_transaction(ApplyRequest {
            trigger: "cli:--repair=suggest".to_string(),
            stage: RecoveryStage::B,
            tier: RepairTier::T2,
            confidence: 0.85,
            reason: "Adjust literal suffix to match I64".to_string(),
            affected_symbols: vec!["main".to_string()],
            edits: vec![t2_edit.clone()],
            diagnostics_before: vec![],
            diagnostics_after: vec![],
            diagnostics_introduced: vec![],
            tests_executed: vec![],
            test_outcomes: TestOutcomeSummary::default(),
            approved: false,
            approval_token: None,
            core_fence: CoreFenceCheck::Clear,
            timestamp_epoch: Some(1_798_134_402),
        })
        .unwrap_err();
    assert_eq!(err.code, codes::AGT_APPROVAL_REQUIRED);
    assert_eq!(fs::read_to_string(&file_path).unwrap(), src);

    // 2. T2 with explicit approval succeeds and audits `user_approved`.
    let applied = store
        .apply_transaction(ApplyRequest {
            trigger: "cli:nexa repair apply --approve".to_string(),
            stage: RecoveryStage::B,
            tier: RepairTier::T2,
            confidence: 0.85,
            reason: "Approved semantic literal adjustment".to_string(),
            affected_symbols: vec!["main".to_string()],
            edits: vec![t2_edit],
            diagnostics_before: vec![],
            diagnostics_after: vec![],
            diagnostics_introduced: vec![],
            tests_executed: vec![],
            test_outcomes: TestOutcomeSummary::default(),
            approved: true,
            approval_token: Some("user-cli-approve".to_string()),
            core_fence: CoreFenceCheck::Clear,
            timestamp_epoch: Some(1_798_134_403),
        })
        .expect("approved T2 succeeds");
    assert_eq!(
        applied.audit_record.user_approval_status,
        UserApprovalStatus::UserApproved
    );
    store
        .rollback_tx(&applied.tx_id, "cli:nexa repair rollback")
        .unwrap();
    assert_eq!(fs::read_to_string(&file_path).unwrap(), src);

    // 3. T3 is ALWAYS hard-blocked even when `approved: true`!
    let err_t3 = store
        .apply_transaction(ApplyRequest {
            trigger: "cli:nexa repair apply --approve".to_string(),
            stage: RecoveryStage::B,
            tier: RepairTier::T3,
            confidence: 1.0,
            reason: "Remove unsafe check".to_string(),
            affected_symbols: vec!["main".to_string()],
            edits: vec![EditOperation {
                rel_path: "src/main.nx".to_string(),
                start_byte: 0,
                end_byte: 2,
                replacement: "//".to_string(),
            }],
            diagnostics_before: vec![],
            diagnostics_after: vec![],
            diagnostics_introduced: vec![],
            tests_executed: vec![],
            test_outcomes: TestOutcomeSummary::default(),
            approved: true,
            approval_token: Some("forced".to_string()),
            core_fence: CoreFenceCheck::Clear,
            timestamp_epoch: Some(1_798_134_404),
        })
        .unwrap_err();
    assert_eq!(err_t3.code, codes::AGT_TIER3_BLOCKED);

    // 4. ADR-0034 Core fence is hard-blocked with AGT_CORE_WRITE_GATED.
    let err_core = store
        .apply_transaction(ApplyRequest {
            trigger: "cli:nexa repair apply --approve".to_string(),
            stage: RecoveryStage::B,
            tier: RepairTier::T2,
            confidence: 0.9,
            reason: "Modify State<String> update".to_string(),
            affected_symbols: vec!["App::view".to_string()],
            edits: vec![EditOperation {
                rel_path: "src/main.nx".to_string(),
                start_byte: 0,
                end_byte: 0,
                replacement: "".to_string(),
            }],
            diagnostics_before: vec![DiagBrief::new(
                "E0920",
                Severity::Error,
                Stage::Codegen,
                0,
                4,
            )],
            diagnostics_after: vec![],
            diagnostics_introduced: vec![],
            tests_executed: vec![],
            test_outcomes: TestOutcomeSummary::default(),
            approved: true,
            approval_token: Some("forced".to_string()),
            core_fence: CoreFenceCheck::BlockedAdr0034,
            timestamp_epoch: Some(1_798_134_405),
        })
        .unwrap_err();
    assert_eq!(err_core.code, codes::AGT_CORE_WRITE_GATED);
    assert_eq!(fs::read_to_string(&file_path).unwrap(), src);

    // Blocked attempts appear in audit log with closed enum `blocked_t3` / `blocked_adr0034`.
    let records = store.read_audit(None).unwrap();
    assert!(
        records
            .iter()
            .any(|r| r.user_approval_status == UserApprovalStatus::BlockedT3)
    );
    assert!(
        records
            .iter()
            .any(|r| r.user_approval_status == UserApprovalStatus::BlockedAdr0034)
    );

    // 5. Stored proposal workflow: record -> reject -> cannot apply; record -> apply with --approve.
    let prop = store
        .record_proposal(ProposalRequest {
            trigger: "cli:--repair=suggest".to_string(),
            stage: RecoveryStage::B,
            tier: RepairTier::T2,
            confidence: 0.8,
            reason: "Advisory fix".to_string(),
            affected_symbols: vec!["main".to_string()],
            edits: vec![EditOperation {
                rel_path: "src/main.nx".to_string(),
                start_byte: 24,
                end_byte: 25,
                replacement: "2".to_string(),
            }],
            diagnostics_before: vec![],
            timestamp_epoch: Some(1_798_134_406),
        })
        .unwrap();
    assert_eq!(prop.user_approval_status, UserApprovalStatus::ProposalOnly);
    assert_eq!(fs::read_to_string(&file_path).unwrap(), src);
    let applied_prop = store
        .apply_proposal(&prop.proposal_id, true, None, "cli:nexa repair apply")
        .unwrap();
    assert_ne!(applied_prop.tx_id, "");
    store
        .rollback_tx(&applied_prop.tx_id, "cli:nexa repair rollback")
        .unwrap();
    let rej = store
        .reject_proposal(&prop.proposal_id, "cli:nexa repair reject")
        .unwrap();
    assert_eq!(rej.user_approval_status, UserApprovalStatus::Rejected);
}

#[test]
fn path_escape_secret_denial_and_corrupt_snapshot_are_rejected() {
    let dir = TempDir::new("security_checks");
    let outside = TempDir::new("outside_secret");
    let outside_file = outside.path().join("target.nx");
    fs::write(&outside_file, "fn x() {}\n").unwrap();

    // Create a symlink escaping the workspace root on unix.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&outside_file, dir.path().join("escape.nx")).unwrap();
    }
    fs::write(dir.path().join(".env"), "SECRET=123\n").unwrap();

    let store = TxStore::open(dir.path()).unwrap();

    // `..` traversal rejected with AGT_PATH_ESCAPE.
    let err = store.resolve_workspace_path("../outside.nx").unwrap_err();
    assert_eq!(err.code, codes::AGT_PATH_ESCAPE);

    // Symlink escape rejected with AGT_PATH_ESCAPE.
    #[cfg(unix)]
    {
        let err = store.resolve_workspace_path("escape.nx").unwrap_err();
        assert_eq!(err.code, codes::AGT_PATH_ESCAPE);
    }

    // Secret file denied with AGT_SECRET_REDACTED.
    let err = store.resolve_workspace_path(".env").unwrap_err();
    assert_eq!(err.code, codes::AGT_SECRET_REDACTED);

    // Corrupted `.snap` rejected on rollback with AGT_SNAPSHOT_CORRUPT.
    let f = dir.path().join("a.nx");
    fs::write(&f, "fn a() {\n").unwrap();
    let applied = store
        .apply_transaction(ApplyRequest {
            trigger: "cli:--repair=syntax".to_string(),
            stage: RecoveryStage::A,
            tier: RepairTier::T1,
            confidence: 1.0,
            reason: "close".to_string(),
            affected_symbols: vec![],
            edits: vec![EditOperation {
                rel_path: "a.nx".to_string(),
                start_byte: 9,
                end_byte: 9,
                replacement: "}\n".to_string(),
            }],
            diagnostics_before: vec![],
            diagnostics_after: vec![],
            diagnostics_introduced: vec![],
            tests_executed: vec![],
            test_outcomes: TestOutcomeSummary::default(),
            approved: false,
            approval_token: None,
            core_fence: CoreFenceCheck::Clear,
            timestamp_epoch: Some(1_798_134_410),
        })
        .unwrap();
    let snap = dir.path().join(&applied.changes[0].snapshot_path);
    fs::write(&snap, "TAMPERED").unwrap();
    let err = store
        .rollback_tx(&applied.tx_id, "cli:nexa repair rollback")
        .unwrap_err();
    assert_eq!(err.code, codes::AGT_SNAPSHOT_CORRUPT);
    let diff = unified_diff("a.nx", "a\n", "b\n");
    assert!(diff.contains("-a\n+b\n"));
}
